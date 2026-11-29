use crate::owner_activation::next_activation;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::PolicyKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::UnitKind;
use c6_sim::religion::BeliefId;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use std::{num::NonZeroU8, sync::Arc};

use c6_sim::{
    Command, Simulator,
    government::GovernmentPhase,
    hex::{Board, Hex},
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{City, District, Feature, Game, Improvement, Plot, Production, Religion, Terrain},
    modifier::{
        AdjacentPlotCondition, DistrictAdjacencyRecipient, DistrictAdjacencyYieldModifier,
        Operation, Value,
        recipient::{
            self, Adjustment, CityCondition, DistrictAdjacencyAdjustment, DistrictCondition,
            DistrictModifier, PlayerCondition,
        },
    },
    ordinary_content::CityCondition as CityFact,
    production::{self, ConstructionStatus},
    query,
    rules::{DistrictAdjacencyRule, DistrictAdjacencySource, DistrictFamily, PolicyDef, Ruleset},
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
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
    player.leader = Some(LeaderKind::Trajan);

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

fn improve(game: &mut Game, plot: PlotId, kind: ImprovementKind) {
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind,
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
    improve(&mut game, adjacent[3], ImprovementKind::LumberMill);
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
    brazil.civilization = Some(PlayerCivilization::Major(CivilizationKind::Brazil));
    brazil.leader = Some(LeaderKind::PedroIi);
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
    game.players.get_mut(OWNER).unwrap().pantheon = Some(BeliefId::SacredPath);

    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::HolySite).faith,
        -100
    );
    assert_eq!(
        query::starting_district_adjacency(&rules, &game, plot, DistrictKind::HolySite).faith,
        -100
    );
}

#[test]
fn repeated_adjacency_rows_and_passive_contributions_saturate_in_source_order() {
    let (mut rules, mut game, city, plot, adjacent) = fixture();
    for &id in &adjacent[..5] {
        game.board.get_mut(id).unwrap().feature = Some(Feature::Woods);
    }
    for (plot, kind, contribution) in [
        (adjacent[0], DistrictKind::GovernmentPlaza, i32::MAX),
        (adjacent[1], DistrictKind::Campus, 100),
        (adjacent[2], DistrictKind::TheaterSquare, -i32::MAX),
    ] {
        add_district(&mut game, city, plot, kind);
        rules
            .districts
            .get_mut(kind)
            .unwrap()
            .adjacency_contribution_percent = contribution;
    }
    let holy_site = rules.districts.get_mut(DistrictKind::HolySite).unwrap();
    let per = NonZeroU8::new(2).unwrap();
    holy_site.adjacency_rules = vec![
        DistrictAdjacencyRule {
            source: DistrictAdjacencySource::Feature(Feature::Woods),
            per,
            percent: i32::MAX,
        },
        DistrictAdjacencyRule {
            source: DistrictAdjacencySource::Feature(Feature::Woods),
            per,
            percent: 100,
        },
        DistrictAdjacencyRule {
            source: DistrictAdjacencySource::Feature(Feature::Woods),
            per,
            percent: -i32::MAX,
        },
        DistrictAdjacencyRule {
            source: DistrictAdjacencySource::District,
            per,
            percent: 200,
        },
    ];

    // The woods rows fold to -1, one district pair contributes 200, and the
    // passive sources independently fold to zero in the board's neighbor order.
    assert_eq!(
        query::starting_district_adjacency(&rules, &game, plot, DistrictKind::HolySite).faith,
        199,
    );
}

#[test]
fn typed_pantheon_adjacency_is_shared_by_placement_and_work_ethic() {
    let (mut rules, mut game, city, plot, adjacent) = fixture();
    let player = game.players.get_mut(OWNER).unwrap();
    player.pantheon = Some(BeliefId::SacredPath);
    player.civics.insert(CivicId::Theology);
    player.policies.insert(PolicyKind::Scripture);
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
        .get_mut(BeliefId::SacredPath)
        .unwrap()
        .adjacency_modifiers = decoded;
    c6_sim::validation::validate_game(&rules, &game).unwrap();

    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Campus).science,
        75
    );
    assert_eq!(
        query::starting_district_adjacency(&rules, &game, plot, DistrictKind::HolySite).faith,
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
        .install(c6_sim::model::BuildingKind::Shrine);
    let baseline = query::city_yields(&rules, &game, city);
    let religion = game.world.religions.insert(Religion {
        founder: OWNER,
        name: "Test Faith".into(),
        beliefs: [BeliefId::WorkEthic].into(),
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
        .get_mut(BeliefId::WorkEthic)
        .unwrap()
        .modifier_rules = rules.beliefs[BeliefId::ReligiousCommunity]
        .modifier_rules
        .clone();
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
            query::starting_district_adjacency(rulebook, &game, plot, DistrictKind::Lavra),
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
            technology: TechnologyId::Pottery,
        },
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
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
        (1, Terrain::Coast, ResourceKind::Fish),
        (2, Terrain::Ocean, ResourceKind::Fish),
        (3, Terrain::Grassland, ResourceKind::Wheat),
        (4, Terrain::Coast, ResourceKind::Oil),
        (5, Terrain::Coast, ResourceKind::Wheat),
    ] {
        let tile = game.board.get_mut(adjacent[index]).unwrap();
        tile.terrain = terrain;
        tile.resource = Some(key);
    }
    assert_eq!(gold(&game), 300);
    let reveal = rules.resources[ResourceKind::Oil]
        .reveal_technology
        .clone()
        .unwrap();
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
    improve(&mut game, adjacent[0], ImprovementKind::Mine);
    improve(&mut game, adjacent[1], ImprovementKind::LumberMill);
    let bath = add_district(&mut game, city, adjacent[2], DistrictKind::Bath);
    assert_eq!(production(&game), 200);
    improve(&mut game, adjacent[3], ImprovementKind::Mine);
    improve(&mut game, adjacent[4], ImprovementKind::LumberMill);
    improve(&mut game, adjacent[5], ImprovementKind::Quarry);
    assert_eq!(production(&game), 500);

    let mine = game.board.get_mut(adjacent[0]).unwrap();
    mine.resource = Some(ResourceKind::Iron);
    assert_eq!(production(&game), 500);
    let reveal = rules.resources[ResourceKind::Iron]
        .reveal_technology
        .clone()
        .unwrap();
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
fn stock_adjacency_cards_target_the_documented_district_families() {
    let rules = Ruleset::stock();
    for (key, expected) in [
        (PolicyKind::Aesthetics, &[DistrictFamily::TheaterSquare][..]),
        (
            PolicyKind::Collectivism,
            &[DistrictFamily::IndustrialZone][..],
        ),
        (PolicyKind::Craftsmen, &[DistrictFamily::IndustrialZone][..]),
        (
            PolicyKind::EconomicUnion,
            &[DistrictFamily::CommercialHub, DistrictFamily::Harbor][..],
        ),
        (
            PolicyKind::FiveYearPlan,
            &[DistrictFamily::Campus, DistrictFamily::IndustrialZone][..],
        ),
        (PolicyKind::NaturalPhilosophy, &[DistrictFamily::Campus][..]),
        (
            PolicyKind::NavalInfrastructure,
            &[DistrictFamily::Harbor][..],
        ),
        (PolicyKind::Scripture, &[DistrictFamily::HolySite][..]),
        (
            PolicyKind::SportsMedia,
            &[DistrictFamily::TheaterSquare][..],
        ),
        (
            PolicyKind::TownCharters,
            &[DistrictFamily::CommercialHub][..],
        ),
    ] {
        let families: Vec<_> = rules.policies[key]
            .modifiers
            .iter()
            .filter_map(|modifier| {
                let recipient::Modifier::District(DistrictModifier::AdjacencyPercent(adjustment)) =
                    modifier
                else {
                    return None;
                };
                assert_eq!(adjustment.value, 100);
                let [DistrictCondition::Family(family)] = adjustment.conditions.as_slice() else {
                    panic!("{key} must target one district family");
                };
                Some(*family)
            })
            .collect();
        assert_eq!(families, expected, "{key}");
        let serialized = serde_json::to_value(&rules.policies[key]).unwrap();
        assert_eq!(
            serialized["modifiers"][0]["District"]["AdjacencyPercent"]["value"],
            100
        );
        let restored: PolicyDef = serde_json::from_value(serialized).unwrap();
        assert_eq!(restored.modifiers, rules.policies[key].modifiers);
    }
}

#[test]
fn policy_modifier_list_round_trips_distinct_recipient_declarations() {
    let policy = PolicyDef {
        modifiers: vec![
            adjacency_adjustment(
                vec![DistrictCondition::Family(DistrictFamily::HolySite)],
                60,
            ),
            recipient::Modifier::Player(recipient::PlayerModifier::RecurringSciencePercent(
                Adjustment {
                    conditions: vec![],
                    value: -25,
                },
            )),
        ],
        ..PolicyDef::default()
    };
    let serialized = serde_json::to_value(&policy).unwrap();
    assert_eq!(
        serialized["modifiers"][1]["Player"]["RecurringSciencePercent"]["value"],
        -25
    );
    let restored: PolicyDef = serde_json::from_value(serialized).unwrap();
    assert_eq!(restored.modifiers, policy.modifiers);
}

#[test]
fn district_family_condition_serializes_a_canonical_base_key() {
    let condition = DistrictCondition::Family(DistrictFamily::HolySite);
    let json = r#"{"Family":"holy_site"}"#;
    assert_eq!(serde_json::to_string(&condition).unwrap(), json);
    assert_eq!(
        serde_json::from_str::<DistrictCondition>(json).unwrap(),
        condition
    );
    assert!(serde_json::from_str::<DistrictCondition>(r#"{"Family":"lavra"}"#).is_err());
}

#[test]
fn scripture_scales_replacement_adjacency_and_leaves_direct_faith_alone() {
    let (mut rules, mut game, city, plot, adjacent) = fixture();
    let lavra = add_district(&mut game, city, plot, DistrictKind::Lavra);
    game.districts
        .get_mut(lavra)
        .unwrap()
        .buildings
        .install(c6_sim::model::BuildingKind::Shrine);
    let def = rules.districts.get_mut(DistrictKind::Lavra).unwrap();
    def.base_yields.faith = 137;
    def.adjacency.faith = 101;
    game.board.get_mut(adjacent[0]).unwrap().terrain = Terrain::Mountain;
    for &id in &adjacent[1..3] {
        game.board.get_mut(id).unwrap().terrain = Terrain::Desert;
    }
    let player = game.players.get_mut(OWNER).unwrap();
    player.pantheon = Some(BeliefId::DesertFolklore);
    player.civics.insert(CivicId::Theology);
    let baseline = query::city_yields(&rules, &game, city);
    assert!(baseline.faith > 301);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .policies
        .insert(PolicyKind::Scripture);

    let expected = Yields {
        faith: 602,
        ..Yields::ZERO
    };
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Lavra),
        expected
    );
    assert_eq!(
        query::city_yields(&rules, &game, city) - baseline,
        Yields {
            faith: 301,
            ..Yields::ZERO
        }
    );

    // All three sources share the Holy Site family and contribute before scaling.
    rules
        .policies
        .get_mut(PolicyKind::Scripture)
        .unwrap()
        .modifiers = vec![adjacency_adjustment(
        vec![DistrictCondition::Family(DistrictFamily::HolySite)],
        33,
    )];
    game.players
        .get_mut(OWNER)
        .unwrap()
        .district_adjacency_modifiers
        .push(Adjustment {
            conditions: vec![
                DistrictCondition::Family(DistrictFamily::HolySite),
                DistrictCondition::City(CityCondition::Owner(PlayerCondition::HasCivic(
                    CivicId::Theology,
                ))),
            ],
            value: 33,
        });
    game.cities
        .get_mut(city)
        .unwrap()
        .district_adjacency_modifiers
        .push(Adjustment {
            conditions: vec![
                DistrictCondition::Family(DistrictFamily::HolySite),
                DistrictCondition::City(CityCondition::City(CityFact::Capital)),
            ],
            value: 34,
        });
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Lavra),
        expected
    );
    assert_eq!(
        query::city_yields(&rules, &game, city).faith - baseline.faith,
        301
    );

    let starting = Yields {
        faith: 301,
        ..Yields::ZERO
    };
    assert_eq!(
        query::starting_district_adjacency(&rules, &game, plot, DistrictKind::Lavra),
        starting
    );
    let without_policy = starting.scale_percent(167);
    game.players.get_mut(OWNER).unwrap().policies.clear();
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Lavra),
        without_policy
    );
    let player = game.players.get_mut(OWNER).unwrap();
    player.policies.insert(PolicyKind::Scripture);
    player.government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 1,
    };
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Lavra),
        without_policy
    );
}

fn adjacency_adjustment(conditions: Vec<DistrictCondition>, value: i32) -> recipient::Modifier {
    recipient::Modifier::District(DistrictModifier::AdjacencyPercent(Adjustment {
        conditions,
        value,
    }))
}

fn family_adjustment(family: DistrictFamily, value: i32) -> DistrictAdjacencyAdjustment {
    Adjustment {
        conditions: vec![DistrictCondition::Family(family)],
        value,
    }
}

#[test]
fn city_and_building_sources_follow_the_installed_district() {
    let (mut rules, mut game, city, plot, adjacent) = fixture();
    // Keep the city comparison exact through its fixed-point yield accumulation.
    rules
        .districts
        .get_mut(DistrictKind::HolySite)
        .unwrap()
        .adjacency
        .faith = 125;
    let holy_site = add_district(&mut game, city, plot, DistrictKind::HolySite);
    game.districts
        .get_mut(holy_site)
        .unwrap()
        .buildings
        .install(c6_sim::model::BuildingKind::Shrine);
    game.board.get_mut(plot).unwrap().terrain = Terrain::Plains;
    game.board.get_mut(adjacent[0]).unwrap().terrain = Terrain::Mountain;
    let other_city = add_city(&mut game, PlotId(66));
    let other_plot = PlotId(68);
    add_district(&mut game, other_city, other_plot, DistrictKind::HolySite);
    let near_other = game.board.neighbors(other_plot)[0];
    game.board.get_mut(near_other).unwrap().terrain = Terrain::Mountain;
    game.board.get_mut(other_plot).unwrap().terrain = Terrain::Plains;
    let base_city = query::city_yields(&rules, &game, city);
    let base_other_city = query::city_yields(&rules, &game, other_city);

    rules
        .policies
        .get_mut(PolicyKind::Scripture)
        .unwrap()
        .modifiers = vec![
        adjacency_adjustment(
            vec![
                DistrictCondition::City(CityCondition::City(CityFact::Capital)),
                DistrictCondition::Terrain(Terrain::Plains),
            ],
            30,
        ),
        // No Family condition: this grant can also apply to hypothetical districts.
        adjacency_adjustment(
            vec![DistrictCondition::City(CityCondition::Owner(
                PlayerCondition::HasCivic(CivicId::Theology),
            ))],
            20,
        ),
    ];
    let player = game.players.get_mut(OWNER).unwrap();
    player.civics.insert(CivicId::Theology);
    player.policies.insert(PolicyKind::Scripture);
    for family in [DistrictFamily::HolySite, DistrictFamily::Campus] {
        game.cities
            .get_mut(city)
            .unwrap()
            .district_adjacency_modifiers
            .push(family_adjustment(family, 40));
        rules
            .buildings
            .get_mut(c6_sim::model::BuildingKind::Shrine)
            .unwrap()
            .district_adjacency_modifiers
            .push(Adjustment {
                conditions: vec![
                    DistrictCondition::Family(family),
                    DistrictCondition::Terrain(Terrain::Plains),
                ],
                value: 10,
            });
    }

    let starting = |game: &Game, site| {
        query::starting_district_adjacency(&rules, game, site, DistrictKind::HolySite)
    };
    let expected = [
        (city, plot, base_city, 200),
        (other_city, other_plot, base_other_city, 120),
    ];
    for (city, plot, base_city, scale) in expected {
        let base = starting(&game, plot);
        assert!(base.faith > 0);
        let current = query::district_adjacency(&rules, &game, plot, DistrictKind::HolySite);
        assert_eq!(current, base.scale_percent(scale));
        assert_eq!(
            query::city_yields(&rules, &game, city).faith - base_city.faith,
            current.faith - base.faith
        );
    }

    game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::HolySite),
        starting(&game, plot).scale_percent(160)
    );

    game.board.get_mut(plot).unwrap().terrain = Terrain::Plains;
    let hypothetical =
        query::starting_district_adjacency(&rules, &game, plot, DistrictKind::Campus);
    assert!(hypothetical.science > 0);
    assert_eq!(
        query::district_adjacency(&rules, &game, plot, DistrictKind::Campus),
        hypothetical.scale_percent(120)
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
        tile.resource = Some(ResourceKind::Fish);
    }
    // Install a conversion on an ordinary card so this test needs no optional game mode.
    rules
        .policies
        .get_mut(PolicyKind::NavalInfrastructure)
        .unwrap()
        .modifiers
        .push(recipient::Modifier::District(
            DistrictModifier::CopyAdjacencyYield {
                family: DistrictFamily::Harbor,
                copy: c6_sim::modifier::DistrictAdjacencyYieldCopy {
                    source: c6_sim::modifier::YieldChannel::Gold,
                    target: c6_sim::modifier::YieldChannel::Science,
                },
            },
        ));
    game.players
        .get_mut(OWNER)
        .unwrap()
        .policies
        .insert(PolicyKind::NavalInfrastructure);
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
        .insert(CivicId::NavalTradition);
    assert_eq!(
        query::starting_district_adjacency(&rules, &game, plot, DistrictKind::Cothon),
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
