use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    Simulator,
    engine::Command,
    model::Era,
    query,
    research::{
        self,
        ResearchKind::{self, Technology},
        layout::{self, RandomCostNode},
    },
    rng::Rng,
    rules::{ResearchDef, Ruleset},
    setup::{GameConfig, new_game},
};
use std::{collections::BTreeSet, sync::Arc};

fn game(rules: &Ruleset, seed: u64) -> c6_sim::model::Game {
    new_game(
        rules,
        GameConfig {
            seed,
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            city_state_pool: Some(Vec::new()),
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap()
}
fn sim(seed: u64) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    Simulator::new(rules.clone(), game(&rules, seed)).unwrap()
}

#[test]
fn seed_changes_shape_edges_and_costs_while_preserving_public_constraints() {
    let rules = Ruleset::stock();
    let mut shapes = BTreeSet::new();
    let mut graphs = BTreeSet::new();
    let mut empty_cost_groups = BTreeSet::new();
    for seed in 0..512 {
        let mut rng = Rng::stock_gameplay(seed);
        let generated = layout::generate(&rules, &mut rng).unwrap();
        let mut replay = Rng::stock_gameplay(seed);
        assert_eq!(generated, layout::generate(&rules, &mut replay).unwrap());
        assert_eq!(rng, replay);
        for kind in ResearchKind::ALL {
            let nodes = generated.track(kind);
            let config = rules.future_layout.track(kind).unwrap();
            assert_eq!(nodes.len(), config.members.len() + config.terminals.len());
            let mut shape: Vec<_> = nodes
                .values()
                .map(|n| (n.layer, n.prerequisites.len()))
                .collect();
            shape.sort();
            shapes.insert((kind.is_civic(), shape));
            for &cost in &config.members[0].cost_groups {
                if nodes.values().all(|node| node.cost != cost) {
                    empty_cost_groups.insert((kind.is_civic(), cost));
                }
            }
            for (key, node) in nodes {
                assert!(!node.prerequisites.is_empty());
                assert!(node.prerequisites.windows(2).all(|p| p[0] < p[1]));
                for p in &node.prerequisites {
                    assert!(kind.definitions(&rules).contains_key(p));
                    if let Some(parent) = nodes.get(p) {
                        assert!(parent.layer < node.layer);
                    } else {
                        assert!(config.entry_prerequisites.contains(p));
                    }
                }
                if let Some(member) = config.members.iter().find(|member| &member.key == key) {
                    assert!(node.layer <= 1);
                    assert!(member.cost_groups.contains(&node.cost));
                }
            }
        }
        assert_eq!(
            generated.technologies[&ResearchKey::Technology(TechnologyId::FutureTech)]
                .prerequisites,
            [ResearchKey::Technology(TechnologyId::OffworldMission)]
        );
        assert_eq!(
            generated.technologies[&ResearchKey::Technology(TechnologyId::OffworldMission)].cost,
            250000
        );
        assert_eq!(
            generated.technologies[&ResearchKey::Technology(TechnologyId::FutureTech)].cost,
            260000
        );
        assert_eq!(
            generated.civics[&ResearchKey::Civic(CivicId::FutureCivic)].cost,
            350000
        );
        graphs.insert(serde_json::to_string(&generated).unwrap());
    }
    assert!(graphs.len() > 50);
    assert_eq!(
        empty_cost_groups,
        BTreeSet::from([
            (false, 220_000),
            (false, 230_000),
            (true, 320_000),
            (true, 330_000)
        ])
    );
    // Shape variation proves this isn't merely renaming vertices in a fixed graph.
    assert!(shapes.len() > 12);
}

#[test]
fn revealed_graph_controls_legal_selection_boost_cost_completion_and_repeats() {
    let mut sim = sim(9);
    let actor = sim.game.active_player;
    sim.game.world.era = Era::Future;
    for kind in ResearchKind::ALL {
        let mut nodes: Vec<_> = sim
            .game
            .research_layout
            .track(kind)
            .iter()
            .map(|(k, n)| (k.clone(), n.clone()))
            .collect();
        nodes.sort_by_key(|(k, n)| (n.layer, k.clone()));
        for (key, node) in nodes {
            assert_eq!(
                kind.available(
                    &sim.rules,
                    &sim.game,
                    sim.game.players.get(actor).unwrap(),
                    &key
                ),
                node.prerequisites
                    .iter()
                    .all(|p| kind.completed(sim.game.players.get(actor).unwrap(), p))
            );
            for p in &node.prerequisites {
                c6_sim::engine::grant_research(
                    &sim.rules,
                    &mut sim.game,
                    actor,
                    p,
                    kind.is_civic(),
                )
                .unwrap();
            }
            assert!(query::can_research(
                &sim.rules,
                &sim.game,
                actor,
                &key,
                kind.is_civic()
            ));
            assert_eq!(
                query::research_cost(&sim.rules, &sim.game, actor, &key, kind.is_civic()),
                Some(node.cost)
            );
            if !kind.is_civic() && key != ResearchKey::Technology(TechnologyId::FutureTech) {
                assert!(
                    research::grant_boost(&sim.rules, &mut sim.game, actor, &key, kind).unwrap()
                );
                let rounded_remainder = match (key, node.cost) {
                    (ResearchKey::Technology(TechnologyId::OffworldMission), 250_000) => 150_400,
                    (_, 220_000) => 132_400,
                    (_, 230_000) => 138_400,
                    (_, cost) => panic!("unexpected Future Era technology cost for {key}: {cost}"),
                };
                assert_eq!(
                    query::research_cost(&sim.rules, &sim.game, actor, &key, false),
                    Some(rounded_remainder),
                    "{key}"
                );
            }
            let remaining =
                research::remaining_cost(&sim.rules, &sim.game, actor, kind, &key).unwrap();
            let command = if kind.is_civic() {
                Command::ChooseCivic {
                    civic: key.civic().unwrap(),
                }
            } else {
                Command::ChooseResearch {
                    technology: key.technology().unwrap(),
                }
            };
            sim.execute(actor, command).unwrap();
            research::credit_income(&sim.rules, &mut sim.game, actor, kind, remaining).unwrap();
            let player = sim.game.players.get(actor).unwrap();
            assert!(kind.completed(player, &key));
            assert!(kind.track(player).selected.is_none());
        }
        research::select(
            &sim.rules,
            &mut sim.game,
            actor,
            kind,
            *kind.repeatable_key(),
        )
        .unwrap();
        let price =
            research::full_cost(&sim.rules, &sim.game, kind, kind.repeatable_key()).unwrap();
        research::credit_income(&sim.rules, &mut sim.game, actor, kind, price).unwrap();
        assert_eq!(
            kind.repeatable_completions(sim.game.players.get(actor).unwrap()),
            2
        );
    }
}

#[test]
fn future_research_facts_stay_hidden_until_discovery_or_boost_without_rng() {
    let mut sim = sim(81);
    let actor = sim.game.active_player;
    let rng = sim.game.rng.clone();
    let view = sim.player_view().unwrap();
    for (kind, nodes) in [
        (Technology, &sim.game.research_layout.technologies),
        (ResearchKind::Civic, &sim.game.research_layout.civics),
    ] {
        for key in nodes.keys() {
            assert!(
                view.future_research_node(kind, key).is_none(),
                "{kind:?} {key}"
            );
        }
    }
    assert!(
        view.future_research_node(Technology, &ResearchKey::Technology(TechnologyId::Pottery))
            .is_none()
    );
    assert!(
        view.future_research_node(Technology, &ResearchKey::Civic(CivicId::CodeOfLaws))
            .is_none()
    );
    assert_eq!(sim.game.rng, rng);
    assert_eq!(
        query::research_cost(
            &sim.rules,
            &sim.game,
            actor,
            &ResearchKey::Technology(TechnologyId::SmartMaterials),
            false
        ),
        None
    );

    let (key, node) = sim
        .game
        .research_layout
        .technologies
        .iter()
        .find(|(_, n)| n.layer == 1)
        .map(|(k, n)| (k.clone(), n.clone()))
        .unwrap();
    research::grant_boost(&sim.rules, &mut sim.game, actor, &key, Technology).unwrap();
    let fact = sim
        .player_view()
        .unwrap()
        .future_research_node(Technology, &key)
        .unwrap();
    assert_eq!(fact.layer, node.layer);
    assert_eq!(fact.base_cost, node.cost);
    assert!(fact.prerequisites.is_empty());
    assert_eq!(fact.hidden_prerequisites, node.prerequisites.len());
    assert!(!fact.available);
    let select = Command::ChooseResearch {
        technology: key.technology().unwrap(),
    };
    assert!(
        !sim.player_view()
            .unwrap()
            .research_options(Technology)
            .contains(&select)
    );
    for p in node.prerequisites {
        c6_sim::engine::grant_research(&sim.rules, &mut sim.game, actor, &p, false).unwrap();
    }
    let view = sim.player_view().unwrap();
    assert!(
        view.future_research_node(Technology, &key)
            .unwrap()
            .available
    );
    assert!(
        sim.player_view()
            .unwrap()
            .research_options(Technology)
            .contains(&select)
    );
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn persisted_graph_and_rng_continue_without_regeneration_and_reject_corruption() {
    let mut sim = sim(124);
    let actor = sim.game.active_player;
    sim.game.world.era = Era::Future;
    let (key, node) = sim
        .game
        .research_layout
        .technologies
        .iter()
        .find(|(_, n)| n.layer == 0)
        .map(|(k, n)| (k.clone(), n.clone()))
        .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(node.prerequisites.iter().filter_map(|key| key.technology()));
    research::select(&sim.rules, &mut sim.game, actor, Technology, key.clone()).unwrap();
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 1234).unwrap();
    let json = sim.snapshot_json().unwrap();
    let mut loaded = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    assert_eq!(loaded.game.research_layout, sim.game.research_layout);
    assert_eq!(loaded.game.rng, sim.game.rng);
    for run in [&mut sim, &mut loaded] {
        research::credit_income(
            &run.rules,
            &mut run.game,
            actor,
            Technology,
            node.cost - 1234,
        )
        .unwrap();
    }
    assert_eq!(
        loaded.snapshot_json().unwrap(),
        sim.snapshot_json().unwrap()
    );
    let mut bad: serde_json::Value = serde_json::from_str(&json).unwrap();
    bad["game"]["research_layout"]["technologies"][key.as_str()]["prerequisites"] =
        serde_json::json!([key]);
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &bad.to_string()).is_err());
    bad["game"]
        .as_object_mut()
        .unwrap()
        .remove("research_layout");
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &bad.to_string()).is_err());
}

#[test]
fn explicit_custom_membership_removals_and_static_profiles_remain_authoritative() {
    let mut rules = Ruleset::stock();
    rules.technologies.insert(
        ResearchKey::Technology(TechnologyId::StealthTechnology),
        ResearchDef {
            name: "Custom".into(),
            era: Era::Future,
            cost: 98765,
            prerequisites: vec![ResearchKey::Technology(TechnologyId::Mining)],
            boost_description: String::new(),
        },
    );
    let mut g = game(&rules, 12);
    let actor = g.active_player;
    g.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Mining);
    assert!(query::can_research(
        &rules,
        &g,
        actor,
        &ResearchKey::Technology(TechnologyId::StealthTechnology),
        false
    ));
    assert_eq!(
        layout::resolve(
            &rules,
            &g,
            Technology,
            &ResearchKey::Technology(TechnologyId::StealthTechnology)
        )
        .unwrap()
        .cost,
        98765
    );
    rules
        .future_layout
        .technologies
        .as_mut()
        .unwrap()
        .members
        .push(RandomCostNode {
            key: ResearchKey::Technology(TechnologyId::StealthTechnology),
            cost_groups: vec![230_000],
        });
    rules
        .technologies
        .remove(&ResearchKey::Technology(TechnologyId::Seasteads));
    g.research_layout = layout::generate(&rules, &mut g.rng.gameplay).unwrap();
    layout::validate(&rules, &g).unwrap();
    assert!(
        g.research_layout
            .technologies
            .contains_key(&ResearchKey::Technology(TechnologyId::StealthTechnology))
    );
    assert!(
        !g.research_layout
            .technologies
            .contains_key(&ResearchKey::Technology(TechnologyId::Seasteads))
    );
    let saved_rules = rules.clone();
    for key in rules
        .future_layout
        .technologies
        .as_ref()
        .unwrap()
        .members
        .clone()
    {
        rules.technologies.remove(&key.key);
    }
    rules
        .technologies
        .remove(&ResearchKey::Technology(TechnologyId::OffworldMission));
    g.research_layout = layout::generate(&rules, &mut g.rng.gameplay).unwrap();
    layout::validate(&rules, &g).unwrap();
    assert_eq!(g.research_layout.technologies.len(), 1);
    assert!(
        g.research_layout.technologies[&ResearchKey::Technology(TechnologyId::FutureTech)]
            .prerequisites
            .iter()
            .all(|p| rules
                .future_layout
                .technologies
                .as_ref()
                .unwrap()
                .entry_prerequisites
                .contains(p))
    );
    rules = saved_rules;
    rules.future_layout = Default::default();
    g.research_layout = layout::generate(&rules, &mut g.rng.gameplay).unwrap();
    assert!(g.research_layout.technologies.is_empty());
    assert_eq!(
        layout::resolve(
            &rules,
            &g,
            Technology,
            &ResearchKey::Technology(TechnologyId::StealthTechnology)
        )
        .unwrap()
        .prerequisites,
        [ResearchKey::Technology(TechnologyId::Mining)]
    );
    assert!(Technology.available(
        &rules,
        &g,
        g.players.get(actor).unwrap(),
        &ResearchKey::Technology(TechnologyId::StealthTechnology)
    ));
    assert_eq!(
        layout::resolve(
            &rules,
            &g,
            Technology,
            &ResearchKey::Technology(TechnologyId::Writing)
        )
        .unwrap()
        .prerequisites,
        rules.technologies[&ResearchKey::Technology(TechnologyId::Writing)].prerequisites
    );
}

#[test]
fn setup_layout_does_not_change_geography_starts_or_map_policy_streams() {
    const ANCIENT_OPENING_POOL_SIZES: [u32; 9] = [3, 3, 3, 3, 6, 3, 4, 4, 5];
    let rules = Ruleset::stock();
    let generated = game(&rules, 403);
    let mut static_rules = rules.clone();
    static_rules.future_layout = Default::default();
    let static_game = game(&static_rules, 403);
    assert_eq!(
        serde_json::to_string(&generated.board).unwrap(),
        serde_json::to_string(&static_game.board).unwrap()
    );
    assert_eq!(
        serde_json::to_string(&generated.units).unwrap(),
        serde_json::to_string(&static_game.units).unwrap()
    );
    assert_eq!(generated.rng.map, static_game.rng.map);
    assert_eq!(generated.rng.policy, static_game.rng.policy);
    let mut expected = Rng::stock_gameplay(403);
    assert_eq!(
        layout::generate(&rules, &mut expected).unwrap(),
        generated.research_layout
    );
    let mut static_expected = Rng::stock_gameplay(403);
    // Both majors and both hidden factions initialize 64 targets twice.
    for _ in 0..4 * 128 {
        static_expected.below(100).unwrap();
        expected.below(100).unwrap();
    }
    for (generated_ticket, static_ticket) in [(10, 10), (19, 4)] {
        assert_eq!(expected.below(20), Some(generated_ticket));
        assert_eq!(static_expected.below(20), Some(static_ticket));
    }
    for size in ANCIENT_OPENING_POOL_SIZES {
        static_expected.below(size).unwrap();
        expected.below(size).unwrap();
    }
    for (game, rng) in [
        (&generated, &mut expected),
        (&static_game, &mut static_expected),
    ] {
        let named_volcanoes = game
            .systems
            .environment
            .volcano_sites
            .iter()
            .flatten()
            .filter(|site| site.name_ordinal.is_some())
            .count();
        for _ in 0..game.systems.geography.river_names.len() + named_volcanoes {
            rng.next_u64();
        }
    }
    assert_eq!(static_expected, static_game.rng.gameplay);
    assert_eq!(expected, generated.rng.gameplay);
}

#[test]
fn invalid_custom_configuration_is_rejected_without_consuming_rng() {
    let mut rules = Ruleset::stock();
    let mut rng = Rng::new(44);
    let before = rng.clone();
    rules
        .future_layout
        .technologies
        .as_mut()
        .unwrap()
        .terminals
        .push(ResearchKey::Technology(TechnologyId::FutureTech));
    assert!(layout::generate(&rules, &mut rng).is_err());
    assert_eq!(rng, before);
    rules
        .future_layout
        .technologies
        .as_mut()
        .unwrap()
        .terminals
        .pop();
    rules.technologies.remove(&TechnologyId::Pottery.into());
    rules
        .future_layout
        .technologies
        .as_mut()
        .unwrap()
        .entry_prerequisites
        .push(ResearchKey::Technology(TechnologyId::Pottery));
    assert!(layout::generate(&rules, &mut rng).is_err());
    assert_eq!(rng, before);
}
