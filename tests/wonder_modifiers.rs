use super::configuration_fixture;
use c6_sim::model::DistrictKind;
use c6_sim::{
    capital::CapitalIdentity,
    city_economy,
    civilization::CivilizationSelection,
    culture::{self, Class},
    diplomacy,
    engine::{self, Command, GameEvent, Simulator},
    environment,
    espionage::{self, Mission, MissionState, Spy},
    geography::ContinentId,
    hex::{Board, Hex},
    ids::{CityId, PlayerId, PlotId},
    model::{
        City, District, Feature, Game, Governor, Improvement, Plot, Production, Terrain, Unit,
        WonderLayout,
    },
    modifier::{
        Condition, Effect, Modifier, Operation, Recipient, RecipientCondition, RecipientKind, Rule,
        Target, Value, wonder_modifiers,
    },
    ordinary_content::{self, CityCondition, PolicyEffect, WonderEffect, WonderGrant},
    production, query,
    query::housing::{HousingContribution, HousingSource, breakdown},
    rock_bands::{self, Band},
    rules::{Domain, ResourceAcquisition, ResourceClass, ResourceDef, Ruleset},
    setup::{GameConfig, new_game, new_game_with_roster},
    systems::{self, CaptureDisposition, PendingCapture, SystemCommand},
    tactics, unit_economy,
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
        civilization: "rome".into(),
        leader: "trajan".into(),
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

fn district(game: &mut Game, city: CityId, plot: PlotId, kind: DistrictKind, buildings: &[&str]) {
    let district = game.districts.insert(District {
        city,
        plot,
        kind: kind,
        buildings: buildings.iter().map(|&key| key.into()).collect(),
        ..Default::default()
    });
    claim(game, city, plot).district = Some(district);
    game.cities.get_mut(city).unwrap().districts.push(district);
}

fn select_wonder(rules: &Ruleset, game: &mut Game, city: CityId, kind: &str, plot: PlotId) {
    let wonder = Production::Wonder {
        kind: kind.into(),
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
        &["barracks"],
    );
    let site = plot(&game, 5, 4);
    claim(&mut game, host, site);
    let owner = game.players.get_mut(OWNER).unwrap();
    owner.technologies.insert("construction".into());
    owner
        .civics
        .extend(["diplomatic_service".into(), "nationalism".into()]);
    configuration_fixture::repair_state(&mut rules, &mut game, OWNER);

    let train_spy = |game: &mut Game| {
        let order = Production::Unit("spy".into());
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

    let mut add_unit = |owner, q, kind: &str, experience| {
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
    let novice = add_unit(OWNER, 4, "warrior", 4);
    let veteran = add_unit(OWNER, 5, "warrior", 38);
    let ready = add_unit(OWNER, 6, "warrior", 15);
    let locked = add_unit(OWNER, 7, "warrior", 3);
    let builder = add_unit(OWNER, 8, "builder", 0);
    let rival = add_unit(RIVAL, 9, "warrior", 4);
    game.units
        .get_mut(veteran)
        .unwrap()
        .promotions
        .insert("battlecry".into());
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
    select_wonder(&rules, &mut game, host, "terracotta_army", site);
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
            promotion: "commando".into(),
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
fn pyramids_credits_each_eligible_unit_once_across_completion_training_and_capture() {
    const WONDER: &str = "pyramids";
    const CUSTOM_BUILDER: &str = "custom_builder";
    let (stock, template) = fixture();
    for (stock_rules, legacy) in [
        (true, None),
        (false, None),
        (false, Some(1)),
        (false, Some(0)),
    ] {
        let amount = legacy.unwrap_or(1);
        let mut rules = stock.clone();
        let mut game = template.clone();
        let builder = if stock_rules {
            "builder"
        } else {
            rules.id = "authored_pyramids".into();
            game.ruleset_id.clone_from(&rules.id);
            CUSTOM_BUILDER
        };
        if let Some(legacy) = legacy {
            let definition = rules.wonders.get_mut(WONDER).unwrap();
            definition
                .modifier_rules
                .retain(|rule| rule.recipient != RecipientKind::Unit);
            definition
                .effects
                .push(WonderEffect::BuilderCharges(legacy));
        }
        let builder_definition = rules.units["builder"].clone();
        rules
            .units
            .insert(CUSTOM_BUILDER.into(), builder_definition);
        let host = city(&mut game, OWNER, 4, 4);
        let rival_home = city(&mut game, RIVAL, 15, 4);
        let site = plot(&game, 5, 4);
        claim(&mut game, host, site).terrain = Terrain::Desert;
        game.players
            .get_mut(OWNER)
            .unwrap()
            .technologies
            .insert("masonry".into());
        let mut add_unit = |owner, q, kind: &str| {
            let id = game.units.insert(Unit {
                owner,
                plot: plot(&game, q, 5),
                kind: kind.into(),
                hp: 100,
                charges: 1,
                ..Unit::default()
            });
            game.players.get_mut(owner).unwrap().units.push(id);
            id
        };
        let original = add_unit(OWNER, 7, builder);
        let rival = add_unit(RIVAL, 14, builder);
        let settler = add_unit(OWNER, 8, "settler");
        let custom = stock_rules.then(|| add_unit(OWNER, 6, CUSTOM_BUILDER));
        let charges = |game: &Game, id| game.units.get(id).unwrap().charges;

        select_wonder(&rules, &mut game, host, WONDER, site);
        assert!(engine::complete_city_production(
            &rules,
            &mut game,
            host,
            &mut Vec::new(),
        ));
        if stock_rules {
            assert_eq!(charges(&game, original), 1 + amount);
        }
        let completion = game.flow.pending_events.pop_back().unwrap();
        for _ in 0..2 {
            ordinary_content::on_event(&rules, &mut game, &completion);
        }
        assert_eq!(charges(&game, original), 1 + amount);
        assert_eq!(charges(&game, rival), 1);
        assert_eq!(charges(&game, settler), 1);
        let free_builders: Vec<_> = game
            .units
            .iter()
            .filter(|(id, unit)| *id != original && *id != rival && unit.kind == "builder")
            .collect();
        assert_eq!(free_builders.len(), 1);
        let free = free_builders[0].0;
        assert_eq!(charges(&game, free), 3 + amount);

        let capture = |game: &mut Game, actor, previous_owner| {
            engine::transfer_city(&rules, game, host, actor).unwrap();
            ordinary_content::on_event(
                &rules,
                game,
                &GameEvent::CityCaptured {
                    actor,
                    city: host,
                    previous_owner,
                },
            );
        };
        capture(&mut game, RIVAL, OWNER);
        assert_eq!(charges(&game, rival), 1 + amount);
        production::select(
            &rules,
            &mut game,
            rival_home,
            Production::Unit(builder.into()),
        )
        .unwrap();
        production::add(&rules, &mut game, rival_home, rules.units[builder].cost).unwrap();
        assert!(engine::complete_city_production(
            &rules,
            &mut game,
            rival_home,
            &mut Vec::new(),
        ));
        let trained = game
            .units
            .iter()
            .find(|(id, unit)| *id != rival && unit.owner == RIVAL && unit.kind == builder)
            .unwrap()
            .0;
        assert_eq!(charges(&game, trained), 3 + amount);

        capture(&mut game, OWNER, RIVAL);
        assert_eq!(charges(&game, original), 1 + amount);
        assert_eq!(charges(&game, free), 3 + amount);
        capture(&mut game, RIVAL, OWNER);
        assert_eq!(charges(&game, rival), 1 + amount);
        assert_eq!(charges(&game, trained), 3 + amount);
        let ledger = &game.systems.ordinary_content.builder_charged_units[WONDER];
        assert_eq!(ledger.contains(&original), amount > 0);
        assert_eq!(ledger.contains(&rival), amount > 0);
        assert!(ledger.contains(&free));
        assert!(ledger.contains(&trained));
        assert!(!ledger.contains(&settler));
        if let Some(custom) = custom {
            assert_eq!(charges(&game, custom), 1);
            assert!(!ledger.contains(&custom));
        }
    }
}

#[test]
fn angkor_wat_grants_population_once_and_housing_to_the_current_owners_cities() {
    let (rules, mut game) = fixture();
    let key = "angkor_wat";
    let home = city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let rival = city(&mut game, RIVAL, 15, 4);
    for (owner, home) in [(OWNER, home), (RIVAL, rival)] {
        game.players.get_mut(owner).unwrap().capital_identity = Some(CapitalIdentity {
            first_founded_plot: game.cities.get(home).unwrap().plot,
            domination_city: home,
        });
    }
    let aqueduct = plot(&game, 10, 4);
    district(&mut game, host, aqueduct, DistrictKind::Aqueduct, &[]);
    let site = plot(&game, 11, 4);
    claim(&mut game, host, site);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .civics
        .insert("medieval_faires".into());

    let population = |game: &Game, id| game.cities.get(id).unwrap().population;
    let has_wonder_housing = |rules: &Ruleset, game: &Game, id| {
        breakdown(rules, game, id)
            .contributions
            .contains(&HousingContribution {
                source: HousingSource::Wonder(key),
                hundredths: 100,
            })
    };
    select_wonder(&rules, &mut game, host, key, site);
    for id in [home, host, rival] {
        assert!(!has_wonder_housing(&rules, &game, id));
        assert_eq!(population(&game, id), 1);
    }
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));
    let completion = game.flow.pending_events.pop_back().unwrap();
    ordinary_content::on_event(&rules, &mut game, &completion);
    ordinary_content::on_event(&rules, &mut game, &completion);
    for (id, expected) in [(home, 2), (host, 2), (rival, 1)] {
        assert_eq!(population(&game, id), expected);
        assert_eq!(has_wonder_housing(&rules, &game, id), id != rival);
        assert_eq!(game.cities.get(id).unwrap().housing_bonus, 0);
    }

    let city_site = plot(&game, 20, 4);
    let settler = game.units.insert(Unit {
        owner: OWNER,
        plot: city_site,
        kind: "settler".into(),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    game.players.get_mut(OWNER).unwrap().units.push(settler);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    configuration_fixture::repair(&mut sim, OWNER);
    sim.execute(
        OWNER,
        Command::FoundCity {
            settler,
            name: "New city".into(),
        },
    )
    .unwrap();
    let Simulator { rules, mut game } = sim;
    let founded = game.board.get(city_site).unwrap().city.unwrap();
    assert_eq!(population(&game, founded), 1);
    assert!(has_wonder_housing(&rules, &game, founded));
    assert_eq!(query::housing(&rules, &game, founded), 3);
    assert_eq!(
        city_economy::housing_hundredths(&rules, &game, founded),
        300
    );
    let growth = city_economy::growth_percent(&rules, &game, founded);

    engine::transfer_city(&rules, &mut game, host, RIVAL).unwrap();
    for (id, expected, has_housing) in [
        (home, 2, false),
        (host, 2, true),
        (rival, 1, true),
        (founded, 1, false),
    ] {
        assert_eq!(population(&game, id), expected);
        assert_eq!(has_wonder_housing(&rules, &game, id), has_housing);
    }
    assert_eq!(
        city_economy::housing_hundredths(&rules, &game, founded),
        200
    );
    assert!(city_economy::growth_percent(&rules, &game, founded) < growth);

    engine::transfer_city(&rules, &mut game, founded, RIVAL).unwrap();
    assert_eq!(population(&game, founded), 1);
    assert!(has_wonder_housing(&rules, &game, founded));
}

#[test]
fn local_wonder_housing_matches_serialized_legacy_fields() {
    let (rules, mut game) = fixture();
    let host = city(&mut game, OWNER, 4, 4);
    let friendly = city(&mut game, OWNER, 9, 4);
    let rival = city(&mut game, RIVAL, 15, 4);
    let mut legacy = rules.clone();
    let cases = [
        ("great_bath", 3),
        ("hanging_gardens", 2),
        ("temple_of_artemis", 3),
    ];
    for (key, amount) in cases {
        game.world.wonders.insert(key.into(), host);
        let definition = legacy.wonders.get_mut(key).unwrap();
        assert_eq!(definition.housing, 0);
        definition.housing = amount;
        definition.modifier_rules.retain_mut(|rule| {
            rule.operations
                .retain(|op| *op != Operation::Add(Value::Housing(amount)));
            !rule.operations.is_empty()
        });
    }
    let legacy: Ruleset = serde_json::from_slice(&serde_json::to_vec(&legacy).unwrap()).unwrap();
    for id in [host, friendly, rival] {
        assert_eq!(breakdown(&rules, &game, id), breakdown(&legacy, &game, id));
        let adjustments: Vec<_> = wonder_modifiers(&rules, &game, Recipient::City(id))
            .filter(|modifier| modifier.adjustments.add.housing != 0)
            .map(|modifier| {
                assert_eq!(modifier.city, host);
                assert!(modifier.rule_index.is_some());
                (modifier.wonder, modifier.adjustments.add.housing)
            })
            .collect();
        if id == host {
            assert_eq!(adjustments, cases);
        } else {
            assert!(adjustments.is_empty());
        }
    }
}

#[test]
fn legacy_wonder_housing_grants_still_apply_once_to_existing_cities() {
    let (mut rules, mut game) = fixture();
    let key = "angkor_wat";
    let definition = rules.wonders.get_mut(key).unwrap();
    let grant: WonderGrant = serde_json::from_str(r#"{"Housing":1}"#).unwrap();
    definition.grants.push(grant);
    definition.modifier_rules.clear();
    let host = city(&mut game, OWNER, 4, 4);
    let recipient = city(&mut game, OWNER, 9, 4);
    let aqueduct = plot(&game, 5, 4);
    district(&mut game, host, aqueduct, DistrictKind::Aqueduct, &[]);
    let site = plot(&game, 6, 4);
    claim(&mut game, host, site);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .civics
        .insert("medieval_faires".into());
    select_wonder(&rules, &mut game, host, key, site);
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));
    let completion = game.flow.pending_events.pop_back().unwrap();
    ordinary_content::on_event(&rules, &mut game, &completion);
    ordinary_content::on_event(&rules, &mut game, &completion);
    let later = city(&mut game, OWNER, 15, 4);
    engine::transfer_city(&rules, &mut game, recipient, RIVAL).unwrap();
    assert_eq!(game.cities.get(recipient).unwrap().housing_bonus, 1);
    assert_eq!(game.cities.get(later).unwrap().housing_bonus, 0);
}

#[test]
fn casa_de_contratacion_follows_the_current_owner_and_original_capital() {
    let (rules, mut game) = fixture();
    let key = "casa_de_contratacion";
    let home = city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let foreign = city(&mut game, OWNER, 15, 4);
    let rival_home = city(&mut game, RIVAL, 12, 1);
    let rival_foreign = city(&mut game, RIVAL, 16, 1);
    for (city, continent) in [
        (home, 0),
        (host, 0),
        (foreign, 1),
        (rival_home, 1),
        (rival_foreign, 0),
    ] {
        game.systems
            .geography
            .continents
            .insert(game.cities.get(city).unwrap().plot, ContinentId(continent));
    }
    let player = game.players.get_mut(OWNER).unwrap();
    player.capital = Some(foreign);
    player.capital_identity = Some(CapitalIdentity {
        first_founded_plot: game.cities.get(home).unwrap().plot,
        domination_city: home,
    });
    player.technologies.insert("cartography".into());
    for (owner, city, kind) in [
        (OWNER, home, diplomacy::GovernorKind::Victor),
        (OWNER, foreign, diplomacy::GovernorKind::Reyna),
        (RIVAL, rival_foreign, diplomacy::GovernorKind::Victor),
    ] {
        game.players.get_mut(owner).unwrap().governor_titles += 1;
        let command = diplomacy::Command::AppointGovernor { kind, city };
        diplomacy::validate(&rules, &game, owner, &command).unwrap();
        diplomacy::apply(&rules, &mut game, owner, command);
        assert!(diplomacy::established_governor(&game, city).is_none());
        game.cities.get_mut(city).unwrap().modifiers.push(Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::FlatYields(Yields {
                gold: 137,
                faith: 137,
                ..Yields::ZERO
            }),
        });
    }
    let bonus = Yields {
        gold: 15,
        production: 15,
        faith: 15,
        ..Yields::ZERO
    };
    let mut legacy = rules.clone();
    let definition = legacy.wonders.get_mut(key).unwrap();
    definition.modifier_rules.clear();
    definition
        .effects
        .push(WonderEffect::GovernorForeignContinentPercent(bonus));
    let check_yields = |game: &Game, expected| {
        for (city, percent) in [home, foreign, rival_foreign].into_iter().zip(expected) {
            assert_eq!(
                ordinary_content::city_yield_percent(&rules, game, city),
                percent
            );
            assert_eq!(
                query::city_yields(&rules, game, city),
                query::city_yields(&legacy, game, city)
            );
        }
    };

    let plaza = plot(&game, 10, 4);
    district(&mut game, host, plaza, DistrictKind::GovernmentPlaza, &[]);
    let site = plot(&game, 11, 4);
    claim(&mut game, host, site);
    select_wonder(&rules, &mut game, host, key, site);
    check_yields(&game, [Yields::ZERO; 3]);
    let title_totals =
        |game: &Game| [OWNER, RIVAL].map(|id| game.players.get(id).unwrap().governor_titles);
    let [owner_titles, rival_titles] = title_totals(&game);
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));
    let completion = game.flow.pending_events.pop_back().unwrap();
    ordinary_content::on_event(&rules, &mut game, &completion);
    ordinary_content::on_event(&rules, &mut game, &completion);
    assert_eq!(title_totals(&game), [owner_titles + 3, rival_titles]);
    assert!(diplomacy::established_governor(&game, foreign).is_none());
    check_yields(&game, [Yields::ZERO, bonus, Yields::ZERO]);
    let grant = wonder_modifiers(&rules, &game, Recipient::City(foreign))
        .next()
        .unwrap();
    assert_eq!(
        (grant.wonder, grant.city, grant.rule_index),
        (key, host, Some(0))
    );
    for _ in 0..diplomacy::GovernorKind::Reyna.establishment() {
        game.turn += 1;
        for owner in [OWNER, RIVAL] {
            c6_sim::systems::on_player_turn(&rules, &mut game, owner);
        }
    }
    assert!(diplomacy::established_governor(&game, foreign).is_some());
    check_yields(&game, [Yields::ZERO, bonus, Yields::ZERO]);

    engine::transfer_city(&rules, &mut game, host, RIVAL).unwrap();
    check_yields(&game, [Yields::ZERO, Yields::ZERO, bonus]);
    assert_eq!(
        ordinary_content::city_yield_percent(&rules, &game, host),
        Yields::ZERO
    );
    assert_eq!(title_totals(&game), [owner_titles + 3, rival_titles]);
}

#[test]
fn amundsen_scott_counts_snow_in_each_recipient_citys_nearby_territory() {
    let (rules, mut game) = fixture();
    let key = "amundsen_scott_research_station";
    let host = city(&mut game, OWNER, 5, 4);
    let target = city(&mut game, OWNER, 13, 4);
    let rival = city(&mut game, RIVAL, 17, 1);
    let lab = plot(&game, 6, 4);
    district(
        &mut game,
        host,
        lab,
        DistrictKind::Campus,
        &["research_lab"],
    );
    let site = plot(&game, 7, 4);
    claim(&mut game, host, site).terrain = Terrain::Snow;
    game.players
        .get_mut(OWNER)
        .unwrap()
        .civics
        .insert("rapid_deployment".into());
    select_wonder(&rules, &mut game, host, key, site);
    assert_eq!(
        ordinary_content::city_yield_percent(&rules, &game, target),
        Yields::ZERO
    );
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));

    for (q, r) in [(12, 4), (13, 3), (13, 5), (16, 4), (17, 4)] {
        let tile = plot(&game, q, r);
        claim(&mut game, target, tile).terrain = Terrain::Snow;
    }
    let unassigned = plot(&game, 14, 4);
    game.board.get_mut(unassigned).unwrap().terrain = Terrain::Snow;
    let base = Yields {
        science: 20,
        production: 10,
        ..Yields::ZERO
    };
    let mut legacy = rules.clone();
    let definition = legacy.wonders.get_mut(key).unwrap();
    definition.modifier_rules.clear();
    definition.effects.push(WonderEffect::SnowScienceProduction);
    let check_yields = |game: &Game, target_percent| {
        for (city, percent) in [
            (host, base),
            (target, target_percent),
            (rival, Yields::ZERO),
        ] {
            assert_eq!(
                ordinary_content::city_yield_percent(&rules, game, city),
                percent
            );
            assert_eq!(
                query::city_yields(&rules, game, city),
                query::city_yields(&legacy, game, city)
            );
        }
    };

    check_yields(&game, base);
    claim(&mut game, target, unassigned);
    check_yields(&game, base + base);
    let grants: Vec<_> = wonder_modifiers(&rules, &game, Recipient::City(target)).collect();
    assert_eq!(grants.len(), 2);
    for (index, grant) in grants.iter().enumerate() {
        assert_eq!(
            (grant.wonder, grant.city, grant.rule_index),
            (key, host, Some(index))
        );
        assert_eq!(grant.adjustments.percent.yields, base);
    }
    game.board.get_mut(unassigned).unwrap().terrain = Terrain::Tundra;
    check_yields(&game, base);
}

#[test]
fn territory_terrain_conditions_require_a_city_and_positive_minimum() {
    let (mut rules, game) = fixture();
    for (recipient, minimum) in [(RecipientKind::Plot, 5), (RecipientKind::City, 0)] {
        let definition = rules
            .wonders
            .get_mut("amundsen_scott_research_station")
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
        .insert("civil_engineering".into());
    select_wonder(rules, game, host, "statue_of_liberty", site);
    site
}

#[test]
fn statue_of_liberty_locks_current_owners_cities_from_the_completed_plot() {
    let (rules, mut game) = fixture();
    for (owner, rival) in [(OWNER, RIVAL), (RIVAL, OWNER)] {
        game.players.get_mut(owner).unwrap().met.insert(rival);
    }
    let seven = city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let six = city(&mut game, OWNER, 17, 4);
    let rival = city(&mut game, RIVAL, 14, 2);
    let acquired = city(&mut game, RIVAL, 16, 2);
    game.cities.get_mut(rival).unwrap().population = 40;
    for id in [host, six, seven, acquired, rival] {
        game.cities.get_mut(id).unwrap().loyalty = 31;
    }
    // Include a separate, negative civilization Loyalty contribution in upkeep.
    game.players.get_mut(OWNER).unwrap().leader = "abraham_lincoln".into();
    let plantation = plot(&game, 18, 4);
    claim(&mut game, six, plantation).improvement = Some(Improvement {
        kind: "plantation".into(),
        pillaged: false,
    });
    assert_eq!(
        c6_sim::civilization::traits::city_loyalty(&rules, &game, six),
        -2
    );
    assert!(diplomacy::loyalty_change(&rules, &game, six) < 0);

    // A recipient can already own the city while its Loyalty disposition is pending.
    game.cities.get_mut(six).unwrap().loyalty = 0;
    game.systems.diplomacy.defections.insert(
        six,
        diplomacy::DefectionIntent {
            recipient: OWNER,
            previous_owner: RIVAL,
            kind: diplomacy::DefectionKind::CourtOfLove,
        },
    );
    select_statue_of_liberty(&rules, &mut game, host);
    assert!(!ordinary_content::loyalty_immune(&rules, &game, six));
    assert_eq!(game.cities.get(six).unwrap().loyalty, 0);
    assert!(game.systems.diplomacy.defections.contains_key(&six));
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));
    assert!(game.systems.diplomacy.defections.contains_key(&six));
    diplomacy::apply_checked(
        &rules,
        &mut game,
        OWNER,
        diplomacy::Command::RespondDefection {
            city: six,
            accept: true,
        },
    )
    .unwrap();
    assert!(!game.systems.diplomacy.defections.contains_key(&six));
    let completion = game.flow.pending_events.pop_back().unwrap();
    for _ in 0..2 {
        ordinary_content::on_event(&rules, &mut game, &completion);
    }
    assert_eq!(
        game.players.get(OWNER).unwrap().diplomatic_victory_points,
        4
    );
    for id in [host, six] {
        assert_eq!(game.cities.get(id).unwrap().loyalty, 100);
        assert_eq!(diplomacy::loyalty_change(&rules, &game, id), 0);
    }
    for id in [seven, acquired, rival] {
        assert_eq!(game.cities.get(id).unwrap().loyalty, 31);
        assert!(!ordinary_content::loyalty_immune(&rules, &game, id));
    }
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.game.active_player = OWNER;
    let forecast = sim.player_view().unwrap().city_loyalty(six).unwrap();
    assert!(forecast.always_full);
    assert_eq!(forecast.total(), 0);
    sim.game.active_player = RIVAL;
    assert_eq!(sim.player_view().unwrap().city_loyalty(six), None);
    sim.game.active_player = OWNER;
    let Simulator { rules, mut game } = sim;

    diplomacy::settle_city_loyalty(&rules, &mut game, six);
    assert_eq!(game.cities.get(six).unwrap().loyalty, 100);
    game.cities.get_mut(acquired).unwrap().loyalty = 31;
    engine::transfer_city(&rules, &mut game, acquired, OWNER).unwrap();
    assert_eq!(game.cities.get(acquired).unwrap().loyalty, 100);

    game.cities.get_mut(rival).unwrap().loyalty = 31;
    engine::transfer_city(&rules, &mut game, host, RIVAL).unwrap();
    assert_eq!(game.cities.get(rival).unwrap().loyalty, 100);
    assert!(ordinary_content::loyalty_immune(&rules, &game, rival));
    assert!(!ordinary_content::loyalty_immune(&rules, &game, six));
    assert_eq!(game.cities.get(six).unwrap().loyalty, 100);
    assert_eq!(
        game.players.get(RIVAL).unwrap().diplomatic_victory_points,
        0
    );
    diplomacy::settle_city_loyalty(&rules, &mut game, six);
    diplomacy::settle_city_loyalty(&rules, &mut game, rival);
    assert!(game.cities.get(six).unwrap().loyalty < 100);
    assert_eq!(game.cities.get(rival).unwrap().loyalty, 100);

    game.cities.get_mut(host).unwrap().owner_before_occupation = Some(OWNER);
    game.systems.pending_captures.insert(
        host,
        PendingCapture {
            captor: RIVAL,
            previous_owner: OWNER,
        },
    );
    let raze = SystemCommand::ResolveCapturedCity {
        city: host,
        disposition: CaptureDisposition::Raze,
    };
    systems::validate(&rules, &game, RIVAL, &raze).unwrap();
    systems::apply(&rules, &mut game, RIVAL, raze);
    assert!(!ordinary_content::loyalty_immune(&rules, &game, rival));
    assert_eq!(game.cities.get(rival).unwrap().loyalty, 100);
    assert!(!game.world.wonders.contains_key("statue_of_liberty"));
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
        &["amphitheater"],
    );
    protected.players.get_mut(RIVAL).unwrap().met.insert(OWNER);
    let spy = protected.units.insert(Unit {
        owner: RIVAL,
        kind: "spy".into(),
        plot: protected.cities.get(target).unwrap().plot,
        hp: 100,
        ..Default::default()
    });
    let band = protected.units.insert(Unit {
        owner: RIVAL,
        kind: "rock_band".into(),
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
        .insert("shipbuilding".into());

    select_wonder(&rules, &mut game, host, "colossus", site);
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
        matches!(&completion, GameEvent::ProductionCompleted { item: Production::Wonder { kind, .. }, .. } if kind == "colossus")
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

fn colosseum_outputs(rules: &Ruleset, game: &Game, city: CityId) -> (i32, i32, i32) {
    (
        query::city_yields(rules, game, city).culture,
        query::amenities(rules, game, city),
        diplomacy::loyalty_change(rules, game, city),
    )
}

#[test]
fn colosseum_uses_the_completed_plot_and_its_current_owner() {
    let (rules, mut game) = fixture();
    let seven = city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let six = city(&mut game, OWNER, 17, 4);
    let rival = city(&mut game, RIVAL, 11, 0);
    let arena = plot(&game, 10, 4);
    district(
        &mut game,
        host,
        arena,
        DistrictKind::EntertainmentComplex,
        &["arena"],
    );
    let site = plot(&game, 11, 4);
    claim(&mut game, host, site);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .civics
        .insert("games_and_recreation".into());
    for id in [host, six, rival] {
        let existing = query::amenities(&rules, &game, id);
        game.cities.get_mut(id).unwrap().amenities_bonus -= existing;
    }

    // Relative to the host center, the six-hex recipient is eight away and
    // the seven-hex city is five away. Only the built wonder plot is in range.
    let cities = [host, six, seven, rival];
    let before = cities.map(|id| colosseum_outputs(&rules, &game, id));
    select_wonder(&rules, &mut game, host, "colosseum", site);
    assert_eq!(
        cities.map(|id| colosseum_outputs(&rules, &game, id)),
        before
    );
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));
    let unchanged = serde_json::to_vec(&game).unwrap();
    let [host_y, six_y, seven_y, rival_y] = cities.map(|id| colosseum_outputs(&rules, &game, id));
    assert_eq!(serde_json::to_vec(&game).unwrap(), unchanged);
    assert_eq!(
        host_y,
        (before[0].0 + 200, before[0].1 + 2, before[0].2 + 2)
    );
    assert_eq!(six_y, (before[1].0 + 200, before[1].1 + 2, before[1].2 + 2));
    assert_eq!(seven_y, before[2]);
    assert_eq!(rival_y, before[3]);

    let mut round = game.clone();
    let recipient = round.cities.get_mut(six).unwrap();
    recipient.loyalty = 50;
    recipient.amenities_bonus += 2;
    let culture_bonus = 5;
    recipient.modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::FlatYields(Yields {
            culture: culture_bonus,
            ..Yields::ZERO
        }),
    });
    // Stock Culture combines +10% from Happiness and -50% from Loyalty at
    // native precision. Its base includes the wonder, the modifier, and one citizen.
    let culture_q8 = (200 + culture_bonus) * 256 / 100 + 30 * 256 / 100;
    let reduced_q8 = culture_q8 + culture_q8 * (10 - 50) / 100;
    assert_eq!(
        query::city_yields(&rules, &round, six).culture,
        reduced_q8 * 100 / 256
    );
    let delta = diplomacy::loyalty_breakdown(&rules, &round, six).total();
    diplomacy::settle_city_loyalty(&rules, &mut round, six);
    assert_eq!(round.cities.get(six).unwrap().loyalty, 50 + delta);

    engine::transfer_city(&rules, &mut game, host, RIVAL).unwrap();
    let former_recipient = colosseum_outputs(&rules, &game, six);
    assert_eq!(
        (former_recipient.0, former_recipient.1),
        (before[1].0, before[1].1)
    );
    let new_recipient = colosseum_outputs(&rules, &game, rival);
    assert_eq!(
        (new_recipient.0, new_recipient.1),
        (rival_y.0 + 200, rival_y.1 + 2)
    );

    game.systems
        .environment
        .hazards
        .entry(site)
        .or_default()
        .lowland = Some(0);
    game.world.co2 = i32::MAX;
    environment::on_round(&rules, &mut game);
    assert!(game.systems.environment.hazards[&site].submerged);
    assert_eq!(
        colosseum_outputs(&rules, &game, rival),
        (
            new_recipient.0 - 200,
            new_recipient.1 - 2,
            new_recipient.2 - 2
        )
    );
}

#[test]
fn jebel_barkal_grants_regional_faith_and_recurring_iron_to_its_current_owner() {
    let (rules, mut game) = fixture();
    let out_of_range = city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let in_range = city(&mut game, OWNER, 17, 4);
    let rival = city(&mut game, RIVAL, 11, 0);
    let site = plot(&game, 11, 4);
    let wonder_plot = claim(&mut game, host, site);
    wonder_plot.terrain = Terrain::Desert;
    wonder_plot.hills = true;
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert("iron_working".into());
    // The owner's other cities are six and seven hexes from the wonder plot.
    let cities = [host, in_range, out_of_range, rival];
    for city in cities {
        let amenities = query::amenities(&rules, &game, city);
        game.cities.get_mut(city).unwrap().amenities_bonus -= amenities;
    }
    let faith = |game: &Game| cities.map(|city| query::city_yields(&rules, game, city).faith);
    let iron_stockpiles = |game: &Game| {
        [OWNER, RIVAL].map(|owner| {
            game.players
                .get(owner)
                .unwrap()
                .resources
                .get("iron")
                .copied()
                .unwrap_or_default()
        })
    };
    let before = faith(&game);
    select_wonder(&rules, &mut game, host, "jebel_barkal", site);
    assert_eq!(faith(&game), before);
    unit_economy::settle_resources(&rules, &mut game, OWNER);
    assert_eq!(iron_stockpiles(&game), [0, 0]);
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));

    assert_eq!(
        faith(&game),
        [before[0] + 400, before[1] + 400, before[2], before[3]]
    );
    assert_eq!(iron_stockpiles(&game), [0, 0]);
    unit_economy::settle_resources(&rules, &mut game, OWNER);
    unit_economy::settle_resources(&rules, &mut game, RIVAL);
    assert_eq!(iron_stockpiles(&game), [6, 0]);
    let contributions: Vec<_> = wonder_modifiers(&rules, &game, Recipient::City(host))
        .map(|source| {
            (
                source.wonder,
                source.city,
                source.rule_index,
                source.adjustments.add.yields.faith,
            )
        })
        .collect();
    assert_eq!(contributions, [("jebel_barkal", host, Some(0), 400)]);

    engine::transfer_city(&rules, &mut game, host, RIVAL).unwrap();
    assert_eq!(
        faith(&game),
        [before[0] + 400, before[1], before[2], before[3] + 400]
    );
    unit_economy::settle_resources(&rules, &mut game, OWNER);
    unit_economy::settle_resources(&rules, &mut game, RIVAL);
    assert_eq!(iron_stockpiles(&game), [6, 6]);

    let mut legacy = rules.clone();
    let definition = legacy.wonders.get_mut("jebel_barkal").unwrap();
    definition.modifier_rules.clear();
    definition.effects.push(WonderEffect::RegionalFaith {
        radius: 6,
        faith: 400,
    });
    for recipient in [host, rival] {
        let state = game.cities.get_mut(recipient).unwrap();
        state.amenities_bonus = 5;
        state.loyalty = 57;
        assert_eq!(
            query::city_yields(&rules, &game, recipient),
            query::city_yields(&legacy, &game, recipient)
        );
    }
}

#[test]
fn estadio_amenities_follow_current_owner_and_stack_per_source() {
    let (mut rules, mut game) = fixture();
    let distant = city(&mut game, OWNER, 18, 8);
    let host = city(&mut game, OWNER, 9, 4);
    let rival = city(&mut game, RIVAL, 1, 0);
    let stadium = plot(&game, 10, 4);
    district(
        &mut game,
        host,
        stadium,
        DistrictKind::EntertainmentComplex,
        &["stadium"],
    );
    let site = plot(&game, 11, 4);
    claim(&mut game, host, site);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .civics
        .insert("professional_sports".into());
    let cities = [host, distant, rival];
    let before = cities.map(|city| query::amenities(&rules, &game, city));
    select_wonder(&rules, &mut game, host, "estadio_do_maracana", site);
    assert_eq!(
        cities.map(|city| query::amenities(&rules, &game, city)),
        before
    );
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));
    assert_eq!(
        cities.map(|city| query::amenities(&rules, &game, city)),
        [before[0] + 2, before[1] + 2, before[2]]
    );

    let mut second = rules.wonders["estadio_do_maracana"].clone();
    second.effects.push(WonderEffect::EmpireAmenities(3));
    rules.wonders.insert("second_stadium".into(), second);
    let second_site = plot(&game, 17, 8);
    claim(&mut game, distant, second_site).wonder = Some("second_stadium".into());
    game.world.wonders.insert("second_stadium".into(), distant);
    assert_eq!(query::amenities(&rules, &game, distant), before[1] + 7);
    let sources: Vec<_> = wonder_modifiers(&rules, &game, Recipient::City(distant))
        .filter(|source| source.adjustments.add.amenities != 0)
        .map(|source| (source.wonder, source.city, source.adjustments.add.amenities))
        .collect();
    assert_eq!(
        sources,
        [
            ("estadio_do_maracana", host, 2),
            ("second_stadium", distant, 2)
        ]
    );

    engine::transfer_city(&rules, &mut game, host, RIVAL).unwrap();
    assert_eq!(query::amenities(&rules, &game, distant), before[1] + 5);
    assert_eq!(query::amenities(&rules, &game, rival), before[2] + 2);
}

#[test]
fn temple_of_artemis_amenities_follow_owned_improvements_and_tile_swaps() {
    let (mut rules, mut game) = fixture();
    game.systems.luxury_amenities = None;
    let key = "temple_of_artemis";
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
        (host, camp, "camp"),
        (host, pasture, "pasture"),
        (friendly, plantation, "plantation"),
        (friendly, far, "camp"),
        (friendly, mine, "mine"),
        (rival, rival_camp, "camp"),
    ] {
        claim(&mut game, city, plot).improvement = Some(Improvement {
            kind: kind.into(),
            pillaged: false,
        });
    }
    assert_eq!(game.board.distance(site, plantation), Some(4));
    assert_eq!(game.board.distance(plot(&game, 13, 4), plantation), Some(4));
    assert_eq!(game.board.distance(site, far), Some(5));
    rules.resources.insert(
        "ceramics".into(),
        ResourceDef {
            class: ResourceClass::Luxury,
            acquisition: ResourceAcquisition::Granted,
            amenity_cities: 1,
            ..Default::default()
        },
    );
    let owner = game.players.get_mut(OWNER).unwrap();
    owner.technologies.insert("archery".into());
    owner.resources.insert("ceramics".into(), 1);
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
fn wonder_appeal_follows_tile_assignment_and_the_captured_city() {
    let (rules, mut game) = fixture();
    let host = city(&mut game, OWNER, 4, 4);
    let friendly = city(&mut game, OWNER, 6, 4);
    city(&mut game, RIVAL, 16, 4);
    let shared = plot(&game, 6, 3);
    let local = plot(&game, 4, 5);
    let friendly_tile = plot(&game, 6, 5);
    let owner_unassigned = plot(&game, 8, 2);
    let rival_unassigned = plot(&game, 16, 2);
    let unowned = plot(&game, 12, 2);
    claim(&mut game, host, shared);
    claim(&mut game, host, local).appeal = -3;
    claim(&mut game, friendly, friendly_tile);
    game.board.get_mut(owner_unassigned).unwrap().owner = Some(OWNER);
    game.board.get_mut(rival_unassigned).unwrap().owner = Some(RIVAL);

    let recipients = [
        shared,
        local,
        friendly_tile,
        owner_unassigned,
        rival_unassigned,
        unowned,
    ];
    let check = |game: &Game, baseline: [i16; 6], expected: [i16; 6]| {
        assert_eq!(
            recipients.map(|tile| ordinary_content::appeal_bonus(&rules, game, tile)),
            expected
        );
        assert_eq!(
            recipients.map(|tile| c6_sim::geography::appeal_value(game, tile)),
            std::array::from_fn(|i| baseline[i] + expected[i])
        );
    };
    for (key, q, r) in [("eiffel_tower", 3, 4), ("golden_gate_bridge", 4, 3)] {
        let site = plot(&game, q, r);
        claim(&mut game, host, site).wonder = Some(key.into());
    }
    let baseline = recipients.map(|tile| c6_sim::geography::appeal_value(&game, tile));
    check(&game, baseline, [0; 6]);

    game.world.wonders.insert("eiffel_tower".into(), host);
    check(&game, baseline, [2, 2, 2, 2, 0, 0]);
    game.world.wonders.insert("golden_gate_bridge".into(), host);
    check(&game, baseline, [6, 6, 2, 2, 0, 0]);

    let swap = city_economy::Command::SwapTile {
        from_city: host,
        city: friendly,
        plot: shared,
    };
    city_economy::validate(&rules, &game, OWNER, &swap).unwrap();
    city_economy::apply(&rules, &mut game, OWNER, swap);
    check(&game, baseline, [2, 6, 2, 2, 0, 0]);

    engine::transfer_city(&rules, &mut game, host, RIVAL).unwrap();
    check(&game, baseline, [0, 6, 0, 0, 2, 0]);
}

#[test]
fn wonder_appeal_uses_declared_plot_facts_and_keeps_serialized_flat_effects() {
    let (mut rules, mut game) = fixture();
    let host = city(&mut game, OWNER, 4, 4);
    let site = plot(&game, 4, 5);
    let local = plot(&game, 5, 4);
    let unassigned = plot(&game, 5, 5);
    let distant = plot(&game, 8, 4);
    claim(&mut game, host, site).wonder = Some("eiffel_tower".into());
    claim(&mut game, host, local).feature = Some(Feature::Marsh);
    for tile in [unassigned, distant] {
        let plot = game.board.get_mut(tile).unwrap();
        plot.owner = Some(OWNER);
        plot.feature = Some(Feature::Marsh);
    }
    game.world.wonders.insert("eiffel_tower".into(), host);

    let wonder = rules.wonders.get_mut("eiffel_tower").unwrap();
    wonder.effects = vec![
        serde_json::from_str(r#"{"Appeal":2}"#).unwrap(),
        serde_json::from_str(r#"{"CityAppeal":4}"#).unwrap(),
    ];
    wonder.modifier_rules[0].conditions.extend([
        RecipientCondition::WithinRadius(1),
        RecipientCondition::HasFeature(Feature::Marsh),
        RecipientCondition::NoImprovement,
        RecipientCondition::Fact(Condition::HasTechnology("writing".into())),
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
        .insert("writing".into());
    check(&game, [13, 9, 2]);
    game.board.get_mut(unassigned).unwrap().feature = None;
    check(&game, [13, 2, 2]);
}

#[test]
fn wonder_appeal_rule_validation_requires_owned_plot_scope_and_flat_values() {
    let mut rules = Ruleset::stock();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let key = "eiffel_tower";
    let valid = rules.wonders[key].modifier_rules[0].clone();
    rules.wonders.get_mut(key).unwrap().modifier_rules[0]
        .conditions
        .extend([
            RecipientCondition::WithinRadius(2),
            RecipientCondition::NoImprovement,
            RecipientCondition::Fact(Condition::HasTechnology("writing".into())),
        ]);
    validate_game(&rules, &game).unwrap();
    let mut invalid = vec![
        Rule {
            recipient: RecipientKind::City,
            ..valid.clone()
        },
        Rule {
            recipient: RecipientKind::PlotInCityContext,
            ..valid.clone()
        },
        Rule {
            operations: vec![Operation::AddPercent(Value::Appeal(1))],
            ..valid.clone()
        },
        Rule {
            operations: vec![Operation::Add(Value::Science(100))],
            ..valid.clone()
        },
        Rule {
            conditions: vec![],
            ..valid.clone()
        },
    ];
    for condition in [
        RecipientCondition::SameCity,
        RecipientCondition::LoyaltyAtLeast(50),
        RecipientCondition::Fact(Condition::PopulationAtLeast(3)),
    ] {
        invalid.push(Rule {
            conditions: vec![RecipientCondition::SameOwner, condition],
            ..valid.clone()
        });
    }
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
fn wonder_plot_amenity_rules_require_owned_plot_scope_and_flat_values() {
    let mut rules = Ruleset::stock();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let key = "temple_of_artemis";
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
    unknown.conditions[1] = RecipientCondition::OperatingImprovement("unknown".into());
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
    let key = "temple_of_artemis";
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
    game.world.wonders.insert(key.into(), host);
    assert_eq!(ordinary_content::amenities(&rules, &game, recipient), 2);
    assert_eq!(
        ordinary_content::plot_yields(&rules, &game, recipient, marsh).food,
        100
    );

    game.board.get_mut(marsh).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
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
    let key = "huey_teocalli";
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
fn authored_huey_placement_uses_charted_water_without_disclosing_hidden_connections() {
    use c6_sim::action_space::Availability;

    let (mut rules, mut game) = fixture();
    rules.id = "authored_lake_placement".into();
    game.ruleset_id.clone_from(&rules.id);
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
    player.technologies.insert("military_tactics".into());
    player.visible = [site, center].into_iter().collect();
    player.discovered = charted.keys().copied().collect();
    player.known_plots = charted.into();

    let mut sim = Simulator {
        rules: std::sync::Arc::new(rules),
        game,
    };
    let kind = "huey_teocalli";
    let command = Command::SetProduction {
        city: host,
        production: Production::Wonder {
            kind: kind.into(),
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

    let conditional = offer(&sim);
    assert!(matches!(
        conditional,
        Some(Availability::Conditional { .. })
    ));
    assert!(truth(&sim).is_ok());

    sim.validate(OWNER, &command).unwrap();

    for terrain in [Terrain::Coast, Terrain::Ocean] {
        sim.game.board.get_mut(hidden).unwrap().terrain = terrain;
        assert_eq!(offer(&sim), conditional);
        assert!(truth(&sim).unwrap_err().contains("requirement Lake unmet"));
        assert!(sim.validate(OWNER, &command).is_err());
    }

    remember_hidden(&mut sim);
    assert_eq!(offer(&sim), None);

    sim.game.board.get_mut(hidden).unwrap().terrain = Terrain::Grassland;
    remember_hidden(&mut sim);
    assert_eq!(offer(&sim), Some(Availability::Known));
    assert!(truth(&sim).is_ok());

    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .visible
        .remove(&site);
    assert!(matches!(
        offer(&sim),
        Some(Availability::Unconfirmed { .. })
    ));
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
        .insert("military_tactics".into());
    rules
        .wonders
        .get_mut("huey_teocalli")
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
    select_wonder(&rules, &mut game, host, "huey_teocalli", site);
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
    let definition = legacy.wonders.get_mut("huey_teocalli").unwrap();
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
        ("huey_teocalli", host, None)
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
    claim(&mut game, host, site).wonder = Some("ruhr_valley".into());
    game.world.wonders.insert("ruhr_valley".into(), host);
    let tile = plot(&game, 8, 4);
    claim(&mut game, host, tile);

    let mut legacy = rules.clone();
    let definition = legacy.wonders.get_mut("ruhr_valley").unwrap();
    definition.modifier_rules.truncate(1);
    definition
        .effects
        .push(WonderEffect::MineQuarryProduction(100));
    for (kind, pillaged, amount) in [
        ("mine", false, 100),
        ("mine", true, 0),
        ("quarry", false, 100),
        ("quarry", true, 0),
        ("farm", false, 0),
    ] {
        game.board.get_mut(tile).unwrap().improvement = Some(Improvement {
            kind: kind.into(),
            pillaged,
        });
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
        .kind = "mine".into();
    legacy
        .wonders
        .get_mut("ruhr_valley")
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
        .insert("mathematics".into());

    select_wonder(&rules, &mut game, host, "petra", site);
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
fn legacy_wonder_plot_yields_keep_serialized_conditions_and_pipeline_order() {
    let (mut rules, mut game) = fixture();
    let host = city(&mut game, OWNER, 9, 4);
    let friendly = city(&mut game, OWNER, 4, 4);
    let rival = city(&mut game, RIVAL, 17, 4);
    let tile = plot(&game, 8, 4);
    let improvement = "custom_mine";
    rules
        .improvements
        .insert(improvement.into(), rules.improvements["mine"].clone());
    let p = claim(&mut game, host, tile);
    p.terrain = Terrain::Tundra;
    p.feature = Some(Feature::Woods);
    p.hills = true;
    p.improvement = Some(Improvement {
        kind: improvement.into(),
        pillaged: false,
    });
    let eligible_plot = p.clone();
    let campus = plot(&game, 9, 3);
    district(&mut game, host, campus, DistrictKind::Campus, &["library"]);

    let plot_rule = |operations| Rule {
        recipient: RecipientKind::PlotInCityContext,
        conditions: vec![RecipientCondition::SameCity],
        operations,
    };
    rules
        .buildings
        .get_mut("library")
        .unwrap()
        .modifier_rules
        .push(plot_rule(vec![Operation::Add(Value::Science(200))]));
    rules.policies.get_mut("urban_planning").unwrap().effects =
        vec![PolicyEffect::ImprovementYields(
            improvement.into(),
            Yields {
                gold: i32::MAX - 100,
                ..Yields::ZERO
            },
        )];
    let owner = game.players.get_mut(OWNER).unwrap();
    owner.civics.insert("code_of_laws".into());
    owner.policies.insert("urban_planning".into());

    let structured = Yields {
        food: 50,
        gold: 200,
        science: i32::MAX,
        ..Yields::ZERO
    };
    let petra = rules.wonders.get_mut("petra").unwrap();
    petra.effects = serde_json::from_value(serde_json::json!([{ "PlotYields": {
        "empire": false, "terrain": "Tundra", "feature": "Woods", "improvement": improvement,
        "hills": true, "exclude_floodplains": true, "yields": structured
    }}]))
    .unwrap();
    petra.modifier_rules = vec![plot_rule(vec![
        Operation::Add(Value::Science(-100)),
        Operation::Add(Value::Food(25)),
        Operation::AddPercent(Value::Food(-20)),
    ])];
    let basil = rules.wonders.get_mut("st_basils_cathedral").unwrap();
    basil.modifier_rules.clear();
    basil.effects.push(WonderEffect::TundraYields(Yields {
        gold: -100,
        ..Yields::ZERO
    }));
    for key in ["st_basils_cathedral", "petra"] {
        game.world.wonders.insert(key.into(), host);
    }
    let grants: Vec<_> = wonder_modifiers(
        &rules,
        &game,
        Recipient::Plot {
            city: host,
            plot: tile,
        },
    )
    .collect();
    assert_eq!(
        grants
            .iter()
            .map(|grant| (grant.wonder, grant.city, grant.rule_index))
            .collect::<Vec<_>>(),
        [
            ("petra", host, None),
            ("petra", host, Some(0)),
            ("st_basils_cathedral", host, None)
        ]
    );
    assert_eq!(grants[0].adjustments.add.yields, structured);
    // The first legacy Gold grant saturates against the active policy.
    // Library Science is added before the declared wonder adjustment.
    let expected = Yields {
        food: 60,
        gold: i32::MAX - 100,
        science: i32::MAX - 100,
        ..Yields::ZERO
    };
    assert_eq!(
        ordinary_content::plot_yields(&rules, &game, host, tile),
        expected
    );
    let base = query::tile_yields(&rules, &game, tile);
    assert_eq!(
        query::worked_plot_yields(&rules, &game, host, tile).food,
        (base.food + 75) * 4 / 5
    );

    let has_structured_grant = |game: &Game, city| {
        wonder_modifiers(&rules, game, Recipient::Plot { city, plot: tile })
            .any(|grant| grant.wonder == "petra" && grant.rule_index.is_none())
    };
    game.board.get_mut(tile).unwrap().owner = Some(RIVAL);
    assert!(has_structured_grant(&game, host));
    assert!(!has_structured_grant(&game, friendly));
    assert!(!has_structured_grant(&game, rival));
    assert_eq!(
        query::worked_plot_yields(&rules, &game, host, tile),
        Yields::ZERO
    );

    type PlotChange = fn(&mut Plot);
    let changes: [(&str, PlotChange); 5] = [
        ("terrain", |p| p.terrain = Terrain::Plains),
        ("feature", |p| p.feature = Some(Feature::Marsh)),
        ("hills", |p| p.hills = false),
        ("improvement key", |p| {
            p.improvement.as_mut().unwrap().kind = "mine".into()
        }),
        ("pillaged", |p| {
            p.improvement.as_mut().unwrap().pillaged = true
        }),
    ];
    for (field, change) in changes {
        let p = game.board.get_mut(tile).unwrap();
        *p = eligible_plot.clone();
        change(p);
        assert!(!has_structured_grant(&game, host), "{field}");
    }
}

#[test]
fn stock_wonder_points_use_flat_rules_for_the_host_city() {
    use Class::*;

    let rules = Ruleset::stock();
    let expected: &[(&str, &[(Class, i32)])] = &[
        ("alhambra", &[(General, 200)]),
        ("amundsen_scott_research_station", &[(Scientist, 500)]),
        ("big_ben", &[(Merchant, 300)]),
        ("bolshoi_theatre", &[(Writer, 200), (Musician, 200)]),
        ("broadway", &[(Writer, 300), (Musician, 300)]),
        ("casa_de_contratacion", &[(Merchant, 300)]),
        ("colossus", &[(Admiral, 100)]),
        ("great_library", &[(Scientist, 100), (Writer, 100)]),
        ("great_lighthouse", &[(Admiral, 100)]),
        ("great_zimbabwe", &[(Merchant, 200)]),
        ("hermitage", &[(Artist, 300)]),
        ("oxford_university", &[(Scientist, 300)]),
        ("sydney_opera_house", &[(Musician, 500)]),
        ("terracotta_army", &[(General, 100)]),
        ("torre_de_belem", &[(Admiral, 100)]),
        ("university_of_sankore", &[(Scientist, 200)]),
        ("venetian_arsenal", &[(Engineer, 200)]),
    ];
    for (key, definition) in &rules.wonders {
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
        &["amphitheater"],
    );
    let site = plot(&game, 8, 5);
    claim(&mut game, host, site);
    let owner = game.players.get_mut(OWNER).unwrap();
    owner
        .civics
        .extend(["mass_media".into(), "political_philosophy".into()]);
    owner.government = "classical_republic".into();
    owner.governors.push(Governor {
        kind: "pingala".into(),
        city: Some(host),
        promotions: ["grants".into()].into(),
        established_turn: 0,
        ..Governor::default()
    });
    let legacy: WonderEffect =
        serde_json::from_str(r#"{"GreatPeople":{"class":"Writer","points":137}}"#).unwrap();
    rules
        .wonders
        .get_mut("broadway")
        .unwrap()
        .effects
        .push(legacy);

    let city_points = |game: &Game, city| culture::city_great_people_points(&rules, game, city);
    let player_points =
        |game: &Game, player| culture::great_people_points_per_turn(&rules, game, player);
    select_wonder(&rules, &mut game, host, "broadway", site);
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

    game.world.wonders.insert("oracle".into(), host);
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
            rules.wonders.get_mut("broadway").unwrap().modifier_rules = vec![Rule {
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

#[test]
fn stock_local_percent_rules_keep_scope_and_source_attribution() {
    let (rules, mut game) = fixture();
    let host = city(&mut game, OWNER, 9, 4);
    let friendly = city(&mut game, OWNER, 4, 4);
    let rival = city(&mut game, RIVAL, 11, 0);
    let cases = [
        ("broadway", Value::Culture(20)),
        ("kotoku_in", Value::Faith(20)),
        ("oxford_university", Value::Science(20)),
        ("ruhr_valley", Value::Production(20)),
    ];
    for (key, value) in cases {
        let definition = &rules.wonders[key];
        assert!(
            !definition
                .effects
                .iter()
                .any(|effect| matches!(effect, WonderEffect::CityYieldPercent(..)))
        );
        let mut city_rules = definition.modifier_rules.iter().filter(|rule| {
            rule.recipient == RecipientKind::City
                && rule
                    .operations
                    .iter()
                    .any(|op| matches!(op, Operation::AddPercent(_)))
        });
        let rule = city_rules.next().unwrap();
        assert!(city_rules.next().is_none());
        assert_eq!(rule.conditions, [RecipientCondition::SameCity]);
        assert_eq!(rule.operations, [Operation::AddPercent(value)]);
    }
    assert_eq!(
        wonder_modifiers(&rules, &game, Recipient::City(host)).count(),
        0
    );
    // The registry represents completed wonders; a selected order is not a source.
    let site = plot(&game, 10, 4);
    game.cities.get_mut(host).unwrap().production = Some(Production::Wonder {
        kind: "broadway".into(),
        plot: site,
        layout: WonderLayout::SinglePlot,
    });
    assert_eq!(
        wonder_modifiers(&rules, &game, Recipient::City(host)).count(),
        0
    );
    let unaffected = [friendly, rival].map(|id| query::city_yields(&rules, &game, id));
    for (key, _) in cases {
        game.world.wonders.insert(key.into(), host);
    }
    assert_eq!(
        [friendly, rival].map(|id| query::city_yields(&rules, &game, id)),
        unaffected
    );
    let grants: Vec<_> = wonder_modifiers(&rules, &game, Recipient::City(host)).collect();
    assert_eq!(grants.len(), cases.len());
    for (grant, (key, _)) in grants.iter().zip(cases) {
        assert_eq!(
            (grant.wonder, grant.city, grant.rule_index),
            (key, host, Some(0))
        );
        assert_eq!(grant.adjustments.add.yields, Yields::ZERO);
    }
    for recipient in [
        Recipient::City(friendly),
        Recipient::City(rival),
        Recipient::Plot {
            city: host,
            plot: game.cities.get(host).unwrap().plot,
        },
    ] {
        assert_eq!(wonder_modifiers(&rules, &game, recipient).count(), 0);
    }
    // Source ownership changes do not turn a local rule into an empire grant.
    game.cities.get_mut(host).unwrap().owner = RIVAL;
    assert_eq!(
        wonder_modifiers(&rules, &game, Recipient::City(host)).count(),
        4
    );
    assert_eq!(
        wonder_modifiers(&rules, &game, Recipient::City(rival)).count(),
        0
    );
}

#[test]
fn kilwa_yield_modifiers_follow_live_suzerainty_and_wonder_ownership() {
    use c6_sim::{
        diplomacy::{CityState, CityStateCategory, CityStateIdentity},
        model::{Player, PlayerKind},
    };
    let (rules, mut game) = fixture();
    let host = city(&mut game, OWNER, 9, 4);
    let friendly = city(&mut game, OWNER, 4, 4);
    let rival = city(&mut game, RIVAL, 11, 0);
    let key = "kilwa_kisiwani";
    assert_eq!(rules.wonders[key].grants, [WonderGrant::Envoys(3)]);
    assert!(rules.wonders[key].effects.is_empty());
    let mut legacy = rules.clone();
    let wonder = legacy.wonders.get_mut(key).unwrap();
    wonder.modifier_rules.clear();
    wonder.effects = vec![WonderEffect::SuzerainYieldPercent(15)];

    let mut add_state = |identity| {
        let id = game.players.insert(Player {
            kind: PlayerKind::CityState,
            alive: true,
            ..Default::default()
        });
        game.systems.diplomacy.city_states.insert(
            id,
            CityState {
                identity,
                category: CityStateCategory::Cultural,
                quests: Default::default(),
            },
        );
        id
    };
    let kumasi = add_state(CityStateIdentity::Kumasi);
    let antananarivo = add_state(CityStateIdentity::Antananarivo);
    let custom = add_state(CityStateIdentity::Other("custom_cultural".into()));
    let set_envoys = |game: &mut Game, owner, state, count| {
        game.players
            .get_mut(owner)
            .unwrap()
            .envoys
            .insert(state, count);
    };
    let culture = |rules: &Ruleset, game: &Game| {
        [host, friendly, rival]
            .map(|city| ordinary_content::city_yield_percent(rules, game, city).culture)
    };
    let compare = |game: &Game, expected| {
        assert_eq!(culture(&rules, game), expected);
        assert_eq!(culture(&legacy, game), expected);
    };

    set_envoys(&mut game, OWNER, kumasi, 3);
    compare(&game, [0, 0, 0]);
    game.world.wonders.insert(key.into(), host);
    compare(&game, [15, 0, 0]);
    set_envoys(&mut game, OWNER, antananarivo, 3);
    compare(&game, [30, 15, 0]);
    let grants: Vec<_> = wonder_modifiers(&rules, &game, Recipient::City(host)).collect();
    assert_eq!(grants.len(), 2);
    assert!(grants.iter().all(|grant| {
        grant.wonder == key
            && grant.city == host
            && grant.rule_index.is_some()
            && grant.adjustments.percent.yields
                == (Yields {
                    culture: 15,
                    ..Yields::ZERO
                })
    }));

    set_envoys(&mut game, RIVAL, antananarivo, 3);
    compare(&game, [15, 0, 0]);
    set_envoys(&mut game, OWNER, custom, 3);
    assert_eq!(culture(&rules, &game), [30, 15, 0]);
    assert_eq!(culture(&legacy, &game), [15, 0, 0]);
    game.players.get_mut(custom).unwrap().alive = false;
    compare(&game, [15, 0, 0]);

    set_envoys(&mut game, RIVAL, kumasi, 4);
    set_envoys(&mut game, RIVAL, antananarivo, 4);
    compare(&game, [0, 0, 0]);
    game.cities.get_mut(host).unwrap().owner = RIVAL;
    compare(&game, [30, 0, 15]);
    game.world.wonders.remove(key);
    compare(&game, [0, 0, 0]);
}

#[test]
fn kilwa_scoped_modifier_definitions_roundtrip_and_validate() {
    use c6_sim::{diplomacy::CityStateCategory, modifier::ItemProductionTarget};
    let mut rules = Ruleset::stock();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let wonder = &rules.wonders["kilwa_kisiwani"];
    let encoded = serde_json::to_value(wonder).unwrap();
    let decoded: c6_sim::rules::WonderDef = serde_json::from_value(encoded).unwrap();
    assert_eq!(decoded.modifier_rules, wonder.modifier_rules);
    assert_eq!(decoded.grants, wonder.grants);
    rules.wonders.insert("kilwa_kisiwani".into(), decoded);
    assert!(validate_game(&rules, &game).is_ok());

    for (recipient, conditions, operation, message) in [
        (
            RecipientKind::City,
            vec![
                RecipientCondition::SameCity,
                RecipientCondition::OwnerSuzerainties {
                    category: CityStateCategory::Cultural,
                    minimum: 0,
                },
            ],
            Operation::AddPercent(Value::Culture(15)),
            "positive minimums",
        ),
        (
            RecipientKind::Player,
            vec![RecipientCondition::SameCity],
            Operation::AddPercent(Value::Science(15)),
            "recurring Science modifier requires SameOwner",
        ),
        (
            RecipientKind::Plot,
            vec![RecipientCondition::SameOwner],
            Operation::AddPercent(Value::ItemProduction {
                target: ItemProductionTarget::Infrastructure,
                percent: 15,
            }),
            "item Production modifier requires a scoped city",
        ),
    ] {
        rules
            .wonders
            .get_mut("kilwa_kisiwani")
            .unwrap()
            .modifier_rules = vec![Rule {
            recipient,
            conditions,
            operations: vec![operation],
        }];
        assert!(validate_game(&rules, &game).unwrap_err().contains(message));
    }
}

#[test]
fn stock_local_percent_rules_stack_before_rounding_and_preserve_legacy_pipeline() {
    let (mut rules, mut game) = fixture();
    city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let percent = Yields {
        production: 20,
        science: 20,
        culture: 20,
        faith: 20,
        ..Yields::ZERO
    };
    for key in ["broadway", "kotoku_in", "oxford_university", "ruhr_valley"] {
        game.world.wonders.insert(key.into(), host);
    }
    // Odd hundredths distinguish one additive percentage application from
    // sequential multiplication or rounding each source's bonus separately.
    let flat_bonus = 137;
    game.cities.get_mut(host).unwrap().modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::FlatYields(Yields {
            production: flat_bonus,
            science: flat_bonus,
            culture: flat_bonus,
            faith: flat_bonus,
            ..Yields::ZERO
        }),
    });
    let mut baseline = rules.clone();
    for key in ["broadway", "kotoku_in", "oxford_university", "ruhr_valley"] {
        baseline
            .wonders
            .get_mut(key)
            .unwrap()
            .modifier_rules
            .clear();
    }
    game.cities.get_mut(host).unwrap().amenities_bonus = 1;
    let base = query::city_yields(&baseline, &game, host);
    assert_eq!(query::amenities(&rules, &game, host), 0);
    game.cities.get_mut(host).unwrap().modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::YieldPercent(Yields {
            production: 13,
            science: 13,
            culture: 13,
            faith: 13,
            ..Yields::ZERO
        }),
    });
    // Custom legacy effects still combine with stock typed rules.
    rules
        .wonders
        .get_mut("broadway")
        .unwrap()
        .effects
        .push(WonderEffect::CityYieldPercent(
            CityCondition::All,
            Yields {
                production: 7,
                science: 7,
                culture: 7,
                faith: 7,
                ..Yields::ZERO
            },
        ));
    let actual = query::city_yields(&rules, &game, host);
    // The City Center supplies 1 Production, and the citizen contributes
    // 0.50 Science and 0.30 Culture. Project hundredths after scaling in Q8.
    let to_q8 = |hundredths| hundredths * 256 / 100;
    let scaled = |base_q8| (base_q8 + base_q8 * 40 / 100) * 100 / 256;
    assert_eq!(
        actual,
        Yields {
            production: scaled(to_q8(100 + flat_bonus)),
            science: scaled(to_q8(flat_bonus) + to_q8(50)),
            culture: scaled(to_q8(flat_bonus) + to_q8(30)),
            faith: scaled(to_q8(flat_bonus)),
            ..base
        }
    );
    let mut legacy = rules.clone();
    for key in ["broadway", "kotoku_in", "oxford_university", "ruhr_valley"] {
        legacy.wonders.get_mut(key).unwrap().modifier_rules.clear();
    }
    legacy
        .wonders
        .get_mut("broadway")
        .unwrap()
        .effects
        .push(WonderEffect::CityYieldPercent(CityCondition::All, percent));
    for (amenities, loyalty) in [(0, 100), (5, 100), (-4, 50), (3, 25)] {
        let state = game.cities.get_mut(host).unwrap();
        state.amenities_bonus = amenities + 1;
        state.loyalty = loyalty;
        assert_eq!(
            query::city_yields(&rules, &game, host),
            query::city_yields(&legacy, &game, host),
            "amenities {amenities}, Loyalty {loyalty}"
        );
        assert_eq!(
            ordinary_content::city_yields(&rules, &game, host),
            ordinary_content::city_yields(&legacy, &game, host)
        );
    }
}
