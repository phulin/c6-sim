use crate::owner_activation::next_activation;
use c6_sim::model::DistrictKind;
use std::{num::NonZeroU8, sync::Arc};

use c6_sim::{
    Command, Simulator,
    geography::{self, NaturalWonder},
    government::GovernmentPhase,
    hex::{Board, Hex},
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{City, District, Feature, Game, Improvement, Plot, Production, Religion, Terrain},
    modifier::{
        AdjacentPlotCondition, DistrictAdjacencyModifier, DistrictAdjacencyRecipient,
        DistrictAdjacencyYieldCopy, DistrictAdjacencyYieldModifier, Operation, RecipientCondition,
        RecipientKind, Rule, Value, YieldChannel,
    },
    ordinary_content::{self, PolicyEffect},
    production::{self, ConstructionStatus},
    query,
    rules::{DistrictAdjacencyRule, DistrictAdjacencySource, DistrictDef, Ruleset},
    setup::{GameConfig, new_game},
    yields::Yields,
};

const OWNER: PlayerId = PlayerId(0);

fn fixture() -> (Ruleset, Game, CityId, PlotId, Vec<PlotId>) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 10,
            height: 10,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.board = Board::new(10, 10, false, Plot::default());
    game.systems.geography = Default::default();
    game.units = Default::default();
    let player = game.players.get_mut(OWNER).unwrap();
    player.units.clear();
    player.known_cliff_edges.clear();
    player.civilization = "rome".into();
    player.leader = "trajan".into();

    let center = game.board.id_at(Hex { q: 1, r: 3 }).unwrap();
    let plot = game.board.id_at(Hex { q: 3, r: 3 }).unwrap();
    let city = add_city(&mut game, center);
    game.players.get_mut(OWNER).unwrap().capital = Some(city);
    claim(&mut game, city, plot);
    let neighbors = game.board.neighbors(plot);
    (rules, game, city, plot, neighbors)
}

fn claim(game: &mut Game, city: CityId, plot: PlotId) {
    game.cities.get_mut(city).unwrap().territory.insert(plot);
    game.board.get_mut(plot).unwrap().owner = Some(OWNER);
}

fn add_city(game: &mut Game, plot: PlotId) -> CityId {
    let city = game.cities.insert(City {
        owner: OWNER,
        founder: OWNER,
        plot,
        population: 1,
        amenities_bonus: 1,
        hp: 200,
        loyalty: 100,
        ..City::default()
    });
    game.players.get_mut(OWNER).unwrap().cities.push(city);
    game.board.get_mut(plot).unwrap().city = Some(city);
    add_district(game, city, plot, DistrictKind::CityCenter);
    city
}

fn add_district(game: &mut Game, city: CityId, plot: PlotId, kind: DistrictKind) -> DistrictId {
    claim(game, city, plot);
    let id = game.districts.insert(District {
        city,
        plot,
        kind,
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    game.board.get_mut(plot).unwrap().district = Some(id);
    id
}

fn improve(game: &mut Game, plot: PlotId, kind: &str) {
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: kind.into(),
        pillaged: false,
    });
}

#[test]
fn campus_and_holy_site_count_their_own_features_and_separate_pairs() {
    let (rules, mut game, city, plot, adjacent) = fixture();
    let campus =
        |game: &Game| query::district_adjacency(&rules, game, plot, DistrictKind::Campus).science;
    let holy =
        |game: &Game| query::district_adjacency(&rules, game, plot, DistrictKind::HolySite).faith;
    game.board.get_mut(adjacent[0]).unwrap().feature = Some(Feature::Rainforest);
    game.board.get_mut(adjacent[1]).unwrap().feature = Some(Feature::Woods);
    add_district(&mut game, city, adjacent[2], DistrictKind::CommercialHub);
    assert_eq!((campus(&game), holy(&game)), (0, 0));

    game.board.get_mut(adjacent[3]).unwrap().feature = Some(Feature::Woods);
    improve(&mut game, adjacent[3], "lumber_mill");
    assert_eq!((campus(&game), holy(&game)), (0, 100));

    game.board.get_mut(adjacent[4]).unwrap().feature = Some(Feature::Rainforest);
    let unfinished = add_district(
        &mut game,
        city,
        adjacent[5],
        DistrictKind::EntertainmentComplex,
    );
    game.districts.get_mut(unfinished).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!((campus(&game), holy(&game)), (100, 100));
    game.districts.get_mut(unfinished).unwrap().construction = ConstructionStatus::Complete;
    assert_eq!((campus(&game), holy(&game)), (200, 200));
    game.districts.get_mut(unfinished).unwrap().pillaged = true;
    assert_eq!((campus(&game), holy(&game)), (100, 100));

    game.board.get_mut(adjacent[0]).unwrap().feature = None;
    game.board.get_mut(adjacent[0]).unwrap().terrain = Terrain::Mountain;
    game.board.get_mut(adjacent[4]).unwrap().feature = Some(Feature::Geothermal);
    assert_eq!((campus(&game), holy(&game)), (300, 200));

    let brazil = game.players.get_mut(OWNER).unwrap();
    brazil.civilization = "brazil".into();
    brazil.leader = "pedro_ii".into();
    game.board.get_mut(adjacent[4]).unwrap().feature = Some(Feature::Rainforest);
    assert_eq!((campus(&game), holy(&game)), (200, 300));
}

#[test]
fn wrapped_map_edge_counts_signed_rule_groups_and_pantheon_adjacency() {
    let (mut rules, mut game, city, _, _) = fixture();
    game.board.wrap_x = true;
    let plot = PlotId(0);
    claim(&mut game, city, plot);
    for id in [PlotId(1), PlotId(9)] {
        game.board.get_mut(id).unwrap().feature = Some(Feature::Woods);
    }
    game.board.get_mut(PlotId(10)).unwrap().feature = Some(Feature::Rainforest);
    let holy_site = rules.districts.get_mut(DistrictKind::HolySite).unwrap();
    holy_site.adjacency_rules = vec![
        DistrictAdjacencyRule {
            source: DistrictAdjacencySource::Feature(Feature::Woods),
            per: NonZeroU8::new(2).unwrap(),
            percent: -200,
        },
        DistrictAdjacencyRule {
            source: DistrictAdjacencySource::Feature(Feature::Rainforest),
            per: NonZeroU8::new(2).unwrap(),
            percent: 100,
        },
    ];
    game.players.get_mut(OWNER).unwrap().pantheon = Some("sacred_path".into());

    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::HolySite).faith,
        -100
    );
    assert_eq!(
        query::starting_district_adjacency(&rules, &game, plot, DistrictKind::HolySite.as_str())
            .faith,
        -100
    );
}

#[test]
fn stock_pantheons_add_one_faith_per_matching_tile_with_legacy_fallback() {
    let (mut rules, mut game, _, plot, adjacent) = fixture();
    rules.districts.insert(
        DistrictKind::Ikanda,
        rules.districts[DistrictKind::Lavra].clone(),
    );
    let mut replacement = rules.unique_content[DistrictKind::Lavra.as_str()].clone();
    replacement.replaces = Some(DistrictKind::Lavra.as_str().into());
    rules.unique_content.insert("ikanda".into(), replacement);
    game.board.get_mut(adjacent[0]).unwrap().feature = Some(Feature::Rainforest);
    for &id in &adjacent[1..3] {
        game.board.get_mut(id).unwrap().terrain = Terrain::Tundra;
    }
    game.board.get_mut(adjacent[2]).unwrap().hills = true;
    for &id in &adjacent[3..] {
        game.board.get_mut(id).unwrap().terrain = Terrain::Desert;
    }
    game.board.get_mut(adjacent[4]).unwrap().hills = true;
    game.board.get_mut(adjacent[5]).unwrap().feature = Some(Feature::Floodplains);

    let mut legacy_rules = rules.clone();
    for (key, faith) in [
        ("sacred_path", 100),
        ("dance_of_the_aurora", 200),
        ("desert_folklore", 300),
    ] {
        game.players.get_mut(OWNER).unwrap().pantheon = Some(key.into());
        let belief = legacy_rules.beliefs.get_mut(key).unwrap();
        assert_eq!(belief.adjacency_modifiers.len(), 1);
        belief.modifier_rules.push(Rule {
            recipient: RecipientKind::OwnedPlot,
            conditions: vec![RecipientCondition::HasFeature(Feature::Woods)],
            operations: vec![Operation::Add(Value::Faith(500))],
        });
        let mut legacy = serde_json::to_value(&*belief).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("adjacency_modifiers");
        *belief = serde_json::from_value(legacy).unwrap();

        for rulebook in [&rules, &legacy_rules] {
            for kind in [
                DistrictKind::HolySite,
                DistrictKind::Lavra,
                DistrictKind::Ikanda,
            ] {
                assert_eq!(
                    query::starting_district_adjacency(rulebook, &game, plot, kind.as_str()).faith,
                    faith
                );
            }
            assert_eq!(
                query::district_adjacency(rulebook, &game, plot, DistrictKind::Campus).faith,
                0
            );
        }
    }
}

#[test]
fn typed_pantheon_adjacency_is_shared_by_placement_and_work_ethic() {
    let (mut rules, mut game, city, plot, adjacent) = fixture();
    let player = game.players.get_mut(OWNER).unwrap();
    player.pantheon = Some("sacred_path".into());
    player.civics.insert("theology".into());
    player.policies.insert("scripture".into());
    game.board.get_mut(adjacent[0]).unwrap().feature = Some(Feature::Rainforest);
    for &id in &adjacent[1..3] {
        game.board.get_mut(id).unwrap().terrain = Terrain::Tundra;
    }
    let modifier = |family: DistrictKind, adjacent, operation| DistrictAdjacencyYieldModifier {
        recipient: DistrictAdjacencyRecipient::OwnedDistrictFamily(family.into()),
        adjacent,
        operation,
    };
    let modifiers = vec![
        modifier(
            DistrictKind::HolySite,
            AdjacentPlotCondition::Terrain(Terrain::Tundra),
            Operation::Add(Value::Faith(125)),
        ),
        modifier(
            DistrictKind::HolySite,
            AdjacentPlotCondition::Feature(Feature::Rainforest),
            Operation::Add(Value::Faith(-25)),
        ),
        modifier(
            DistrictKind::Campus,
            AdjacentPlotCondition::Feature(Feature::Rainforest),
            Operation::Add(Value::Science(75)),
        ),
    ];
    let serialized = serde_json::to_string(&modifiers).unwrap();
    let decoded: Vec<DistrictAdjacencyYieldModifier> = serde_json::from_str(&serialized).unwrap();
    assert_eq!(decoded, modifiers);
    rules
        .beliefs
        .get_mut("sacred_path")
        .unwrap()
        .adjacency_modifiers = decoded;
    c6_sim::validation::validate_game(&rules, &game).unwrap();

    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Campus).science,
        75
    );
    assert_eq!(
        query::starting_district_adjacency(&rules, &game, plot, DistrictKind::HolySite.as_str())
            .faith,
        225
    );
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::HolySite).faith,
        450
    );
    game.board.get_mut(plot).unwrap().owner = None;
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::HolySite).faith,
        0
    );

    let lavra = add_district(&mut game, city, plot, DistrictKind::Lavra);
    rules
        .districts
        .get_mut(DistrictKind::Lavra)
        .unwrap()
        .base_yields
        .faith = 137;
    game.districts
        .get_mut(lavra)
        .unwrap()
        .buildings
        .install("shrine".into());
    let baseline = query::city_yields(&rules, &game, city);
    let religion = game.world.religions.insert(Religion {
        founder: OWNER,
        name: "Test Faith".into(),
        beliefs: ["work_ethic".into()].into(),
        holy_city: Some(city),
    });
    c6_sim::religion::add_pressure(&mut game, city, religion, 10_000);
    let expected = Yields {
        production: 450,
        ..Yields::ZERO
    };
    let mut legacy_rules = rules.clone();
    // An authored effect in a different channel still leaves the stock adjacency copy active.
    legacy_rules
        .beliefs
        .get_mut("work_ethic")
        .unwrap()
        .modifier_rules = rules.beliefs["religious_community"].modifier_rules.clone();
    let encoded = serde_json::to_string(&rules).unwrap();
    let decoded: Ruleset = serde_json::from_str(&encoded).unwrap();
    for rulebook in [&rules, &legacy_rules, &decoded] {
        assert_eq!(
            c6_sim::religion::city_yields(rulebook, &game, city),
            expected
        );
        assert_eq!(
            query::city_yields(rulebook, &game, city) - baseline,
            expected
        );
        assert_eq!(
            query::starting_district_adjacency(rulebook, &game, plot, DistrictKind::Lavra.as_str()),
            Yields {
                faith: 225,
                ..Yields::ZERO
            }
        );
        assert_eq!(
            query::district_adjacency(rulebook, &game, plot, DistrictKind::Lavra),
            Yields {
                faith: 450,
                ..Yields::ZERO
            }
        );
    }

    let mut sim = Simulator {
        rules: Arc::new(decoded),
        game: game.clone(),
    };
    for command in [
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
        Command::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
    ] {
        sim.execute(OWNER, command).unwrap();
    }
    let current = query::city_yields(&sim.rules, &sim.game, city).production;
    let expected_progress = query::production_yield(&sim.rules, &sim.game, city, current);
    next_activation(&mut sim, OWNER);
    assert_eq!(production::progress(&sim.game, city), expected_progress);

    game.districts.get_mut(lavra).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(
        c6_sim::religion::city_yields(&rules, &game, city),
        Yields::ZERO
    );
    game.districts.get_mut(lavra).unwrap().construction = ConstructionStatus::Complete;
    game.districts.get_mut(lavra).unwrap().pillaged = true;
    assert_eq!(
        c6_sim::religion::city_yields(&rules, &game, city),
        Yields::ZERO
    );
}

#[test]
fn follower_adjacency_copy_rules_override_stock_and_validate_their_scope() {
    let (mut rules, mut game, city, plot, adjacent) = fixture();
    add_district(&mut game, city, plot, DistrictKind::HolySite);
    game.board.get_mut(adjacent[0]).unwrap().terrain = Terrain::Mountain;
    let religion = game.world.religions.insert(Religion {
        founder: OWNER,
        name: "Test Faith".into(),
        beliefs: ["work_ethic".into()].into(),
        holy_city: Some(city),
    });
    game.cities
        .get_mut(city)
        .unwrap()
        .religion_followers
        .insert(religion, 1);

    let copy = Operation::Add(Value::DistrictAdjacencyYieldCopy(
        DistrictAdjacencyYieldCopy {
            source: YieldChannel::Faith,
            target: YieldChannel::Culture,
        },
    ));
    let authored = Rule {
        recipient: RecipientKind::District,
        conditions: vec![RecipientCondition::DistrictFamily(DistrictKind::HolySite)],
        operations: vec![copy],
    };
    assert_eq!(rules.beliefs["work_ethic"].modifier_rules.len(), 1);
    rules.beliefs.get_mut("work_ethic").unwrap().modifier_rules = vec![authored.clone()];
    c6_sim::validation::validate_game(&rules, &game).unwrap();
    assert_eq!(
        c6_sim::religion::city_yields(&rules, &game, city),
        Yields {
            culture: 100,
            ..Yields::ZERO
        }
    );

    // Observatory stands in for a family that the ruleset does not install.
    let observatory = rules.districts.remove(DistrictKind::Observatory).unwrap();
    for (family, operation) in [
        (DistrictKind::Observatory, copy),
        (DistrictKind::Lavra, copy),
        (
            DistrictKind::HolySite,
            Operation::Add(Value::Production(100)),
        ),
    ] {
        rules.beliefs.get_mut("work_ethic").unwrap().modifier_rules = vec![Rule {
            conditions: vec![RecipientCondition::DistrictFamily(family.into())],
            operations: vec![operation],
            ..authored.clone()
        }];
        let error = c6_sim::validation::validate_game(&rules, &game).unwrap_err();
        assert!(error.starts_with("belief \"work_ethic\" modifier rule [0]"));
    }
    rules
        .districts
        .insert(DistrictKind::Observatory, observatory);
}

#[test]
fn pantheon_adjacency_modifiers_validate_the_recipient_and_operation() {
    let (mut rules, game, _, _, _) = fixture();
    let mut modifier = rules.beliefs["sacred_path"].adjacency_modifiers[0].clone();
    // Observatory stands in for a family that the ruleset does not install.
    let observatory = rules.districts.remove(DistrictKind::Observatory).unwrap();
    for (family, operation) in [
        (DistrictKind::Observatory, Operation::Add(Value::Faith(100))),
        (DistrictKind::Lavra, Operation::Add(Value::Faith(100))),
        (
            DistrictKind::HolySite,
            Operation::AddPercent(Value::Faith(100)),
        ),
        (DistrictKind::HolySite, Operation::Add(Value::Housing(1))),
    ] {
        modifier.recipient = DistrictAdjacencyRecipient::OwnedDistrictFamily(family.into());
        modifier.operation = operation;
        rules
            .beliefs
            .get_mut("sacred_path")
            .unwrap()
            .adjacency_modifiers[0] = modifier.clone();
        assert_eq!(
            c6_sim::validation::validate_game(&rules, &game),
            Err("belief \"sacred_path\" invalid adjacency modifier [0]".into())
        );
    }
    rules
        .districts
        .insert(DistrictKind::Observatory, observatory);
    rules
        .beliefs
        .get_mut("sacred_path")
        .unwrap()
        .adjacency_modifiers
        .clear();
    rules
        .beliefs
        .get_mut("feed_the_world")
        .unwrap()
        .adjacency_modifiers = rules.beliefs["desert_folklore"].adjacency_modifiers.clone();
    assert_eq!(
        c6_sim::validation::validate_game(&rules, &game),
        Err("belief \"feed_the_world\" adjacency modifiers require a catalog Pantheon".into())
    );
}

#[test]
fn natural_wonder_tiles_supply_explicit_bonuses_and_replace_ordinary_features() {
    let (rules, mut game, _, plot, adjacent) = fixture();
    for &id in &adjacent[..3] {
        let tile = game.board.get_mut(id).unwrap();
        tile.terrain = Terrain::Coast;
        tile.feature = Some(Feature::Reef);
    }
    geography::place_wonder(
        &mut game,
        NaturalWonder::GreatBarrierReef,
        [adjacent[0], adjacent[1]].into(),
    )
    .unwrap();
    geography::place_wonder(
        &mut game,
        NaturalWonder::Pamukkale,
        [adjacent[3], adjacent[4]].into(),
    )
    .unwrap();
    geography::place_wonder(
        &mut game,
        NaturalWonder::MountKilimanjaro,
        [adjacent[5]].into(),
    )
    .unwrap();
    type YieldComponent = fn(Yields) -> i32;
    let cases: [(DistrictKind, YieldComponent, i32); 4] = [
        (DistrictKind::Campus, |y: Yields| y.science, 1100),
        (DistrictKind::HolySite, |y: Yields| y.faith, 1300),
        (DistrictKind::CommercialHub, |y: Yields| y.gold, 400),
        (DistrictKind::TheaterSquare, |y: Yields| y.culture, 400),
    ];
    for (kind, channel, expected) in cases {
        assert_eq!(
            channel(query::district_adjacency(&rules, &game, plot, kind)),
            expected
        );
    }
}

#[test]
fn commercial_hub_uses_its_own_river_edges_and_operating_harbor_replacements() {
    let (rules, mut game, city, plot, adjacent) = fixture();
    let gold = |game: &Game| {
        query::district_adjacency(&rules, game, plot, DistrictKind::CommercialHub).gold
    };
    assert!(game.board.set_river(adjacent[0], adjacent[1], true));
    assert_eq!(gold(&game), 0);
    assert!(game.board.set_river(plot, adjacent[0], true));
    assert!(game.board.set_river(plot, adjacent[1], true));
    assert_eq!(gold(&game), 200);
    game.board.get_mut(adjacent[2]).unwrap().terrain = Terrain::Coast;
    let cothon = add_district(&mut game, city, adjacent[2], DistrictKind::Cothon);
    assert_eq!(gold(&game), 400);
    add_district(&mut game, city, adjacent[3], DistrictKind::Campus);
    assert_eq!(gold(&game), 500);
    game.districts.get_mut(cothon).unwrap().pillaged = true;
    assert_eq!(gold(&game), 200);
}

#[test]
fn harbor_uses_city_centers_and_revealed_coastal_resources_only() {
    let (rules, mut game, _, plot, adjacent) = fixture();
    game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    let gold =
        |game: &Game| query::district_adjacency(&rules, game, plot, DistrictKind::Harbor).gold;
    add_city(&mut game, adjacent[0]);
    for (index, terrain, key) in [
        (1, Terrain::Coast, "fish"),
        (2, Terrain::Ocean, "fish"),
        (3, Terrain::Grassland, "wheat"),
        (4, Terrain::Coast, "oil"),
        (5, Terrain::Coast, "wheat"),
    ] {
        let tile = game.board.get_mut(adjacent[index]).unwrap();
        tile.terrain = terrain;
        tile.resource = Some(key.into());
    }
    assert_eq!(gold(&game), 300);
    let reveal = rules.resources["oil"].reveal_technology.clone().unwrap();
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert(reveal);
    assert_eq!(gold(&game), 400);
}

#[test]
fn industrial_zone_stacks_operating_infrastructure_deposits_and_independent_improvement_pairs() {
    let (rules, mut game, city, plot, adjacent) = fixture();
    let production = |game: &Game| {
        query::district_adjacency(&rules, game, plot, DistrictKind::IndustrialZone).production
    };
    improve(&mut game, adjacent[0], "mine");
    improve(&mut game, adjacent[1], "lumber_mill");
    let bath = add_district(&mut game, city, adjacent[2], DistrictKind::Bath);
    assert_eq!(production(&game), 200);
    improve(&mut game, adjacent[3], "mine");
    improve(&mut game, adjacent[4], "lumber_mill");
    improve(&mut game, adjacent[5], "quarry");
    assert_eq!(production(&game), 500);

    let mine = game.board.get_mut(adjacent[0]).unwrap();
    mine.resource = Some("iron".into());
    assert_eq!(production(&game), 500);
    let reveal = rules.resources["iron"].reveal_technology.clone().unwrap();
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert(reveal);
    assert_eq!(production(&game), 600);
    game.board
        .get_mut(adjacent[0])
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(production(&game), 500);

    game.board.get_mut(adjacent[4]).unwrap().improvement = None;
    game.board.get_mut(adjacent[5]).unwrap().improvement = None;
    add_district(&mut game, city, adjacent[4], DistrictKind::Dam);
    add_district(&mut game, city, adjacent[5], DistrictKind::Canal);
    assert_eq!(production(&game), 800);
    game.districts.get_mut(bath).unwrap().pillaged = true;
    assert_eq!(production(&game), 600);
}

#[test]
fn theater_square_counts_completed_world_wonders_and_operational_entertainment_families() {
    let (rules, mut game, city, plot, adjacent) = fixture();
    let culture = |game: &Game| {
        query::district_adjacency(&rules, game, plot, DistrictKind::TheaterSquare).culture
    };
    let carnival = add_district(&mut game, city, adjacent[0], DistrictKind::StreetCarnival);
    let copacabana = add_district(&mut game, city, adjacent[1], DistrictKind::Copacabana);
    game.districts.get_mut(carnival).unwrap().construction = ConstructionStatus::Placed;
    game.districts.get_mut(copacabana).unwrap().pillaged = true;

    let wonder = adjacent[2];
    claim(&mut game, city, wonder);
    game.board.get_mut(wonder).unwrap().terrain = Terrain::Desert;
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert("masonry".into());
    let order = Production::Wonder {
        kind: "pyramids".into(),
        plot: wonder,
        layout: Default::default(),
    };
    production::select(&rules, &mut game, city, order.clone()).unwrap();
    assert_eq!(culture(&game), 0);
    let cost = query::production_cost_in_city(&rules, &game, city, &order).unwrap();
    production::add(&rules, &mut game, city, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &rules,
        &mut game,
        city,
        &mut Vec::new()
    ));
    assert_eq!(culture(&game), 200);
    game.districts.get_mut(carnival).unwrap().construction = ConstructionStatus::Complete;
    game.districts.get_mut(copacabana).unwrap().pillaged = false;
    assert_eq!(culture(&game), 700);
}

#[test]
fn installed_rules_round_trip_and_produce_the_same_science_in_queries_and_settlement() {
    let (mut rules, mut game, city, plot, adjacent) = fixture();
    let encoded = serde_json::to_value(&rules.districts[DistrictKind::Campus]).unwrap();
    let decoded: DistrictDef = serde_json::from_value(encoded.clone()).unwrap();
    assert_eq!(
        decoded.adjacency_rules,
        rules.districts[DistrictKind::Campus].adjacency_rules
    );
    let mut invalid = encoded;
    invalid["adjacency_rules"][0]["per"] = 0.into();
    assert!(serde_json::from_value::<DistrictDef>(invalid).is_err());

    let campus = add_district(&mut game, city, plot, DistrictKind::Campus);
    game.districts.get_mut(campus).unwrap().construction = ConstructionStatus::Placed;
    game.board.get_mut(adjacent[0]).unwrap().terrain = Terrain::Mountain;
    for &id in &adjacent[1..3] {
        game.board.get_mut(id).unwrap().feature = Some(Feature::Rainforest);
    }
    let player = game.players.get_mut(OWNER).unwrap();
    player.civics.insert("recorded_history".into());
    player.policies.insert("natural_philosophy".into());
    let baseline = query::city_yields(&rules, &game, city).science;
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Campus),
        Yields::ZERO
    );
    game.districts.get_mut(campus).unwrap().construction = ConstructionStatus::Complete;
    let campus_def = rules.districts.get_mut(DistrictKind::Campus).unwrap();
    campus_def
        .adjacency_rules
        .retain(|rule| rule.source != DistrictAdjacencySource::Mountain);
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Campus).science,
        200
    );
    assert_eq!(
        query::city_yields(&rules, &game, city).science,
        baseline + 200
    );

    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.execute(
        OWNER,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    sim.execute(
        OWNER,
        Command::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
    )
    .unwrap();
    let expected = query::player_recurring_science(&sim.rules, &sim.game, OWNER);
    next_activation(&mut sim, OWNER);
    assert_eq!(
        sim.game
            .players
            .get(OWNER)
            .unwrap()
            .research
            .invested("pottery"),
        expected
    );
}

#[test]
fn stock_adjacency_cards_target_the_documented_district_families() {
    let rules = Ruleset::stock();
    for (key, expected) in [
        ("aesthetics", &[DistrictKind::TheaterSquare][..]),
        ("collectivism", &[DistrictKind::IndustrialZone][..]),
        ("craftsmen", &[DistrictKind::IndustrialZone][..]),
        (
            "economic_union",
            &[DistrictKind::CommercialHub, DistrictKind::Harbor][..],
        ),
        (
            "five_year_plan",
            &[DistrictKind::Campus, DistrictKind::IndustrialZone][..],
        ),
        ("natural_philosophy", &[DistrictKind::Campus][..]),
        ("naval_infrastructure", &[DistrictKind::Harbor][..]),
        ("scripture", &[DistrictKind::HolySite][..]),
        ("sports_media", &[DistrictKind::TheaterSquare][..]),
        ("town_charters", &[DistrictKind::CommercialHub][..]),
    ] {
        let families: Vec<_> = rules.policies[key]
            .effects
            .iter()
            .filter_map(|effect| match effect {
                PolicyEffect::DistrictAdjacencyModifier(DistrictAdjacencyModifier {
                    recipient: DistrictAdjacencyRecipient::OwnedDistrictFamily(family),
                    operation,
                }) => {
                    assert_eq!(
                        *operation,
                        Operation::AddPercent(Value::DistrictAdjacency(100))
                    );
                    Some(*family)
                }
                PolicyEffect::Adjacency(..) => panic!("{key} uses the legacy effect"),
                _ => None,
            })
            .collect();
        assert_eq!(families, expected, "{key}");
    }
}

#[test]
fn adjacency_policy_rules_validate_the_district_and_percentage_operation() {
    let (mut rules, game, _, _, _) = fixture();
    let stock = &rules.policies["scripture"].effects[0];
    let decoded: PolicyEffect =
        serde_json::from_value(serde_json::to_value(stock).unwrap()).unwrap();
    assert_eq!(&decoded, stock);

    // Observatory stands in for a family that the ruleset does not install.
    let observatory = rules.districts.remove(DistrictKind::Observatory).unwrap();
    for (family, operation) in [
        (
            DistrictKind::Observatory,
            Operation::AddPercent(Value::DistrictAdjacency(100)),
        ),
        (
            DistrictKind::HolySite,
            Operation::Add(Value::DistrictAdjacency(100)),
        ),
        (
            DistrictKind::HolySite,
            Operation::AddPercent(Value::Faith(100)),
        ),
    ] {
        rules.policies.get_mut("scripture").unwrap().effects[0] =
            PolicyEffect::DistrictAdjacencyModifier(DistrictAdjacencyModifier {
                recipient: DistrictAdjacencyRecipient::OwnedDistrictFamily(family.into()),
                operation,
            });
        assert_eq!(
            c6_sim::validation::validate_game(&rules, &game),
            Err("invalid policy effect: scripture".into())
        );
    }
    rules
        .districts
        .insert(DistrictKind::Observatory, observatory);
}

#[test]
fn scripture_scales_replacement_adjacency_and_leaves_direct_faith_alone() {
    let (mut rules, mut game, city, plot, adjacent) = fixture();
    let lavra = add_district(&mut game, city, plot, DistrictKind::Lavra);
    game.districts
        .get_mut(lavra)
        .unwrap()
        .buildings
        .install("shrine".into());
    let def = rules.districts.get_mut(DistrictKind::Lavra).unwrap();
    def.base_yields.faith = 137;
    def.adjacency.faith = 101;
    game.board.get_mut(adjacent[0]).unwrap().terrain = Terrain::Mountain;
    for &id in &adjacent[1..3] {
        game.board.get_mut(id).unwrap().terrain = Terrain::Desert;
    }
    let player = game.players.get_mut(OWNER).unwrap();
    player.pantheon = Some("desert_folklore".into());
    player.civics.insert("theology".into());
    let baseline = query::city_yields(&rules, &game, city);
    assert!(baseline.faith > 301);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .policies
        .insert("scripture".into());

    let legacy: PolicyEffect = serde_json::from_str(r#"{"Adjacency":["holy_site",100]}"#).unwrap();
    let mut legacy_rules = rules.clone();
    legacy_rules.policies.get_mut("scripture").unwrap().effects = vec![legacy];
    let expected = Yields {
        faith: 602,
        ..Yields::ZERO
    };
    for rulebook in [&rules, &legacy_rules] {
        assert_eq!(
            query::district_adjacency(rulebook, &game, plot, DistrictKind::Lavra),
            expected
        );
        assert_eq!(
            query::city_yields(rulebook, &game, city) - baseline,
            Yields {
                faith: 301,
                ..Yields::ZERO
            }
        );
    }

    // Both formats contribute before rounding the combined multiplier.
    let effects = &mut rules.policies.get_mut("scripture").unwrap().effects;
    let PolicyEffect::DistrictAdjacencyModifier(modifier) = &mut effects[0] else {
        panic!("Scripture must install a typed adjacency modifier");
    };
    modifier.operation = Operation::AddPercent(Value::DistrictAdjacency(50));
    effects.push(PolicyEffect::Adjacency(DistrictKind::HolySite, 50));
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Lavra),
        expected
    );
    assert_eq!(
        ordinary_content::district_adjacency_percent(
            &rules,
            &game,
            OWNER,
            DistrictKind::Campus.as_str()
        ),
        0
    );

    let starting = Yields {
        faith: 301,
        ..Yields::ZERO
    };
    assert_eq!(
        query::starting_district_adjacency(&rules, &game, plot, DistrictKind::Lavra.as_str()),
        starting
    );
    game.players.get_mut(OWNER).unwrap().government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 1,
    };
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Lavra),
        starting
    );
}

#[test]
fn adjacency_conversion_uses_the_multiplied_yield_of_a_harbor_replacement() {
    let (mut rules, mut game, city, plot, adjacent) = fixture();
    game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    add_district(&mut game, city, plot, DistrictKind::Cothon);
    for &id in &adjacent[..2] {
        let tile = game.board.get_mut(id).unwrap();
        tile.terrain = Terrain::Coast;
        tile.resource = Some("fish".into());
    }
    // Install a conversion on an ordinary card so this test needs no optional game mode.
    rules
        .policies
        .get_mut("naval_infrastructure")
        .unwrap()
        .effects
        .push(PolicyEffect::CommercialAdjacencyScience);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .policies
        .insert("naval_infrastructure".into());
    let starting = Yields {
        gold: 200,
        ..Yields::ZERO
    };
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Cothon),
        starting
    );
    game.players
        .get_mut(OWNER)
        .unwrap()
        .civics
        .insert("naval_tradition".into());
    assert_eq!(
        query::starting_district_adjacency(&rules, &game, plot, DistrictKind::Cothon.as_str()),
        starting
    );
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Cothon),
        Yields {
            gold: 400,
            science: 400,
            ..Yields::ZERO
        },
    );
}
