use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::UnitKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use c6_sim::{
    GameConfig, Simulator,
    civilization::CivilizationSelection,
    culture::{self, Person, PersonLocation, Target},
    engine::{Command, Currency, complete_city_production, grant_research},
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{District, Governor, Improvement, Production, Terrain, UnitFormation, UnitOrder},
    ordinary_content::resource_stockpile_capacity,
    production::{self, ConstructionStatus, QueueEdit},
    query,
    research::{self, ResearchKind},
    rules::Ruleset,
    setup::{GameSpeed, new_game_with_roster},
    systems::SystemCommand,
    unit_economy::{self, UpgradeDiscount, UpgradeFacts},
    visibility,
};
use std::sync::Arc;

const PROFILES: [(GameSpeed, i32, i32, i32); 5] = [
    (GameSpeed::Online, 10, 25, 5),
    (GameSpeed::Quick, 13, 33, 6),
    (GameSpeed::Standard, 20, 50, 10),
    (GameSpeed::Epic, 30, 75, 15),
    (GameSpeed::Marathon, 60, 150, 30),
];

fn fixture(speed: GameSpeed) -> (Simulator, PlayerId, CityId) {
    let mut rules = Ruleset::stock();
    for kind in [UnitKind::Swordsman, UnitKind::Frigate] {
        rules.units.get_mut(kind).unwrap().faith_cost = 20_000;
    }
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            game_speed: speed,
            ..Default::default()
        },
        &[CivilizationKind::America, CivilizationKind::Egypt].map(|key| CivilizationSelection {
            civilization: key,
            leader: rules.civilizations[key].default_leader.unwrap(),
        }),
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let actor = sim.game.active_player;
    let settler = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == UnitKind::Settler)
        .unwrap();
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Capital".into(),
        },
    )
    .unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.gold.set_cents(1_000_000);
    player.faith = 1_000_000.into();
    let city = player.cities[0];
    (sim, actor, city)
}

fn install_encampment(sim: &mut Simulator, city: CityId, buildings: &[BuildingKind]) -> DistrictId {
    let city_view = sim.game.cities.get(city).unwrap();
    let plot = city_view
        .territory
        .iter()
        .copied()
        .find(|plot| *plot != city_view.plot)
        .unwrap();
    let id = sim.game.districts.insert(District {
        city,
        kind: DistrictKind::Encampment,
        plot,
        buildings: buildings.iter().copied().collect(),
        fortification: Some(Default::default()),
        ..Default::default()
    });
    sim.game.cities.get_mut(city).unwrap().districts.push(id);
    sim.game.board.get_mut(plot).unwrap().district = Some(id);
    id
}

fn set_iron(sim: &mut Simulator, actor: PlayerId, amount: i32) {
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(ResourceKind::Iron, amount);
}

fn iron(sim: &Simulator, actor: PlayerId) -> i32 {
    sim.game.players.get(actor).unwrap().resources[ResourceKind::Iron]
}

fn unlock_swordsman(sim: &mut Simulator, actor: PlayerId) {
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::IronWorking);
}

fn unit(kind: UnitKind) -> Production {
    Production::Unit(kind.into())
}

fn train(city: CityId, production: Production) -> Command {
    Command::SetProduction { city, production }
}

fn offered(sim: &Simulator, actor: PlayerId, command: &Command) -> bool {
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), actor);
    view.allows(command).unwrap()
}

fn rejected_without_payment(sim: &mut Simulator, actor: PlayerId, command: &Command) {
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, command.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

fn set_iron_deposit(
    sim: &mut Simulator,
    plot: PlotId,
    improvement: Option<(ImprovementKind, bool)>,
) {
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Plains;
    tile.hills = true;
    tile.resource = Some(ResourceKind::Iron);
    tile.improvement = improvement.map(|(kind, pillaged)| Improvement { kind, pillaged });
}

fn clear_city_deposits(sim: &mut Simulator, city: CityId) {
    for &plot in &sim.game.cities.get(city).unwrap().territory {
        sim.game.board.get_mut(plot).unwrap().resource = None;
    }
}

fn select_research(sim: &mut Simulator, actor: PlayerId, technology: TechnologyId) {
    sim.execute(actor, Command::ChooseResearch { technology })
        .unwrap();
}

fn grant_reveal_technology(sim: &mut Simulator, actor: PlayerId, technology: TechnologyId) {
    assert!(grant_research(&sim.rules, &mut sim.game, actor, &technology.into(), false).unwrap());
    select_research(sim, actor, TechnologyId::Pottery);
}

#[test]
fn bronze_working_activation_credits_unworked_iron_once_before_recurring_income() {
    let (mut sim, actor, city) = fixture(GameSpeed::Standard);
    let other = PlayerId(1);
    let center = sim.game.cities.get(city).unwrap().plot;
    clear_city_deposits(&mut sim, city);
    let mine = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            sim.game.board.distance(center, plot).unwrap() == 4
                && sim.game.board.get(plot).unwrap().owner.is_none()
        })
        .unwrap();
    set_iron_deposit(&mut sim, mine, Some((ImprovementKind::Mine, false)));
    sim.game.board.get_mut(mine).unwrap().owner = Some(actor);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(mine);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let player = sim.game.players.get_mut(actor).unwrap();
    assert!(player.discovered.contains(&mine));
    player.technologies.insert(TechnologyId::Mining);
    assert!(
        !sim.game
            .cities
            .get(city)
            .unwrap()
            .worked_plots
            .contains(&mine)
    );

    select_research(&mut sim, actor, TechnologyId::BronzeWorking);
    let cost = research::remaining_cost(
        &sim.rules,
        &sim.game,
        actor,
        ResearchKind::Technology,
        &ResearchKey::Technology(TechnologyId::BronzeWorking),
    )
    .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .research
        .investments
        .insert(
            ResearchKey::Technology(TechnologyId::BronzeWorking),
            cost - 100,
        );
    sim.execute(actor, train(city, unit(UnitKind::Scout)))
        .unwrap();
    configuration_fixture::repair(&mut sim, actor);
    let cap = resource_stockpile_capacity(&sim.rules, &sim.game, actor);
    set_iron(&mut sim, actor, cap);
    sim.execute(actor, Command::EndTurn).unwrap();

    select_research(&mut sim, other, TechnologyId::Pottery);
    configuration_fixture::repair(&mut sim, other);
    sim.execute(other, Command::EndTurn).unwrap();
    let report = super::end_free_cities_turn(&mut sim);
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "Researched bronze_working")
    );
    assert!(
        !sim.game
            .cities
            .get(city)
            .unwrap()
            .worked_plots
            .contains(&mine)
    );
    assert_eq!(iron(&sim, actor), cap + 3);
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)[&ResourceKind::Iron],
        2
    );

    select_research(&mut sim, actor, TechnologyId::Pottery);
    sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(iron(&sim, actor), cap);
    sim.execute(other, Command::EndTurn).unwrap();
    super::end_free_cities_turn(&mut sim);
    assert_eq!(iron(&sim, actor), cap + 2);
}

#[test]
fn revelation_credits_only_explored_owned_extractors_and_updates_fogged_resources() {
    let (mut sim, actor, city) = fixture(GameSpeed::Standard);
    let center = sim.game.cities.get(city).unwrap().plot;
    let center_district = sim.game.board.get(center).unwrap().district.unwrap();
    let district = install_encampment(&mut sim, city, &[]);
    let district_plot = sim.game.districts.get(district).unwrap().plot;
    let plot = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&plot| plot != center && plot != district_plot)
        .unwrap();
    let hidden: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|id| !sim.game.players.get(actor).unwrap().discovered.contains(id))
        .take(3)
        .collect();
    let [fogged, never_seen, foreign]: [PlotId; 3] = hidden.try_into().unwrap();
    for plot in [center, district_plot] {
        set_iron_deposit(&mut sim, plot, None);
    }
    for plot in [fogged, never_seen, foreign] {
        set_iron_deposit(&mut sim, plot, Some((ImprovementKind::Mine, false)));
        sim.game.board.get_mut(plot).unwrap().owner =
            Some(if plot == foreign { PlayerId(1) } else { actor });
    }
    {
        let player = sim.game.players.get_mut(actor).unwrap();
        for plot in [fogged, foreign] {
            player.discovered.insert(plot);
            player.known_plots.insert(plot, Default::default());
        }
    }
    let mut updated_memory = sim.game.players.get(actor).unwrap().known_plots[&foreign].clone();
    updated_memory.resource = Some(ResourceKind::Iron);

    for (construction, district_pillaged, center_pillaged, improvement, expected) in [
        (
            ConstructionStatus::Complete,
            false,
            false,
            (ImprovementKind::Mine, false),
            4,
        ),
        (
            ConstructionStatus::Placed,
            false,
            false,
            (ImprovementKind::Mine, true),
            2,
        ),
        (
            ConstructionStatus::Complete,
            true,
            true,
            (ImprovementKind::Farm, false),
            1,
        ),
    ] {
        let mut attempt = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        let encampment = attempt.game.districts.get_mut(district).unwrap();
        encampment.construction = construction;
        encampment.pillaged = district_pillaged;
        attempt
            .game
            .districts
            .get_mut(center_district)
            .unwrap()
            .pillaged = center_pillaged;
        set_iron_deposit(&mut attempt, plot, Some(improvement));
        grant_reveal_technology(&mut attempt, actor, TechnologyId::BronzeWorking);
        assert_eq!(iron(&attempt, actor), expected);
        let view = attempt.player_view().unwrap();
        assert!(!view.is_visible(foreign));
        assert_eq!(view.known_plot(foreign), Some(&updated_memory));
        assert!(view.known_plot(never_seen).is_none());
        assert!(
            !grant_research(
                &attempt.rules,
                &mut attempt.game,
                actor,
                &ResearchKey::Technology(TechnologyId::BronzeWorking),
                false
            )
            .unwrap()
        );
    }
}

#[test]
fn revelation_credits_a_world_wonder_site_before_any_production() {
    let (mut sim, actor, city) = fixture(GameSpeed::Standard);
    let city_state = sim.game.cities.get(city).unwrap();
    let plot = city_state
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != city_state.plot
                && !sim
                    .game
                    .systems
                    .geography
                    .wonders
                    .values()
                    .any(|wonder| wonder.tiles.contains(&plot))
        })
        .unwrap();
    clear_city_deposits(&mut sim, city);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Plains;
    tile.hills = true;
    tile.feature = None;
    tile.original_vegetation = Default::default();
    tile.resource = Some(ResourceKind::Iron);
    tile.improvement = None;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::Mysticism);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let mut unplaced = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    sim.execute(
        actor,
        train(
            city,
            Production::Wonder {
                kind: WonderKind::Oracle,
                plot,
                layout: Default::default(),
            },
        ),
    )
    .unwrap();
    assert_eq!(production::progress(&sim.game, city), 0);
    assert_eq!(
        sim.game.world.wonder_sites[&plot].status,
        ConstructionStatus::Placed
    );
    for (attempt, expected) in [(&mut sim, 1), (&mut unplaced, 0)] {
        grant_reveal_technology(attempt, actor, TechnologyId::BronzeWorking);
        let player = attempt.game.players.get(actor).unwrap();
        assert_eq!(player.available_resource(ResourceKind::Iron), expected);
    }
}

#[test]
fn great_person_and_technology_each_credit_their_first_resource_revelation() {
    let (mut sim, actor, city) = fixture(GameSpeed::Standard);
    let center = sim.game.cities.get(city).unwrap().plot;
    let campus = install_encampment(&mut sim, city, &[]);
    let district = sim.game.districts.get_mut(campus).unwrap();
    district.kind = DistrictKind::Campus;
    district.fortification = None;
    let plot = district.plot;
    sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Plains;
    clear_city_deposits(&mut sim, city);
    sim.game.board.get_mut(center).unwrap().resource = Some(ResourceKind::Oil);
    let offshore = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&site| site != center && site != plot)
        .unwrap();
    let install_extractor = |sim: &mut Simulator| {
        let tile = sim.game.board.get_mut(offshore).unwrap();
        tile.terrain = Terrain::Coast;
        tile.feature = None;
        tile.resource = Some(ResourceKind::Oil);
        tile.improvement = Some(Improvement {
            kind: ImprovementKind::OffshoreOilRig,
            pillaged: false,
        });
    };
    let technology = sim.rules.resources[ResourceKind::Oil]
        .reveal_technology
        .clone()
        .unwrap();
    let activate = |sim: &mut Simulator| {
        let person = sim.game.systems.culture.people.len() as u32;
        sim.game.systems.culture.people.push(Person {
            definition: c6_sim::culture::PersonDefId::JamesYoung,
            owner: actor,
            charges: 1,
            location: PersonLocation::OnMap {
                embarked: false,
                plot,
                movement: c6_sim::MovementPoints::from_whole(4),
            },
            activations: 0,
            charge_grants: Default::default(),
        });
        sim.execute(
            actor,
            Command::System(SystemCommand::Culture(culture::Command::Activate {
                person,
                target: Target::District(campus),
            })),
        )
        .unwrap();
    };
    let complete_technology = |sim: &mut Simulator| grant_reveal_technology(sim, actor, technology);

    for (technology_first, extractor_first) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        let mut attempt = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        let stock = |sim: &Simulator| {
            sim.game
                .players
                .get(actor)
                .unwrap()
                .available_resource(ResourceKind::Oil)
        };
        let boosted = |sim: &Simulator| {
            sim.game
                .players
                .get(actor)
                .unwrap()
                .boosted_techs
                .contains(&TechnologyId::Plastics)
        };
        if extractor_first {
            install_extractor(&mut attempt);
        }
        if technology_first {
            complete_technology(&mut attempt);
        } else {
            activate(&mut attempt);
        }
        assert_eq!(stock(&attempt), 1 + i32::from(extractor_first));
        assert_eq!(boosted(&attempt), extractor_first);
        if !extractor_first {
            install_extractor(&mut attempt);
        }
        if technology_first {
            activate(&mut attempt);
        } else {
            complete_technology(&mut attempt);
        }
        let expected = 3 + i32::from(extractor_first);
        assert_eq!(stock(&attempt), expected);
        assert!(boosted(&attempt));
        activate(&mut attempt);
        assert_eq!(stock(&attempt), expected);
    }
}

#[test]
fn train_purchase_and_successor_checks_use_the_same_formation_threshold() {
    for (speed, material, _, _) in PROFILES {
        let (mut sim, actor, city) = fixture(speed);
        unlock_swordsman(&mut sim, actor);
        install_encampment(
            &mut sim,
            city,
            &[
                BuildingKind::Barracks,
                BuildingKind::Armory,
                BuildingKind::MilitaryAcademy,
            ],
        );
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert(CivicId::Nationalism);
        configuration_fixture::repair(&mut sim, actor);
        let rank = UnitFormation::CorpsOrFleet;
        let swordsman = Production::Unit(UnitOrder::new(UnitKind::Swordsman, rank));
        let warrior = train(
            city,
            Production::Unit(UnitOrder::new(UnitKind::Warrior, rank)),
        );
        let recruit = train(city, swordsman.clone());
        let purchases = [Currency::Gold, Currency::Faith].map(|currency| Command::Purchase {
            city,
            currency,
            item: swordsman.clone(),
        });
        let cost = (material * 150 + 99) / 100;
        set_iron(&mut sim, actor, cost - 1);
        assert!(offered(&sim, actor, &warrior), "{speed:?}");
        sim.validate(actor, &warrior).unwrap();
        for command in std::iter::once(&recruit).chain(&purchases) {
            assert!(!offered(&sim, actor, command), "{speed:?} {command:?}");
            rejected_without_payment(&mut sim, actor, command);
        }
        set_iron(&mut sim, actor, cost);
        assert!(!offered(&sim, actor, &warrior));
        rejected_without_payment(&mut sim, actor, &warrior);
        assert!(offered(&sim, actor, &recruit));
        sim.execute(actor, recruit).unwrap();
        assert_eq!(iron(&sim, actor), cost);
        assert_eq!(
            sim.game.players.get(actor).unwrap().reserved_resources[ResourceKind::Iron],
            cost
        );
        production::add(&sim.rules, &mut sim.game, city, 1).unwrap();
        assert_eq!(iron(&sim, actor), 0);
        for command in purchases {
            let mut purchase_sim = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
            set_iron(&mut purchase_sim, actor, cost);
            assert!(
                offered(&purchase_sim, actor, &command),
                "{speed:?} {command:?}"
            );
            purchase_sim.execute(actor, command).unwrap();
            assert_eq!(iron(&purchase_sim, actor), 0);
            assert!(
                purchase_sim
                    .game
                    .units
                    .iter()
                    .any(|(id, u)| u.kind == UnitKind::Swordsman
                        && c6_sim::tactics::formation(&purchase_sim.game, id) == 2)
            );
        }
    }
}

#[test]
fn gold_army_purchase_uses_the_operating_academy_quote_and_whole_stock() {
    let (mut sim, actor, city) = fixture(GameSpeed::Quick);
    unlock_swordsman(&mut sim, actor);
    let district = install_encampment(
        &mut sim,
        city,
        &[
            BuildingKind::Barracks,
            BuildingKind::Armory,
            BuildingKind::MilitaryAcademy,
        ],
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::Mobilization);
    configuration_fixture::repair(&mut sim, actor);
    let army = Production::Unit(UnitOrder::new(
        UnitKind::Swordsman,
        UnitFormation::ArmyOrArmada,
    ));
    let cost = query::purchase_cost(&sim.rules, &sim.game, actor, city, &army, false).unwrap();
    let encampment = sim.game.districts.get_mut(district).unwrap();
    encampment
        .buildings
        .set_pillaged(BuildingKind::MilitaryAcademy, true);
    let ordinary = query::purchase_cost(&sim.rules, &sim.game, actor, city, &army, false).unwrap();
    assert_eq!(cost, ordinary * 75 / 100);
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::MilitaryAcademy, false);

    let purchase = Command::Purchase {
        city,
        item: army,
        currency: Currency::Gold,
    };
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(cost);
    set_iron(&mut sim, actor, 29);
    assert!(!offered(&sim, actor, &purchase));
    rejected_without_payment(&mut sim, actor, &purchase);
    set_iron(&mut sim, actor, 30);
    assert!(offered(&sim, actor, &purchase));
    sim.execute(actor, purchase).unwrap();
    assert_eq!(iron(&sim, actor), 0);
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 0);
}

#[test]
fn black_marketeer_rounds_after_the_academy_formation_discount() {
    let (mut sim, actor, city) = fixture(GameSpeed::Quick);
    unlock_swordsman(&mut sim, actor);
    install_encampment(
        &mut sim,
        city,
        &[
            BuildingKind::Barracks,
            BuildingKind::Armory,
            BuildingKind::MilitaryAcademy,
        ],
    );
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civics.insert(CivicId::Nationalism);
    player.governors.push(Governor {
        city: Some(city),
        promotions: [Promotion::Provision, Promotion::BlackMarketeer].into(),
        established_turn: sim.game.turn,
        ..Governor::new(GovernorKind::Magnus)
    });
    sim.game.cities.get_mut(city).unwrap().governor = Some(GovernorKind::Magnus);
    configuration_fixture::repair(&mut sim, actor);
    let rank = UnitFormation::CorpsOrFleet;
    let swordsman = Production::Unit(UnitOrder::new(UnitKind::Swordsman, rank));
    let warrior = train(
        city,
        Production::Unit(UnitOrder::new(UnitKind::Warrior, rank)),
    );
    let recruit = train(city, swordsman.clone());
    set_iron(&mut sim, actor, 3);
    assert!(offered(&sim, actor, &warrior));
    assert!(!offered(&sim, actor, &recruit));
    rejected_without_payment(&mut sim, actor, &recruit);
    set_iron(&mut sim, actor, 4);
    assert!(!offered(&sim, actor, &warrior));
    let commands = [
        recruit,
        Command::Purchase {
            city,
            currency: Currency::Gold,
            item: swordsman.clone(),
        },
        Command::Purchase {
            city,
            currency: Currency::Faith,
            item: swordsman,
        },
    ];
    for command in commands {
        let mut attempt = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
        set_iron(&mut attempt, actor, 3);
        assert!(!offered(&attempt, actor, &command));
        rejected_without_payment(&mut attempt, actor, &command);
        set_iron(&mut attempt, actor, 4);
        assert!(offered(&attempt, actor, &command));
        attempt.execute(actor, command.clone()).unwrap();
        if matches!(command, Command::SetProduction { .. }) {
            assert_eq!(
                attempt.game.players.get(actor).unwrap().reserved_resources[ResourceKind::Iron],
                4
            );
            production::add(&attempt.rules, &mut attempt.game, city, 1).unwrap();
        }
        assert_eq!(iron(&attempt, actor), 0);
    }
}

#[test]
fn formation_discounts_leave_small_costs_whole() {
    let (mut sim, actor, city) = fixture(GameSpeed::Quick);
    let resource = Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(UnitKind::Swordsman)
        .unwrap();
    resource.resource_cost.as_mut().unwrap().acquisition = 1;
    unlock_swordsman(&mut sim, actor);
    install_encampment(
        &mut sim,
        city,
        &[
            BuildingKind::Barracks,
            BuildingKind::Armory,
            BuildingKind::MilitaryAcademy,
        ],
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .extend([CivicId::Nationalism, CivicId::Mobilization]);
    configuration_fixture::repair(&mut sim, actor);
    for (formation, cost) in [
        (UnitFormation::Single, 1),
        (UnitFormation::CorpsOrFleet, 2),
        (UnitFormation::ArmyOrArmada, 3),
    ] {
        let order = train(
            city,
            Production::Unit(UnitOrder::new(UnitKind::Swordsman, formation)),
        );
        let mut attempt = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
        set_iron(&mut attempt, actor, cost - 1);
        rejected_without_payment(&mut attempt, actor, &order);
        set_iron(&mut attempt, actor, cost);
        attempt.execute(actor, order).unwrap();
        assert_eq!(
            attempt.game.players.get(actor).unwrap().reserved_resources[ResourceKind::Iron],
            cost
        );
    }
}

#[test]
fn queued_resume_preserves_current_and_legacy_receipts_after_reload() {
    for authored_speed in [GameSpeed::Marathon, GameSpeed::Standard] {
        let (mut sim, actor, city) = fixture(authored_speed);
        unlock_swordsman(&mut sim, actor);
        let cost = if authored_speed == GameSpeed::Standard {
            20
        } else {
            60
        };
        let swordsman = unit(UnitKind::Swordsman);
        let scout = unit(UnitKind::Scout);
        set_iron(&mut sim, actor, cost);
        sim.execute(actor, train(city, swordsman.clone())).unwrap();
        production::add(&sim.rules, &mut sim.game, city, 123).unwrap();
        sim.execute(actor, train(city, scout.clone())).unwrap();
        sim.execute(
            actor,
            Command::EditProductionQueue {
                city,
                edit: QueueEdit::Append {
                    item: swordsman.clone(),
                },
            },
        )
        .unwrap();
        // Existing positive work survives a change to the current quote.
        sim.game.systems.environment.speed_percent = GameSpeed::Marathon.percent();
        let snapshot = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        let scout_cost =
            query::production_cost_in_city(&sim.rules, &sim.game, city, &scout).unwrap();
        production::add(&sim.rules, &mut sim.game, city, scout_cost).unwrap();
        assert!(complete_city_production(
            &sim.rules,
            &mut sim.game,
            city,
            &mut vec![]
        ));
        let current = sim.game.cities.get(city).unwrap();
        assert_eq!(current.production.as_ref(), Some(&swordsman));
        let investment = current.production_bank.investment(&swordsman).unwrap();
        assert!(investment.upfront_resources.is_empty());
        assert_eq!(investment.invested, 123);
        assert_eq!(iron(&sim, actor), 0);
    }
}

#[test]
fn production_rollover_pays_the_speed_adjusted_successor_and_records_it_once() {
    for (speed, cost, _, _) in [PROFILES[1], PROFILES[4]] {
        let (mut sim, actor, city) = fixture(speed);
        let warrior = unit(UnitKind::Warrior);
        let swordsman = unit(UnitKind::Swordsman);
        sim.execute(actor, train(city, warrior.clone())).unwrap();
        production::add(&sim.rules, &mut sim.game, city, 123).unwrap();
        unlock_swordsman(&mut sim, actor);
        set_iron(&mut sim, actor, cost - 1);
        production::add(&sim.rules, &mut sim.game, city, 100).unwrap();
        assert_eq!(
            sim.game.cities.get(city).unwrap().production.as_ref(),
            Some(&warrior)
        );
        assert_eq!(iron(&sim, actor), cost - 1);
        set_iron(&mut sim, actor, cost);
        production::add(&sim.rules, &mut sim.game, city, 100).unwrap();
        production::add(&sim.rules, &mut sim.game, city, 100).unwrap();
        let current = sim.game.cities.get(city).unwrap();
        assert_eq!(current.production.as_ref(), Some(&swordsman));
        let investment = current.production_bank.investment(&swordsman).unwrap();
        assert!(investment.upfront_resources.is_empty());
        assert_eq!(investment.invested, 423);
        assert_eq!(current.production_bank.invested(&warrior), -100);
        assert_eq!(iron(&sim, actor), 0);
        sim.execute(actor, train(city, warrior)).unwrap();
        production::add(&sim.rules, &mut sim.game, city, 40).unwrap();
        assert_eq!(production::progress(&sim.game, city), -60);
        production::add(&sim.rules, &mut sim.game, city, 100).unwrap();
        assert_eq!(production::progress(&sim.game, city), 40);
    }
}

#[test]
fn field_upgrade_discovery_and_execution_agree_on_the_strategic_threshold() {
    for (speed, cost, _, _) in PROFILES {
        let (mut sim, actor, city) = fixture(speed);
        unlock_swordsman(&mut sim, actor);
        let unit = sim
            .game
            .players
            .get(actor)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|id| sim.game.units.get(*id).unwrap().kind == UnitKind::Warrior)
            .unwrap();
        sim.game.units.get_mut(unit).unwrap().plot = sim.game.cities.get(city).unwrap().plot;
        let formation = match speed {
            GameSpeed::Quick => Some(c6_sim::tactics::Formation::CorpsOrFleet),
            GameSpeed::Marathon => Some(c6_sim::tactics::Formation::ArmyOrArmada),
            _ => None,
        };
        if let Some(formation) = formation {
            c6_sim::tactics::grant_formation(&sim.rules, &mut sim.game, unit, formation).unwrap();
        }
        let formation_size = c6_sim::tactics::formation(&sim.game, unit);
        let cost = cost * i32::from(formation_size);
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let command = Command::UpgradeUnit { unit };
        let quote = unit_economy::upgrade_quote_at_speed(
            &sim.rules.units[UnitKind::Warrior],
            &sim.rules.units[UnitKind::Swordsman],
            UpgradeDiscount::default(),
            UpgradeFacts {
                formation_size,
                ..Default::default()
            },
            speed.percent(),
        );
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .gold
            .set_cents(quote.gold);
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .reserved_resources
            .insert(ResourceKind::Iron, 3);
        set_iron(&mut sim, actor, cost + 2);
        assert!(!offered(&sim, actor, &command));
        rejected_without_payment(&mut sim, actor, &command);
        set_iron(&mut sim, actor, cost + 3);
        let view = sim.player_view().unwrap();
        let plan = view.upgrade_option(unit).unwrap();
        assert_eq!(plan.target, UnitKind::Swordsman);
        assert_eq!(plan.quote, quote);
        let snapshot = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        assert_eq!(
            restored.player_view().unwrap().upgrade_option(unit),
            Some(plan)
        );
        let unit = upgrade_replacement::upgrade(&mut sim, actor, unit);
        assert_eq!(sim.game.units.get(unit).unwrap().kind, UnitKind::Swordsman);
        assert_eq!(c6_sim::tactics::formation(&sim.game, unit), formation_size);
        assert_eq!(iron(&sim, actor), 3);
        assert_eq!(
            sim.game.players.get(actor).unwrap().reserved_resources[ResourceKind::Iron],
            3
        );
        assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 0);
    }
}

#[test]
fn field_upgrade_gold_minimum_scales_before_the_levy_discount_and_display_rounding() {
    let rules = Ruleset::stock();
    let warrior = &rules.units[UnitKind::Warrior];
    let discount = UpgradeDiscount {
        gold: 50,
        resource: 0,
    };
    for (speed, regular, levied) in [
        (GameSpeed::Online, 500, 0),
        (GameSpeed::Quick, 1_000, 500),
        (GameSpeed::Standard, 1_500, 500),
        (GameSpeed::Epic, 2_000, 1_000),
        (GameSpeed::Marathon, 4_500, 2_000),
    ] {
        for (levied_discount, expected) in [(0, regular), (50, levied)] {
            let quote = unit_economy::upgrade_quote_at_speed(
                warrior,
                warrior,
                discount,
                UpgradeFacts {
                    levied_discount,
                    ..Default::default()
                },
                speed.percent(),
            );
            assert_eq!(quote.gold, expected, "{speed:?}, {levied_discount}");
        }
    }
}
