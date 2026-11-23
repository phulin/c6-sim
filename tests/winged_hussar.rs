use c6_sim::{
    Command, MovementPoints as Mp, Simulator,
    content::stock_ruleset,
    engine::AttackTarget,
    ids::{PlayerId, PlotId, UnitId},
    model::Unit,
    setup::{GameConfig, new_game},
    tactics, visibility,
};

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);

fn fixture() -> Simulator {
    let mut rules = stock_ruleset();
    // Keep fights below lethal damage, independent of unique strength modifiers.
    rules.units.get_mut("winged_hussar").unwrap().melee = 55;
    rules.units.get_mut("warrior").unwrap().melee = 40;
    for civ in rules.civilizations.values_mut() {
        civ.abilities.clear();
    }
    for leader in rules.leaders.values_mut() {
        leader.abilities.clear();
    }
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible.extend(game.board.ids());
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
    for plot in &mut game.board.plots {
        *plot = Default::default();
    }
    game.board.river_edges.clear();
    game.board.cliff_edges.clear();
    game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    Simulator::new(rules.into(), game).unwrap()
}

fn unit(sim: &mut Simulator, kind: &str, plot: u32, owner: PlayerId) -> UnitId {
    let budget = Mp::from_whole(sim.rules.units[kind].movement);
    let id = sim.game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot: PlotId(plot),
        hp: 100,
        movement: budget,
        movement_start: Some(budget),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn offers_attack(sim: &Simulator, attacker: UnitId, defender: UnitId) -> bool {
    let command = attack(attacker, defender);
    sim.player_view()
        .unwrap()
        .attack_options(attacker)
        .iter()
        .any(|family| family.choices.contains(&command))
}

fn battle() -> (Simulator, UnitId, UnitId) {
    let mut sim = fixture();
    let a = unit(&mut sim, "winged_hussar", 50, ACTOR);
    let target_plot = sim.game.board.neighbors(PlotId(50))[0];
    let d = unit(&mut sim, "warrior", target_plot.0, RIVAL);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, a, d)
}
fn attack(a: UnitId, d: UnitId) -> Command {
    Command::Attack {
        mode: c6_sim::engine::AttackMode::Melee,
        attacker: a,
        target: AttackTarget::Unit(d),
    }
}
fn destinations(sim: &Simulator, a: UnitId, d: UnitId) -> Vec<PlotId> {
    let from = sim.game.units.get(a).unwrap().plot;
    sim.game
        .board
        .neighbors(sim.game.units.get(d).unwrap().plot)
        .into_iter()
        .filter(|to| sim.game.board.distance(from, *to).unwrap() > 1)
        .collect()
}
fn block(sim: &mut Simulator, a: UnitId, d: UnitId) {
    for to in destinations(sim, a, d) {
        sim.game.board.get_mut(to).unwrap().terrain = c6_sim::model::Terrain::Mountain;
    }
}
#[test]
fn retreat_advances_preserves_damage_draws_and_snapshot_continuity() {
    let (mut sim, a, d) = battle();
    let original = sim.game.units.get(d).unwrap().plot;
    let expected = *destinations(&sim, a, d).iter().min().unwrap();
    sim.game.units.get_mut(d).unwrap().standing_order = c6_sim::model::StandingOrder::Sleep;
    // Sleep is cleared on forced retreat; fortification clear follows the same
    // shared move_escort transition and is checked separately below.
    let before = sim.snapshot_json().unwrap();
    assert!(offers_attack(&sim, a, d));
    assert!(sim.validate(ACTOR, &attack(a, d)).is_ok());
    assert_eq!(before, sim.snapshot_json().unwrap());
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    sim.execute(ACTOR, attack(a, d)).unwrap();
    restored.execute(ACTOR, attack(a, d)).unwrap();
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(sim.game.units.get(d).unwrap().plot, expected);
    assert!(sim.game.units.get(d).unwrap().needs_orders());
    assert!(!sim.game.units.get(d).unwrap().fortified);
    assert_eq!(sim.game.units.get(d).unwrap().fortified_turns, 0);
    assert_eq!(sim.game.units.get(a).unwrap().plot, original);
    assert_eq!(sim.game.units.get(a).unwrap().attacks_remaining, 0);
    let mut normal = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    std::sync::Arc::make_mut(&mut normal.rules)
        .units
        .get_mut("winged_hussar")
        .unwrap()
        .knockback = false;
    normal.execute(ACTOR, attack(a, d)).unwrap();
    assert_eq!(normal.game.rng, sim.game.rng);
    assert_eq!(
        normal.game.units.get(d).unwrap().hp,
        sim.game.units.get(d).unwrap().hp
    );
    assert_eq!(
        normal.game.units.get(a).unwrap().hp,
        sim.game.units.get(a).unwrap().hp
    );
    assert_eq!(
        normal.game.units.get(a).unwrap().movement,
        sim.game.units.get(a).unwrap().movement
    );
}
#[test]
fn blocked_extra_damage_and_bonus_kill_use_one_defeat() {
    let (mut sim, a, d) = battle();
    block(&mut sim, a, d);
    let mut normal = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    std::sync::Arc::make_mut(&mut normal.rules)
        .units
        .get_mut("winged_hussar")
        .unwrap()
        .knockback = false;
    normal.execute(ACTOR, attack(a, d)).unwrap();
    let damage = 100 - normal.game.units.get(d).unwrap().hp;
    let mut lethal = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    lethal.game.units.get_mut(d).unwrap().hp = damage + 1;
    sim.execute(ACTOR, attack(a, d)).unwrap();
    assert_eq!(
        sim.game.units.get(d).unwrap().hp,
        100 - damage - (damage + 1) / 2
    );
    assert_eq!(sim.game.rng, normal.game.rng);
    let plot = lethal.game.units.get(d).unwrap().plot;
    lethal.execute(ACTOR, attack(a, d)).unwrap();
    assert!(!lethal.game.units.contains(d));
    assert_eq!(lethal.game.units.get(a).unwrap().plot, plot);
    let kills = &lethal.game.systems.research_boosts.players[&ACTOR].kills_by_unit;
    assert_eq!(kills.get("winged_hussar"), Some(&1));
}
#[test]
fn no_push_on_lesser_damage_or_either_initial_death() {
    for (attacker_hp, defender_hp, strong_defender) in
        [(1, 100, false), (100, 1, false), (100, 100, true)]
    {
        let (mut sim, a, d) = battle();
        let original = sim.game.units.get(d).unwrap().plot;
        sim.game.units.get_mut(a).unwrap().hp = attacker_hp;
        sim.game.units.get_mut(d).unwrap().hp = defender_hp;
        if strong_defender {
            std::sync::Arc::make_mut(&mut sim.rules)
                .units
                .get_mut("warrior")
                .unwrap()
                .melee = 70;
        }
        sim.execute(ACTOR, attack(a, d)).unwrap();
        if let Some(unit) = sim.game.units.get(d) {
            assert_eq!(unit.plot, original);
        }
    }
}
#[test]
fn terrain_water_occupancy_and_borders_exclude_destinations() {
    for reason in 0..4 {
        let (mut sim, a, d) = battle();
        let original = sim.game.units.get(d).unwrap().plot;
        sim.game
            .players
            .get_mut(PlayerId(2))
            .unwrap()
            .civics
            .insert("early_empire".into());
        for to in destinations(&sim, a, d) {
            match reason {
                0 => sim.game.board.get_mut(to).unwrap().terrain = c6_sim::model::Terrain::Mountain,
                1 => sim.game.board.get_mut(to).unwrap().terrain = c6_sim::model::Terrain::Ocean,
                2 => {
                    unit(&mut sim, "warrior", to.0, RIVAL);
                }
                _ => {
                    sim.game.board.get_mut(to).unwrap().owner = Some(PlayerId(2));
                }
            }
        }
        sim.execute(ACTOR, attack(a, d)).unwrap();
        assert_eq!(sim.game.units.get(d).unwrap().plot, original);
    }
}
#[test]
fn custom_definition_uses_capability_and_hidden_blockers_do_not_leak_attack_choices() {
    let (mut sim, a, d) = battle();
    let mut custom = sim.rules.units["winged_hussar"].clone();
    custom.name = "Custom charger".into();
    custom.sight = 1;
    std::sync::Arc::make_mut(&mut sim.rules)
        .units
        .insert("custom_charger".into(), custom);
    sim.game.units.get_mut(a).unwrap().kind = "custom_charger".into();
    let original = sim.game.units.get(d).unwrap().plot;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(offers_attack(&sim, a, d));
    let retreat_plots = destinations(&sim, a, d);
    assert!(!retreat_plots.is_empty());
    for &to in &retreat_plots {
        unit(&mut sim, "warrior", to.0, RIVAL);
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let snapshot = sim.snapshot_json().unwrap();
    let view = sim.player_view().unwrap();
    assert!(retreat_plots.iter().all(|&to| !view.is_visible(to)));
    assert!(offers_attack(&sim, a, d));
    assert_eq!(snapshot, sim.snapshot_json().unwrap());
    sim.execute(ACTOR, attack(a, d)).unwrap();
    assert_eq!(sim.game.units.get(d).unwrap().plot, original);
}
#[test]
fn retreat_detaches_defender_and_advance_detaches_attacker_then_captures_civilian() {
    let (mut sim, a, d) = battle();
    let ap = sim.game.units.get(a).unwrap().plot;
    let dp = sim.game.units.get(d).unwrap().plot;
    let own = unit(&mut sim, "builder", ap.0, ACTOR);
    let enemy = unit(&mut sim, "builder", dp.0, RIVAL);
    for (military, civilian, actor) in [(a, own, ACTOR), (d, enemy, RIVAL)] {
        let c = tactics::Command::LinkEscort { military, civilian };
        assert!(tactics::validate(&sim.rules, &sim.game, actor, &c).is_ok());
        tactics::apply(&sim.rules, &mut sim.game, actor, c);
    }
    sim.execute(ACTOR, attack(a, d)).unwrap();
    assert_eq!(sim.game.units.get(own).unwrap().plot, ap);
    assert!(!sim.game.units.contains(enemy));
    let (replacement, _) = sim
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == ACTOR && unit.kind == "builder" && unit.plot == dp)
        .unwrap();
    for id in [a, d, own, enemy, replacement] {
        assert_eq!(tactics::escort(&sim.game, id), None);
    }
}

#[test]
fn equal_damage_does_not_trigger_knockback() {
    let (mut sim, a, d) = battle();
    std::sync::Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("winged_hussar")
        .unwrap()
        .melee = 40;
    let seed = (0..1000)
        .find(|seed| {
            let mut rng = c6_sim::rng::Rng::new(*seed);
            rng.below(12) == rng.below(12)
        })
        .unwrap();
    sim.game.rng.gameplay = c6_sim::rng::Rng::new(seed);
    let ap = sim.game.units.get(a).unwrap().plot;
    let dp = sim.game.units.get(d).unwrap().plot;
    sim.execute(ACTOR, attack(a, d)).unwrap();
    assert_eq!(
        sim.game.units.get(a).unwrap().hp,
        sim.game.units.get(d).unwrap().hp
    );
    assert_eq!(sim.game.units.get(a).unwrap().plot, ap);
    assert_eq!(sim.game.units.get(d).unwrap().plot, dp);
}
#[test]
fn city_center_and_encampment_protect_defenders() {
    for district in [None, Some("encampment"), Some("ikanda"), Some("thanh")] {
        let (mut sim, a, d) = battle();
        let dp = sim.game.units.get(d).unwrap().plot;
        let city = sim.game.cities.insert(c6_sim::model::City {
            owner: RIVAL,
            founder: RIVAL,
            plot: dp,
            hp: 200,
            population: 1,
            territory: [dp].into(),
            ..Default::default()
        });
        sim.game.players.get_mut(RIVAL).unwrap().cities.push(city);
        let site = if let Some(kind) = district {
            let id = sim.game.districts.insert(c6_sim::model::District {
                city,
                plot: dp,
                kind: kind.into(),
                ..Default::default()
            });
            sim.game.board.get_mut(dp).unwrap().district = Some(id);
            sim.game.cities.get_mut(city).unwrap().districts.push(id);
            c6_sim::fortifications::initialize_district(&sim.rules, &mut sim.game, id);
            c6_sim::fortifications::FortifiedSiteId::District(id)
        } else {
            sim.game.board.get_mut(dp).unwrap().city = Some(city);
            c6_sim::fortifications::FortifiedSiteId::City(city)
        };
        assert!(sim.validate(ACTOR, &attack(a, d)).is_err());
        // Defeated sites allow direct attacks but still exclude knockback.
        c6_sim::fortifications::set_inner(&mut sim.game, site, 0);
        assert!(sim.validate(ACTOR, &attack(a, d)).is_ok());
        sim.execute(ACTOR, attack(a, d)).unwrap();
        assert_eq!(sim.game.units.get(d).unwrap().plot, dp);
    }
}
#[test]
fn wrapped_edge_retreat_and_embarkation_are_legal() {
    let mut sim = fixture();
    assert!(sim.game.board.wrap_x);
    let a = unit(&mut sim, "winged_hussar", 0, ACTOR);
    let dp = sim
        .game
        .board
        .neighbors(PlotId(0))
        .into_iter()
        .find(|p| p.0 > 1)
        .unwrap();
    let d = unit(&mut sim, "warrior", dp.0, RIVAL);
    sim.game
        .players
        .get_mut(RIVAL)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    let dest = *destinations(&sim, a, d).iter().min().unwrap();
    for to in destinations(&sim, a, d) {
        sim.game.board.get_mut(to).unwrap().terrain = if to == dest {
            c6_sim::model::Terrain::Coast
        } else {
            c6_sim::model::Terrain::Mountain
        };
    }
    sim.execute(ACTOR, attack(a, d)).unwrap();
    assert_eq!(sim.game.units.get(d).unwrap().plot, dest);
    assert!(sim.game.units.get(d).unwrap().embarked);
}

#[test]
fn ranged_method_never_triggers_installed_knockback() {
    let (mut sim, a, d) = battle();
    let def = std::sync::Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("winged_hussar")
        .unwrap();
    def.ranged = 55;
    def.attack_modes = vec![c6_sim::engine::AttackMode::Ranged];
    def.range = 2;
    let dp = sim.game.units.get(d).unwrap().plot;
    let ap = sim.game.units.get(a).unwrap().plot;
    sim.execute(
        ACTOR,
        Command::Attack {
            attacker: a,
            target: AttackTarget::Unit(d),
            mode: c6_sim::engine::AttackMode::Ranged,
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(d).unwrap().plot, dp);
    assert_eq!(sim.game.units.get(a).unwrap().plot, ap);
}

#[test]
fn advancing_attacker_keeps_legal_companion_for_retreat_and_ordinary_melee_kill() {
    for ordinary_kill in [false, true] {
        for exhausted in [false, true] {
            let (mut sim, a, d) = battle();
            let ap = sim.game.units.get(a).unwrap().plot;
            let dp = sim.game.units.get(d).unwrap().plot;
            let companion = unit(&mut sim, "builder", ap.0, ACTOR);
            let link = tactics::Command::LinkEscort {
                military: a,
                civilian: companion,
            };
            assert!(tactics::validate(&sim.rules, &sim.game, ACTOR, &link).is_ok());
            tactics::apply(&sim.rules, &mut sim.game, ACTOR, link);
            if ordinary_kill {
                std::sync::Arc::make_mut(&mut sim.rules)
                    .units
                    .get_mut("winged_hussar")
                    .unwrap()
                    .knockback = false;
                sim.game.units.get_mut(d).unwrap().hp = 1;
            }
            if exhausted {
                sim.game.units.get_mut(companion).unwrap().movement = Mp::ZERO;
            }
            let budget = sim.game.units.get(companion).unwrap().movement;
            // Grassland entry costs one point, including for an automatic advance.
            sim.execute(ACTOR, attack(a, d)).unwrap();
            assert_eq!(sim.game.units.get(a).unwrap().plot, dp);
            assert_eq!(sim.game.units.get(companion).unwrap().plot, dp);
            assert_eq!(
                tactics::reciprocal_escort(&sim.rules, &sim.game, a),
                Some(companion)
            );
            assert_eq!(
                sim.game.units.get(companion).unwrap().movement,
                budget.spend(Mp::ONE)
            );
            assert_eq!(sim.game.units.get(a).unwrap().attacks_remaining, 0);
            let snapshot = sim.snapshot_json().unwrap();
            Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        }
    }
}

#[test]
fn forced_retreat_clears_fortification_and_sleep() {
    let (mut sim, a, d) = battle();
    // Offset the defense bonus so the fortified defender still retreats.
    std::sync::Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("winged_hussar")
        .unwrap()
        .melee = 65;
    let unit = sim.game.units.get_mut(d).unwrap();
    unit.fortified = true;
    unit.fortified_turns = 2;
    unit.standing_order = c6_sim::model::StandingOrder::Sleep;
    let before = unit.plot;
    sim.execute(ACTOR, attack(a, d)).unwrap();
    let unit = sim.game.units.get(d).unwrap();
    assert_ne!(unit.plot, before);
    assert!(!unit.fortified);
    assert_eq!(unit.fortified_turns, 0);
    assert!(unit.needs_orders());
}
