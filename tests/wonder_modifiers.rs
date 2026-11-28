use c6_sim::tactics::PromotionId;
use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::CivilizationKind;
use c6_sim::model::UnitKind;
use c6_sim::model::GovernmentKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use super::configuration_fixture;
use c6_sim::model::BuildingKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::{
    city_economy,
    civilization::CivilizationSelection,
    culture::{self, Class},
    engine::{self, Command, GameEvent, Simulator},
    espionage::{self, Mission, MissionState, Spy},
    hex::{Board, Hex},
    ids::{CityId, PlayerId, PlotId},
    model::{
        City, District, Feature, Game, Governor, Improvement, Plot, Production, Terrain, Unit,
        WonderLayout,
    },
    modifier::{
        Condition, Operation, Recipient, RecipientCondition, RecipientKind, Rule, Value,
        wonder_modifiers,
    },
    ordinary_content::{self, WonderEffect},
    production, query,
    rock_bands::{self, Band},
    rules::{Domain, ResourceAcquisition, ResourceClass, ResourceDef, Ruleset},
    setup::{GameConfig, new_game, new_game_with_roster},
    systems::SystemCommand,
    tactics,
    validation::validate_game,
    yields::Yields,
};

const OWNER: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);

fn fixture() -> (Ruleset, Game) {
    let rules = Ruleset::stock();
    let config = GameConfig {
        width: 24,
        height: 10,
        major_players: 2,
        city_states: 0,
        barbarians: false,
        tribal_villages: false,
        ..Default::default()
    };
    let rome = CivilizationSelection {
        civilization: CivilizationKind::Rome,
        leader: LeaderKind::Trajan,
    };
    let board = Board::new(config.width, config.height, false, Plot::default());
    let mut game = new_game_with_roster(&rules, config, &[rome.clone(), rome]).unwrap();
    game.board = board;
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.known_cliff_edges.clear();
        player.known_plots.clear();
        player.discovered.clear();
        player.visible.clear();
    }
    (rules, game)
}

fn plot(game: &Game, q: i32, r: i32) -> PlotId {
    game.board.id_at(Hex { q, r }).unwrap()
}

fn ocean_row(game: &mut Game, columns: std::ops::Range<i32>, row: i32) {
    for q in columns {
        let id = plot(game, q, row);
        game.board.get_mut(id).unwrap().terrain = Terrain::Ocean;
    }
}

fn city(game: &mut Game, owner: PlayerId, q: i32, r: i32) -> CityId {
    let center = plot(game, q, r);
    let id = game.cities.insert(City {
        owner,
        founder: owner,
        plot: center,
        population: 1,
        loyalty: 100,
        ..Default::default()
    });
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(id);
    player.capital.get_or_insert(id);
    district(game, id, center, DistrictKind::CityCenter, &[]);
    game.board.get_mut(center).unwrap().city = Some(id);
    id
}

fn claim(game: &mut Game, city: CityId, plot: PlotId) -> &mut Plot {
    let city = game.cities.get_mut(city).unwrap();
    city.territory.insert(plot);
    let plot = game.board.get_mut(plot).unwrap();
    assert!(plot.owner.replace(city.owner).is_none());
    plot
}

fn district(
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
    buildings: &[BuildingKind],
) {
    let district = game.districts.insert(District {
        city,
        plot,
        kind,
        buildings: buildings.iter().copied().collect(),
        ..Default::default()
    });
    claim(game, city, plot).district = Some(district);
    game.cities.get_mut(city).unwrap().districts.push(district);
}

fn select_wonder(rules: &Ruleset, game: &mut Game, city: CityId, kind: WonderKind, plot: PlotId) {
    let wonder = Production::Wonder {
        kind,
        plot,
        layout: WonderLayout::SinglePlot,
    };
    production::select(rules, game, city, wonder).unwrap();
    production::add(rules, game, city, rules.wonders[kind].cost).unwrap();
}

#[test]
fn terracotta_army_fills_experience_to_the_next_promotion_once() {
    let (mut rules, mut game) = fixture();
    let host = city(&mut game, OWNER, 4, 4);
    let encampment = plot(&game, 6, 4);
    district(
        &mut game,
        host,
        encampment,
        DistrictKind::Encampment,
        &[BuildingKind::Barracks],
    );
    let site = plot(&game, 5, 4);
    claim(&mut game, host, site);
    let owner = game.players.get_mut(OWNER).unwrap();
    owner.technologies.insert(TechnologyId::Construction);
    owner
        .civics
        .extend([CivicId::DiplomaticService, CivicId::Nationalism]);
    configuration_fixture::repair_state(&mut rules, &mut game, OWNER);

    let train_spy = |game: &mut Game| {
        let order = Production::Unit(UnitKind::Spy.into());
        let cost = query::production_cost_in_city(&rules, game, host, &order).unwrap();
        production::select(&rules, game, host, order).unwrap();
        production::add(&rules, game, host, cost).unwrap();
        assert!(engine::complete_city_production(
            &rules,
            game,
            host,
            &mut Vec::new()
        ));
        *game.players.get(OWNER).unwrap().units.last().unwrap()
    };
    let spy = train_spy(&mut game);
    let traveling = train_spy(&mut game);
    espionage::apply(
        &rules,
        &mut game,
        OWNER,
        espionage::Command::Travel {
            spy: traveling,
            city: host,
        },
    );

    let mut add_unit = |owner, q, kind: UnitKind, experience| {
        let id = game.units.insert(Unit {
            owner,
            plot: plot(&game, q, 5),
            kind: kind.into(),
            hp: 100,
            movement: c6_sim::MovementPoints::ONE,
            experience,
            ..Unit::default()
        });
        game.players.get_mut(owner).unwrap().units.push(id);
        id
    };
    let novice = add_unit(OWNER, 4, UnitKind::Warrior, 4);
    let veteran = add_unit(OWNER, 5, UnitKind::Warrior, 38);
    let ready = add_unit(OWNER, 6, UnitKind::Warrior, 15);
    let locked = add_unit(OWNER, 7, UnitKind::Warrior, 3);
    let builder = add_unit(OWNER, 8, UnitKind::Builder, 0);
    let rival = add_unit(RIVAL, 9, UnitKind::Warrior, 4);
    game.units
        .get_mut(veteran)
        .unwrap()
        .promotions
        .insert_id(PromotionId::Battlecry);
    tactics::grant_free_promotion(&rules, &mut game, locked, 1).unwrap();

    let encounter = tactics::Experience::Unit {
        own_strength: 20,
        enemy_strength: 20,
        ranged: false,
        initiated: true,
        defeated_enemy: false,
        opponent: c6_sim::model::PlayerKind::Major,
    };
    assert_eq!(
        tactics::experience_gain(&rules, &game, veteran, encounter),
        4
    );
    select_wonder(&rules, &mut game, host, WonderKind::TerracottaArmy, site);
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));
    let completion = game.flow.pending_events.pop_back().unwrap();
    ordinary_content::on_event(&rules, &mut game, &completion);

    for (unit, experience, credits) in [
        (novice, 15, 0),
        (veteran, 45, 0),
        (ready, 15, 0),
        (locked, 3, 1),
        (builder, 0, 0),
        (rival, 4, 0),
    ] {
        assert_eq!(game.units.get(unit).unwrap().experience, experience);
        assert_eq!(tactics::free_promotion_count(&game, unit), credits);
    }
    assert_eq!(
        tactics::experience_gain(&rules, &game, veteran, encounter),
        0
    );
    let spy_state = &game.systems.espionage.spies[&spy];
    assert!(spy_state.promotion_pending);
    assert_eq!(spy_state.promotion_offers.len(), 3);
    assert!(!game.systems.espionage.spies[&traveling].promotion_pending);
    let spy_promotion = spy_state.promotion_offers[0];

    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.execute(
        OWNER,
        Command::System(SystemCommand::Tactics(tactics::Command::Promote {
            unit: veteran,
            promotion: PromotionId::Commando,
        })),
    )
    .unwrap();
    sim.execute(
        OWNER,
        Command::System(SystemCommand::Espionage(espionage::Command::Promote {
            spy,
            promotion: spy_promotion,
        })),
    )
    .unwrap();
    ordinary_content::on_event(&sim.rules, &mut sim.game, &completion);
    let spy_state = &sim.game.systems.espionage.spies[&spy];
    assert_eq!(spy_state.level, 1);
    assert!(!spy_state.promotion_pending);
    assert_eq!(sim.game.units.get(veteran).unwrap().experience, 45);
    assert_eq!(tactics::promotion_level(&sim.game, veteran), 2);
    assert_eq!(tactics::free_promotion_count(&sim.game, veteran), 0);
    assert_eq!(
        tactics::experience_gain(&sim.rules, &sim.game, veteran, encounter),
        4
    );
}

#[test]
fn territory_terrain_conditions_require_a_city_and_positive_minimum() {
    let (mut rules, game) = fixture();
    for (recipient, minimum) in [(RecipientKind::Plot, 5), (RecipientKind::City, 0)] {
        let definition = rules
            .wonders
            .get_mut(WonderKind::AmundsenScottResearchStation)
            .unwrap();
        definition.modifier_rules = vec![Rule {
            recipient,
            conditions: vec![RecipientCondition::CityTerritoryTerrain {
                terrain: Terrain::Snow,
                radius: 3,
                minimum,
            }],
            operations: vec![Operation::AddPercent(Value::Science(20))],
        }];
        assert_eq!(
            c6_sim::validation::validate_game(&rules, &game),
            Err("modifier territory terrain condition requires a city recipient and a positive minimum".into())
        );
    }
}

fn select_statue_of_liberty(rules: &Ruleset, game: &mut Game, host: CityId) -> PlotId {
    let harbor = plot(game, 10, 4);
    district(game, host, harbor, DistrictKind::Harbor, &[]);
    game.board.get_mut(harbor).unwrap().terrain = Terrain::Coast;
    let site = plot(game, 11, 4);
    claim(game, host, site).terrain = Terrain::Coast;
    ocean_row(game, 12..14, 4);
    ocean_row(game, 9..15, 3);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .civics
        .insert(CivicId::CivilEngineering);
    select_wonder(rules, game, host, WonderKind::StatueOfLiberty, site);
    site
}

#[test]
fn statue_of_liberty_blocks_foment_unrest_but_indie_changes_loyalty_directly() {
    let (rules, mut protected) = fixture();
    let host = city(&mut protected, OWNER, 9, 4);
    let target = city(&mut protected, OWNER, 15, 4);
    city(&mut protected, RIVAL, 17, 1);
    let wonder = select_statue_of_liberty(&rules, &mut protected, host);
    assert!(engine::complete_city_production(
        &rules,
        &mut protected,
        host,
        &mut Vec::new()
    ));
    let venue = plot(&protected, 15, 3);
    district(
        &mut protected,
        target,
        venue,
        DistrictKind::TheaterSquare,
        &[BuildingKind::Amphitheater],
    );
    protected.players.get_mut(RIVAL).unwrap().met.insert(OWNER);
    let spy = protected.units.insert(Unit {
        owner: RIVAL,
        kind: UnitKind::Spy,
        plot: protected.cities.get(target).unwrap().plot,
        hp: 100,
        ..Default::default()
    });
    let band = protected.units.insert(Unit {
        owner: RIVAL,
        kind: UnitKind::RockBand,
        plot: venue,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        ..Default::default()
    });
    protected
        .players
        .get_mut(RIVAL)
        .unwrap()
        .units
        .extend([spy, band]);
    protected.systems.espionage.spies.insert(
        spy,
        Spy {
            owner: RIVAL,
            level: 0,
            promotions: Default::default(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Default::default(),
            status: MissionState::Ready {
                city: target,
                owner: OWNER,
            },
            intel: vec![],
        },
    );
    protected.systems.culture.rock_bands.bands.insert(
        band,
        Band {
            owner: RIVAL,
            name: "Test Band".into(),
            level: 1,
            album_sales: 0,
            promotions: [rock_bands::Promotion::Indie].into(),
            offered: vec![],
            performed: Default::default(),
        },
    );

    let mut control = protected.clone();
    production::wonder_site_removed(&rules, &mut control, wonder);
    let start = espionage::Command::Start {
        spy,
        mission: Mission::FomentUnrest,
        district: None,
    };
    let concert = rock_bands::Command::Concert { unit: band };
    for game in [&mut protected, &mut control] {
        espionage::validate(&rules, game, RIVAL, &start).unwrap();
        espionage::apply(&rules, game, RIVAL, start.clone());
        rock_bands::validate(&rules, game, RIVAL, &concert).unwrap();
    }
    let MissionState::Active { due, .. } = protected.systems.espionage.spies[&spy].status else {
        panic!("Foment Unrest must be active");
    };
    assert_eq!(
        protected.systems.espionage.spies[&spy].status,
        control.systems.espionage.spies[&spy].status
    );
    let seed = (0..1000)
        .find(|&seed| c6_sim::rng::Rng::new(seed).below(216).unwrap() == 215)
        .unwrap();
    for game in [&mut protected, &mut control] {
        game.rng.gameplay = c6_sim::rng::Rng::new(seed);
        game.turn = due;
    }
    let events = espionage::on_player_turn(&rules, &mut protected, RIVAL);
    assert_eq!(
        events,
        espionage::on_player_turn(&rules, &mut control, RIVAL)
    );
    assert!(events.iter().any(|event| event.contains("success=true")));
    let agent = &protected.systems.espionage.spies[&spy];
    assert_eq!(agent.level, 0);
    assert!(agent.promotion_pending);
    assert_eq!(protected.cities.get(target).unwrap().loyalty, 100);
    assert_eq!(control.cities.get(target).unwrap().loyalty, 80);

    assert_eq!(
        rock_bands::apply(&rules, &mut protected, RIVAL, concert.clone()),
        rock_bands::apply(&rules, &mut control, RIVAL, concert),
    );
    assert_eq!(protected.cities.get(target).unwrap().loyalty, 60);
    assert_eq!(control.cities.get(target).unwrap().loyalty, 40);
    assert_eq!(protected.rng, control.rng);
}

#[test]
fn colossus_adds_host_gold_and_grants_one_trader_on_completion() {
    let (rules, mut game) = fixture();
    let other = city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let rival = city(&mut game, RIVAL, 11, 0);
    game.cities.get_mut(host).unwrap().amenities_bonus = 1;
    let harbor = plot(&game, 10, 3);
    district(&mut game, host, harbor, DistrictKind::Harbor, &[]);
    game.board.get_mut(harbor).unwrap().terrain = Terrain::Coast;
    let site = plot(&game, 10, 4);
    claim(&mut game, host, site).terrain = Terrain::Coast;
    ocean_row(&mut game, 11..19, 4);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert(TechnologyId::Shipbuilding);

    select_wonder(&rules, &mut game, host, WonderKind::Colossus, site);
    let cities = [host, other, rival];
    let before = cities.map(|id| query::city_yields(&rules, &game, id));
    let capacity = query::trade_capacity(&rules, &game, OWNER);
    assert_eq!(query::owned_trader_count(&rules, &game, OWNER), 0);
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));
    let completion = game.flow.pending_events.pop_back().unwrap();
    assert!(
        matches!(&completion, GameEvent::ProductionCompleted { item: Production::Wonder { kind, .. }, .. } if *kind == WonderKind::Colossus)
    );
    for (id, original) in cities.into_iter().zip(before) {
        assert_eq!(
            query::city_yields(&rules, &game, id) - original,
            Yields {
                gold: if id == host { 300 } else { 0 },
                ..Yields::ZERO
            }
        );
    }
    assert_eq!(query::trade_capacity(&rules, &game, OWNER), capacity + 1);
    assert_eq!(query::owned_trader_count(&rules, &game, OWNER), 0);

    // The completion event carries the grant and can be delivered again safely.
    for _ in 0..2 {
        ordinary_content::on_event(&rules, &mut game, &completion);
        assert_eq!(query::owned_trader_count(&rules, &game, OWNER), 1);
        assert_eq!(query::owned_trader_count(&rules, &game, RIVAL), 0);
    }
}

#[test]
fn temple_of_artemis_amenities_follow_owned_improvements_and_tile_swaps() {
    let (mut rules, mut game) = fixture();
    game.systems.luxury_amenities = None;
    let key = WonderKind::TempleOfArtemis;
    let host = city(&mut game, OWNER, 8, 4);
    let friendly = city(&mut game, OWNER, 13, 4);
    let rival = city(&mut game, RIVAL, 9, 0);
    let site = plot(&game, 9, 4);
    claim(&mut game, host, site);
    let camp = plot(&game, 8, 5);
    let pasture = plot(&game, 11, 4);
    let plantation = plot(&game, 9, 8);
    let far = plot(&game, 14, 4);
    let mine = plot(&game, 12, 4);
    let rival_camp = plot(&game, 9, 2);
    for (city, plot, kind) in [
        (host, camp, ImprovementKind::Camp),
        (host, pasture, ImprovementKind::Pasture),
        (friendly, plantation, ImprovementKind::Plantation),
        (friendly, far, ImprovementKind::Camp),
        (friendly, mine, ImprovementKind::Mine),
        (rival, rival_camp, ImprovementKind::Camp),
    ] {
        claim(&mut game, city, plot).improvement = Some(Improvement {
            kind,
            pillaged: false,
        });
    }
    assert_eq!(game.board.distance(site, plantation), Some(4));
    assert_eq!(game.board.distance(plot(&game, 13, 4), plantation), Some(4));
    assert_eq!(game.board.distance(site, far), Some(5));
    rules.resources.insert(
        ResourceKind::Jeans,
        ResourceDef {
            class: ResourceClass::Luxury,
            acquisition: ResourceAcquisition::Granted,
            amenity_cities: 1,
            ..Default::default()
        },
    );
    let owner = game.players.get_mut(OWNER).unwrap();
    owner.technologies.insert(TechnologyId::Archery);
    owner.resources.insert(ResourceKind::Jeans, 1);
    game.cities.get_mut(host).unwrap().amenities_bonus = 2;
    game.cities.get_mut(friendly).unwrap().amenities_bonus = 3;

    let cities = [host, friendly, rival];
    let ordinary = |game: &Game| cities.map(|city| ordinary_content::amenities(&rules, game, city));
    let before = cities.map(|city| query::amenities(&rules, &game, city));
    select_wonder(&rules, &mut game, host, key, site);
    assert_eq!(ordinary(&game), [0; 3]);
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new(),
    ));
    assert_eq!(ordinary(&game), [2, 1, 0]);
    assert_eq!(
        cities.map(|city| query::amenities(&rules, &game, city)),
        [before[0] + 2, before[1] + 1, before[2]]
    );
    let luxury = |game: &Game| cities.map(|city| query::luxury_amenities(&rules, game, city));
    assert_eq!(luxury(&game), [0, 1, 0]);
    assert!(
        !game
            .cities
            .get(friendly)
            .unwrap()
            .worked_plots
            .contains(&plantation)
    );

    let grants = |game: &Game, city, plot| {
        wonder_modifiers(&rules, game, Recipient::Plot { city, plot })
            .filter(|grant| grant.adjustments.add.amenities != 0)
            .map(|grant| {
                assert_eq!(grant.wonder, key);
                (
                    grant.city,
                    grant.rule_index,
                    grant.adjustments.add.amenities,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(grants(&game, host, camp), [(host, Some(1), 1)]);
    assert_eq!(grants(&game, host, pasture), [(host, Some(2), 1)]);
    assert_eq!(grants(&game, friendly, plantation), [(host, Some(3), 1)]);
    assert!(grants(&game, host, plantation).is_empty());
    assert!(grants(&game, rival, rival_camp).is_empty());
    assert!(grants(&game, friendly, far).is_empty());

    let mut legacy = rules.clone();
    let definition = legacy.wonders.get_mut(key).unwrap();
    definition.modifier_rules.truncate(1);
    definition.effects.push(serde_json::from_str(
        r#"{"ImprovementAmenities":{"radius":4,"kinds":["camp","pasture","plantation"],"amount":1}}"#,
    ).unwrap());
    let check_legacy = |game: &Game| {
        for city in cities {
            assert_eq!(
                query::amenities(&rules, game, city),
                query::amenities(&legacy, game, city)
            );
            assert_eq!(
                query::city_yields(&rules, game, city),
                query::city_yields(&legacy, game, city)
            );
        }
    };
    check_legacy(&game);
    game.board
        .get_mut(plantation)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(ordinary(&game), [2, 0, 0]);
    assert!(grants(&game, friendly, plantation).is_empty());
    check_legacy(&game);
    game.board
        .get_mut(plantation)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = false;

    let swap = city_economy::Command::SwapTile {
        from_city: host,
        city: friendly,
        plot: pasture,
    };
    city_economy::validate(&rules, &game, OWNER, &swap).unwrap();
    city_economy::apply(&rules, &mut game, OWNER, swap);
    assert_eq!(ordinary(&game), [1, 2, 0]);
    assert!(grants(&game, host, pasture).is_empty());
    assert_eq!(grants(&game, friendly, pasture), [(host, Some(2), 1)]);
    assert_eq!(luxury(&game), [1, 0, 0]);
    check_legacy(&game);

    engine::transfer_city(&rules, &mut game, host, RIVAL).unwrap();
    assert_eq!(ordinary(&game), [1, 0, 1]);
    assert_eq!(grants(&game, rival, rival_camp), [(host, Some(1), 1)]);
    check_legacy(&game);

    game.board.get_mut(site).unwrap().wonder = None;
    assert_eq!(ordinary(&game), [0; 3]);
    assert!(grants(&game, rival, rival_camp).is_empty());
}

#[test]
fn wonder_appeal_uses_declared_plot_facts_and_keeps_serialized_flat_effects() {
    let (mut rules, mut game) = fixture();
    let host = city(&mut game, OWNER, 4, 4);
    let site = plot(&game, 4, 5);
    let local = plot(&game, 5, 4);
    let unassigned = plot(&game, 5, 5);
    let distant = plot(&game, 8, 4);
    claim(&mut game, host, site).wonder = Some(WonderKind::EiffelTower);
    claim(&mut game, host, local).feature = Some(Feature::Marsh);
    for tile in [unassigned, distant] {
        let plot = game.board.get_mut(tile).unwrap();
        plot.owner = Some(OWNER);
        plot.feature = Some(Feature::Marsh);
    }
    game.world.wonders.insert(WonderKind::EiffelTower, host);

    let wonder = rules.wonders.get_mut(WonderKind::EiffelTower).unwrap();
    wonder.effects = vec![
        serde_json::from_str(r#"{"Appeal":2}"#).unwrap(),
        serde_json::from_str(r#"{"CityAppeal":4}"#).unwrap(),
    ];
    wonder.modifier_rules[0].conditions.extend([
        RecipientCondition::WithinRadius(1),
        RecipientCondition::HasFeature(Feature::Marsh),
        RecipientCondition::NoImprovement,
        RecipientCondition::Fact(Condition::HasTechnology(TechnologyId::Writing)),
    ]);
    wonder.modifier_rules[0].operations = vec![
        Operation::Add(Value::Appeal(10)),
        Operation::Add(Value::Appeal(-3)),
    ];
    let check = |game: &Game, expected| {
        assert_eq!(
            [local, unassigned, distant]
                .map(|tile| ordinary_content::appeal_bonus(&rules, game, tile)),
            expected
        );
    };
    check(&game, [6, 2, 2]);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert(TechnologyId::Writing);
    check(&game, [13, 9, 2]);
    game.board.get_mut(unassigned).unwrap().feature = None;
    check(&game, [13, 2, 2]);
}

#[test]
fn wonder_plot_amenity_rules_require_owned_plot_scope_and_flat_values() {
    let mut rules = Ruleset::stock();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let key = WonderKind::TempleOfArtemis;
    validate_game(&rules, &game).unwrap();
    let valid = rules.wonders[key].modifier_rules[1].clone();
    let mut invalid = vec![
        Rule {
            recipient: RecipientKind::PlotInCityContext,
            ..valid.clone()
        },
        Rule {
            operations: vec![Operation::AddPercent(Value::Amenities(1))],
            ..valid.clone()
        },
        Rule {
            operations: vec![
                Operation::Add(Value::Amenities(1)),
                Operation::AddPercent(Value::Amenities(25)),
            ],
            ..valid.clone()
        },
    ];
    let mut missing_owner = valid.clone();
    missing_owner.conditions.remove(0);
    invalid.push(missing_owner);
    let mut unknown = valid;
    rules.improvements.remove(ImprovementKind::WindFarm);
    unknown.conditions[1] = RecipientCondition::OperatingImprovement(ImprovementKind::WindFarm);
    invalid.push(unknown);
    for rule in invalid {
        rules.wonders.get_mut(key).unwrap().modifier_rules = vec![rule];
        assert!(
            validate_game(&rules, &game)
                .unwrap_err()
                .contains("modifier")
        );
    }
}

#[test]
fn wonder_plot_amenities_compose_with_other_plot_conditions_and_yields() {
    let (mut rules, mut game) = fixture();
    let key = WonderKind::TempleOfArtemis;
    rules.wonders.get_mut(key).unwrap().modifier_rules = vec![Rule {
        recipient: RecipientKind::Plot,
        conditions: vec![
            RecipientCondition::SameOwner,
            RecipientCondition::HasFeature(Feature::Marsh),
            RecipientCondition::NoImprovement,
        ],
        operations: vec![
            Operation::Add(Value::Amenities(2)),
            Operation::Add(Value::Food(100)),
        ],
    }];
    let pristine = new_game(&rules, GameConfig::default()).unwrap();
    validate_game(&rules, &pristine).unwrap();

    let host = city(&mut game, OWNER, 4, 4);
    let recipient = city(&mut game, OWNER, 9, 4);
    let marsh = plot(&game, 10, 4);
    claim(&mut game, recipient, marsh).feature = Some(Feature::Marsh);
    game.world.wonders.insert(key, host);
    assert_eq!(ordinary_content::amenities(&rules, &game, recipient), 2);
    assert_eq!(
        ordinary_content::plot_yields(&rules, &game, recipient, marsh).food,
        100
    );

    game.board.get_mut(marsh).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    assert_eq!(ordinary_content::amenities(&rules, &game, recipient), 0);
    assert_eq!(
        ordinary_content::plot_yields(&rules, &game, recipient, marsh).food,
        0
    );
}

#[test]
fn wonder_neighborhood_amenity_rules_require_host_scope_range_and_flat_values() {
    let mut rules = Ruleset::stock();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let key = WonderKind::HueyTeocalli;
    let valid = rules.wonders[key].modifier_rules[1].clone();
    let mut site_only = valid.clone();
    site_only.conditions[1] = RecipientCondition::WithinRadius(0);
    rules.wonders.get_mut(key).unwrap().modifier_rules = vec![site_only];
    validate_game(&rules, &game).unwrap();

    for (conditions, operations) in [
        (
            vec![
                RecipientCondition::WithinRadius(1),
                RecipientCondition::Lake,
            ],
            valid.operations.clone(),
        ),
        (
            vec![RecipientCondition::SameCity, RecipientCondition::Lake],
            valid.operations.clone(),
        ),
        (
            vec![
                RecipientCondition::SameCity,
                RecipientCondition::WithinRadius(2),
            ],
            valid.operations.clone(),
        ),
        (
            valid.conditions.clone(),
            vec![Operation::AddPercent(Value::Amenities(1))],
        ),
        (
            valid.conditions.clone(),
            vec![
                Operation::Add(Value::Amenities(1)),
                Operation::Add(Value::Food(100)),
            ],
        ),
    ] {
        rules.wonders.get_mut(key).unwrap().modifier_rules = vec![Rule {
            conditions,
            operations,
            ..valid.clone()
        }];
        assert!(
            validate_game(&rules, &game)
                .unwrap_err()
                .contains("modifier")
        );
    }
}

#[test]
fn huey_placement_uses_connected_water_without_publishing_the_hidden_tile() {
    use c6_sim::action_space::Availability;

    let (mut rules, mut game) = fixture();
    let host = city(&mut game, OWNER, 4, 4);
    let center = game.cities.get(host).unwrap().plot;
    let site = plot(&game, 5, 4);
    let hidden = plot(&game, 14, 4);
    claim(&mut game, host, site).terrain = Terrain::Ocean;
    for q in 6..=13 {
        let water = plot(&game, q, 4);
        game.board.get_mut(water).unwrap().terrain = Terrain::Coast;
    }

    let charted: std::collections::BTreeMap<_, _> = game
        .board
        .ids()
        .filter(|&id| id != hidden)
        .map(|id| (id, game.board.get(id).unwrap().clone()))
        .collect();
    let player = game.players.get_mut(OWNER).unwrap();
    player.technologies.insert(TechnologyId::MilitaryTactics);
    player.visible = [site, center].into_iter().collect();
    player.discovered = charted.keys().copied().collect();
    player.known_plots = charted.into();

    let mut sim = Simulator {
        rules: std::sync::Arc::new(rules),
        game,
    };
    let kind = WonderKind::HueyTeocalli;
    let command = Command::SetProduction {
        city: host,
        production: Production::Wonder {
            kind,
            plot: site,
            layout: WonderLayout::SinglePlot,
        },
    };
    let offer = |sim: &Simulator| {
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&command)
            .cloned()
    };
    let truth =
        |sim: &Simulator| ordinary_content::wonder_allowed(&sim.rules, &sim.game, host, kind, site);
    let remember_hidden = |sim: &mut Simulator| {
        let terrain = sim.game.board.get(hidden).unwrap().clone();
        let player = sim.game.players.get_mut(OWNER).unwrap();
        player.discovered.insert(hidden);
        player.known_plots.insert(hidden, terrain);
    };

    assert!(truth(&sim).is_ok());
    assert!(sim.validate(OWNER, &command).is_ok());
    assert!(sim.player_view().unwrap().known_plot(hidden).is_none());

    for terrain in [Terrain::Coast, Terrain::Ocean] {
        sim.game.board.get_mut(hidden).unwrap().terrain = terrain;
        assert!(truth(&sim).unwrap_err().contains("requirement Lake unmet"));
        assert!(sim.validate(OWNER, &command).is_err());
        assert_eq!(offer(&sim), None);
        assert!(sim.player_view().unwrap().known_plot(hidden).is_none());
    }
    remember_hidden(&mut sim);
    assert_eq!(offer(&sim), None);
    sim.game.board.get_mut(hidden).unwrap().terrain = Terrain::Grassland;
    remember_hidden(&mut sim);
    assert_eq!(offer(&sim), Some(Availability::Known));
    assert!(truth(&sim).is_ok());
}

#[test]
fn huey_lake_amenities_count_the_site_locally_and_yields_follow_the_owner() {
    let (mut rules, mut game) = fixture();
    let host = city(&mut game, OWNER, 9, 4);
    let friendly = city(&mut game, OWNER, 4, 4);
    let rival = city(&mut game, RIVAL, 17, 4);
    let site = plot(&game, 10, 4);
    claim(&mut game, host, site).terrain = Terrain::Coast;
    let unassigned = plot(&game, 10, 3);
    game.board.get_mut(unassigned).unwrap().terrain = Terrain::Coast;
    let foreign_adjacent = plot(&game, 11, 4);
    claim(&mut game, rival, foreign_adjacent).terrain = Terrain::Ocean;
    let distant_lake = plot(&game, 12, 4);
    game.board.get_mut(distant_lake).unwrap().terrain = Terrain::Coast;
    let friendly_lake = plot(&game, 5, 4);
    claim(&mut game, friendly, friendly_lake).terrain = Terrain::Coast;
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert(TechnologyId::MilitaryTactics);
    rules
        .wonders
        .get_mut(WonderKind::HueyTeocalli)
        .unwrap()
        .modifier_rules
        .push(Rule {
            recipient: RecipientKind::Plot,
            conditions: vec![RecipientCondition::SameOwner, RecipientCondition::Lake],
            operations: vec![Operation::Add(Value::Gold(17))],
        });
    let cities = [host, friendly, rival];
    let amenity_baseline = cities.map(|city| ordinary_content::amenities(&rules, &game, city));
    let check_amenities = |rules: &Ruleset, game: &Game, grant| {
        let mut expected = amenity_baseline;
        expected[0] += grant;
        assert_eq!(
            cities.map(|city| ordinary_content::amenities(rules, game, city)),
            expected
        );
    };
    let tile_baseline = query::worked_plot_yields(&rules, &game, friendly, friendly_lake);
    select_wonder(&rules, &mut game, host, WonderKind::HueyTeocalli, site);
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));
    let lake_yields = Yields {
        food: 100,
        production: 100,
        ..Yields::ZERO
    };
    let mut legacy = rules.clone();
    let definition = legacy.wonders.get_mut(WonderKind::HueyTeocalli).unwrap();
    definition
        .modifier_rules
        .retain(|rule| rule.recipient == RecipientKind::Plot);
    definition
        .effects
        .push(WonderEffect::LakeYields(lake_yields));
    definition
        .effects
        .push(serde_json::from_str(r#""LakeAmenities""#).unwrap());
    let grant = wonder_modifiers(
        &legacy,
        &game,
        Recipient::Plot {
            city: host,
            plot: foreign_adjacent,
        },
    )
    .next()
    .unwrap();
    assert_eq!(
        (grant.wonder, grant.city, grant.rule_index),
        (WonderKind::HueyTeocalli, host, None)
    );
    assert_eq!(grant.adjustments.add.yields, lake_yields);
    assert_eq!(
        ordinary_content::plot_yields(&legacy, &game, rival, foreign_adjacent),
        Yields::ZERO
    );
    assert_eq!(
        ordinary_content::plot_yields(&rules, &game, host, distant_lake),
        lake_yields
    );
    check_amenities(&rules, &game, 3);
    check_amenities(&legacy, &game, 2);
    assert_eq!(
        query::worked_plot_yields(&rules, &game, friendly, friendly_lake),
        tile_baseline
            + Yields {
                gold: 17,
                ..lake_yields
            }
    );
    assert_eq!(
        ordinary_content::plot_yields(&rules, &game, host, unassigned),
        lake_yields
    );
    assert_eq!(
        ordinary_content::plot_yields(&rules, &game, host, foreign_adjacent),
        lake_yields
    );
    assert_eq!(
        query::worked_plot_yields(&rules, &game, host, unassigned),
        Yields::ZERO
    );
    assert_eq!(
        ordinary_content::plot_yields(&rules, &game, rival, foreign_adjacent),
        Yields::ZERO
    );
    ocean_row(&mut game, 0..9, 3);
    assert_eq!(
        ordinary_content::plot_yields(&rules, &game, friendly, friendly_lake),
        Yields::ZERO
    );

    assert_eq!(
        ordinary_content::plot_yields(&legacy, &game, friendly, friendly_lake),
        Yields::ZERO
    );
    engine::transfer_city(&rules, &mut game, host, RIVAL).unwrap();
    check_amenities(&rules, &game, 3);
    check_amenities(&legacy, &game, 2);
    assert_eq!(
        ordinary_content::plot_yields(&rules, &game, rival, foreign_adjacent),
        Yields {
            gold: 17,
            ..lake_yields
        }
    );
}

#[test]
fn ruhr_valley_requires_an_operating_mine_or_quarry_in_its_city_context() {
    let (rules, mut game) = fixture();
    let host = city(&mut game, OWNER, 9, 4);
    let friendly = city(&mut game, OWNER, 4, 4);
    let site = plot(&game, 10, 4);
    claim(&mut game, host, site).wonder = Some(WonderKind::RuhrValley);
    game.world.wonders.insert(WonderKind::RuhrValley, host);
    let tile = plot(&game, 8, 4);
    claim(&mut game, host, tile);

    let mut legacy = rules.clone();
    let definition = legacy.wonders.get_mut(WonderKind::RuhrValley).unwrap();
    definition.modifier_rules.truncate(1);
    definition
        .effects
        .push(WonderEffect::MineQuarryProduction(100));
    for (kind, pillaged, amount) in [
        (ImprovementKind::Mine, false, 100),
        (ImprovementKind::Mine, true, 0),
        (ImprovementKind::Quarry, false, 100),
        (ImprovementKind::Quarry, true, 0),
        (ImprovementKind::Farm, false, 0),
    ] {
        game.board.get_mut(tile).unwrap().improvement = Some(Improvement { kind, pillaged });
        assert_eq!(
            ordinary_content::plot_yields(&rules, &game, host, tile).production,
            amount
        );
        assert_eq!(
            ordinary_content::plot_yields(&rules, &game, friendly, tile).production,
            0
        );
        assert_eq!(
            query::worked_plot_yields(&rules, &game, host, tile),
            query::worked_plot_yields(&legacy, &game, host, tile)
        );
    }
    game.board
        .get_mut(tile)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .kind = ImprovementKind::Mine;
    legacy
        .wonders
        .get_mut(WonderKind::RuhrValley)
        .unwrap()
        .effects
        .extend([
            WonderEffect::MineQuarryProduction(i32::MAX),
            WonderEffect::MineQuarryProduction(-23),
        ]);
    assert_eq!(
        ordinary_content::plot_yields(&legacy, &game, host, tile).production,
        i32::MAX - 23
    );
}

#[test]
fn petra_adds_yields_only_to_the_host_citys_owned_desert_without_floodplains() {
    let (rules, mut game) = fixture();
    let other = city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let rival = city(&mut game, RIVAL, 11, 0);
    game.cities.get_mut(host).unwrap().amenities_bonus = 1;
    let site = plot(&game, 10, 4);
    claim(&mut game, host, site).terrain = Terrain::Desert;
    let desert = plot(&game, 8, 4);
    claim(&mut game, host, desert).terrain = Terrain::Desert;
    let hills = plot(&game, 8, 5);
    let desert_hills = claim(&mut game, host, hills);
    desert_hills.terrain = Terrain::Desert;
    desert_hills.hills = true;
    let floodplains = plot(&game, 9, 3);
    let floodplain = claim(&mut game, host, floodplains);
    floodplain.terrain = Terrain::Desert;
    floodplain.feature = Some(Feature::Floodplains);
    let grassland = plot(&game, 10, 3);
    claim(&mut game, host, grassland);
    let friendly_desert = plot(&game, 7, 4);
    claim(&mut game, other, friendly_desert).terrain = Terrain::Desert;
    let foreign_desert = plot(&game, 10, 1);
    claim(&mut game, rival, foreign_desert).terrain = Terrain::Desert;
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert(TechnologyId::Mathematics);

    select_wonder(&rules, &mut game, host, WonderKind::Petra, site);
    let command = city_economy::Command::LockTile {
        city: host,
        plot: desert,
        locked: true,
    };
    city_economy::validate(&rules, &game, OWNER, &command).unwrap();
    city_economy::apply(&rules, &mut game, OWNER, command);
    let cases = [
        (host, desert, true),
        (host, hills, true),
        (host, floodplains, false),
        (host, grassland, false),
        (other, friendly_desert, false),
        (rival, foreign_desert, false),
        (host, friendly_desert, false),
        (host, foreign_desert, false),
    ];
    let before = cases.map(|(city, plot, _)| query::worked_plot_yields(&rules, &game, city, plot));
    let before_city = query::city_yields(&rules, &game, host);
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));

    let petra = Yields {
        food: 200,
        production: 100,
        gold: 200,
        ..Yields::ZERO
    };
    for ((city, plot, eligible), original) in cases.into_iter().zip(before) {
        assert_eq!(
            query::worked_plot_yields(&rules, &game, city, plot) - original,
            if eligible { petra } else { Yields::ZERO },
            "city {city:?}, plot {plot:?}"
        );
    }
    assert_eq!(query::city_yields(&rules, &game, host) - before_city, petra);
}

#[test]
fn stock_wonder_points_use_flat_rules_for_the_host_city() {
    use Class::*;

    let rules = Ruleset::stock();
    let expected: &[(WonderKind, &[(Class, i32)])] = &[
        (WonderKind::Alhambra, &[(General, 200)]),
        (
            WonderKind::AmundsenScottResearchStation,
            &[(Scientist, 500)],
        ),
        (WonderKind::BigBen, &[(Merchant, 300)]),
        (
            WonderKind::BolshoiTheatre,
            &[(Writer, 200), (Musician, 200)],
        ),
        (WonderKind::Broadway, &[(Writer, 300), (Musician, 300)]),
        (WonderKind::CasaDeContratacion, &[(Merchant, 300)]),
        (WonderKind::Colossus, &[(Admiral, 100)]),
        (WonderKind::GreatLibrary, &[(Scientist, 100), (Writer, 100)]),
        (WonderKind::GreatLighthouse, &[(Admiral, 100)]),
        (WonderKind::GreatZimbabwe, &[(Merchant, 200)]),
        (WonderKind::Hermitage, &[(Artist, 300)]),
        (WonderKind::OxfordUniversity, &[(Scientist, 300)]),
        (WonderKind::SydneyOperaHouse, &[(Musician, 500)]),
        (WonderKind::TerracottaArmy, &[(General, 100)]),
        (WonderKind::TorreDeBelem, &[(Admiral, 100)]),
        (WonderKind::UniversityOfSankore, &[(Scientist, 200)]),
        (WonderKind::VenetianArsenal, &[(Engineer, 200)]),
    ];
    for (key, definition) in rules.wonders.iter() {
        assert!(
            !definition
                .effects
                .iter()
                .any(|effect| matches!(effect, WonderEffect::GreatPeople { .. })),
            "{key}"
        );
        let actual: Vec<_> = definition
            .modifier_rules
            .iter()
            .flat_map(|rule| {
                rule.operations.iter().filter_map(|&operation| {
                    let Operation::Add(Value::GreatPersonPoints { class, amount }) = operation
                    else {
                        return None;
                    };
                    assert_eq!(rule.recipient, RecipientKind::City);
                    assert_eq!(rule.conditions, [RecipientCondition::SameCity]);
                    Some((class, amount))
                })
            })
            .collect();
        let expected = expected
            .iter()
            .find_map(|(wonder, points)| (*wonder == key).then_some(*points))
            .unwrap_or_default();
        assert_eq!(actual, expected, "{key}");
    }
}

#[test]
fn wonder_points_stack_with_legacy_grants_and_follow_the_captured_city() {
    let (mut rules, mut game) = fixture();
    let friendly = city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let rival = city(&mut game, RIVAL, 11, 0);
    let theater = plot(&game, 8, 4);
    district(
        &mut game,
        host,
        theater,
        DistrictKind::TheaterSquare,
        &[BuildingKind::Amphitheater],
    );
    let site = plot(&game, 8, 5);
    claim(&mut game, host, site);
    let owner = game.players.get_mut(OWNER).unwrap();
    owner
        .civics
        .extend([CivicId::MassMedia, CivicId::PoliticalPhilosophy]);
    owner.government = Some(GovernmentKind::ClassicalRepublic);
    owner.governors.push(Governor {
        city: Some(host),
        promotions: [Promotion::Grants].into(),
        established_turn: 0,
        ..Governor::new(GovernorKind::Pingala)
    });
    let legacy: WonderEffect =
        serde_json::from_str(r#"{"GreatPeople":{"class":"Writer","points":137}}"#).unwrap();
    rules
        .wonders
        .get_mut(WonderKind::Broadway)
        .unwrap()
        .effects
        .push(legacy);

    let city_points = |game: &Game, city| culture::city_great_people_points(&rules, game, city);
    let player_points =
        |game: &Game, player| culture::great_people_points_per_turn(&rules, game, player);
    select_wonder(&rules, &mut game, host, WonderKind::Broadway, site);
    assert_eq!(city_points(&game, host)[&Class::Writer], 400);
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new(),
    ));
    let points = city_points(&game, host);
    assert_eq!(points[&Class::Writer], (200 + 300 + 137) * 2);
    assert_eq!(points[&Class::Musician], (100 + 300) * 2);
    assert_eq!(points[&Class::Artist], 100 * 2);
    assert_eq!(player_points(&game, OWNER)[&Class::Writer], 1465);

    game.world.wonders.insert(WonderKind::Oracle, host);
    let points = city_points(&game, host);
    assert_eq!(points[&Class::Writer], (200 + 300 + 137 + 200) * 2);
    assert_eq!(points[&Class::Musician], (100 + 300 + 200) * 2);
    assert_eq!(points[&Class::Artist], (100 + 200) * 2);
    assert_eq!(player_points(&game, OWNER)[&Class::Writer], 1925);
    assert_eq!(player_points(&game, RIVAL)[&Class::Writer], 0);

    engine::transfer_city(&rules, &mut game, host, RIVAL).unwrap();
    for other in [friendly, rival] {
        assert_eq!(city_points(&game, other)[&Class::Writer], 0);
    }
    assert_eq!(player_points(&game, OWNER)[&Class::Writer], 0);
    assert_eq!(player_points(&game, RIVAL)[&Class::Writer], 837);
}

#[test]
fn wonder_housing_and_point_rules_reject_percentages_and_non_city_recipients() {
    let mut rules = Ruleset::stock();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let points = Value::GreatPersonPoints {
        class: Class::Writer,
        amount: 137,
    };
    for value in [Value::Housing(1), points] {
        for (recipient, operation, valid) in [
            (RecipientKind::City, Operation::Add(value), true),
            (RecipientKind::City, Operation::AddPercent(value), false),
            (RecipientKind::Plot, Operation::Add(value), false),
            (
                RecipientKind::PlotInCityContext,
                Operation::Add(value),
                false,
            ),
            (RecipientKind::Unit, Operation::Add(value), false),
        ] {
            rules
                .wonders
                .get_mut(WonderKind::Broadway)
                .unwrap()
                .modifier_rules = vec![Rule {
                recipient,
                conditions: if recipient == RecipientKind::Unit {
                    vec![
                        RecipientCondition::SameOwner,
                        RecipientCondition::UnitDomain(Domain::Sea),
                    ]
                } else {
                    vec![RecipientCondition::SameCity]
                },
                operations: vec![operation],
            }];
            let result = validate_game(&rules, &game);
            if valid {
                result.unwrap();
            } else {
                let error = result.unwrap_err();
                assert!(
                    error.contains("wonder") && error.contains("modifier"),
                    "{error}"
                );
            }
        }
    }
}
