use c6_sim::{
    content::stock_ruleset,
    diplomacy::{self, CityState, CityStateCategory, CityStateIdentity, SuzerainAbility},
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    rules::{ImprovementDef, Ruleset},
    setup::{GameConfig, new_game},
    tactics,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.board.cliff_edges.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.known_cliff_edges.clear();
        p.visible
            .extend((0..game.board.plots.len()).map(|i| PlotId(i as u32)));
    }
    for p in &mut game.board.plots {
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.original_vegetation = OriginalVegetation::Absent;
        p.hills = false;
        p.owner = None;
        p.improvement = None;
    }
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (rules, game)
}
fn unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        charges: 3,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn improvement(game: &mut Game, plot: PlotId, kind: &str) {
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: kind.into(),
        pillaged: false,
    });
}

#[test]
fn entering_and_acting_grants_derived_bonus_without_orders_or_waiting() {
    let (rules, mut game) = fixture();
    let from = PlotId(0);
    let to = game.board.neighbors(from)[0];
    let id = unit(&mut game, PlayerId(0), "warrior", from);
    improvement(&mut game, to, "alcazar");
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    assert_eq!(tactics::fortification_bonus(&sim.rules, &sim.game, id), 0);
    let rng = sim.game.rng.clone();
    sim.execute(PlayerId(0), Command::MoveUnit { unit: id, to })
        .unwrap();
    assert_eq!(tactics::fortification_bonus(&sim.rules, &sim.game, id), 6);
    assert_eq!(diplomacy::special_improvement_defense(&sim.game, to), 4);
    assert_eq!(tactics::fort_defense_bonus(&sim.game, to), 0);
    let u = sim.game.units.get(id).unwrap();
    assert_eq!(u.activity, UnitActivity::Active);
    assert!(!u.fortified);
    assert_eq!(u.fortified_turns, 0);
    assert_eq!(u.standing_order, StandingOrder::None);
    assert_eq!(sim.game.rng, rng);
    sim.game.units.get_mut(id).unwrap().activity = UnitActivity::Attacked;
    assert_eq!(tactics::fortification_bonus(&sim.rules, &sim.game, id), 6);
    sim.execute(PlayerId(0), Command::MoveUnit { unit: id, to: from })
        .unwrap();
    assert_eq!(tactics::fortification_bonus(&sim.rules, &sim.game, id), 0);
}

#[test]
fn pillage_repair_and_manual_fortification_do_not_stack() {
    let (rules, mut game) = fixture();
    let plot = PlotId(0);
    game.board.get_mut(plot).unwrap().owner = Some(PlayerId(0));
    let id = unit(&mut game, PlayerId(0), "warrior", plot);
    let builder = unit(&mut game, PlayerId(0), "builder", plot);
    improvement(&mut game, plot, "alcazar");
    for turns in [0, 1, 2, 10] {
        let u = game.units.get_mut(id).unwrap();
        u.fortified = true;
        u.fortified_turns = turns;
        u.standing_order = StandingOrder::Fortify;
        assert_eq!(tactics::fortification_bonus(&rules, &game, id), 6);
    }
    game.units.get_mut(id).unwrap().fortified = false;
    game.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(tactics::fortification_bonus(&rules, &game, id), 6);
    game.units.get_mut(id).unwrap().fortified_turns = 0;
    assert_eq!(tactics::fortification_bonus(&rules, &game, id), 0);
    assert_eq!(diplomacy::special_improvement_defense(&game, plot), 0);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.execute(PlayerId(0), Command::RepairTile { builder })
        .unwrap();
    assert_eq!(tactics::fortification_bonus(&sim.rules, &sim.game, id), 6);
    assert_eq!(diplomacy::special_improvement_defense(&sim.game, plot), 4);
}

#[test]
fn losing_suzerainty_and_changing_tile_owner_preserve_occupant_benefit() {
    let (rules, mut game) = fixture();
    let cs = game.players.insert(Player {
        alive: true,
        kind: PlayerKind::CityState,
        ..Default::default()
    });
    game.systems.diplomacy.city_states.insert(
        cs,
        CityState {
            identity: CityStateIdentity::Other("granada".into()),
            category: CityStateCategory::Cultural,
            quests: Default::default(),
        },
    );
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .envoys
        .insert(cs, 3);
    assert!(diplomacy::has_suzerain_ability(
        &game,
        PlayerId(0),
        SuzerainAbility::Granada
    ));
    let id = unit(&mut game, PlayerId(0), "warrior", PlotId(0));
    improvement(&mut game, PlotId(0), "alcazar");
    assert_eq!(tactics::fortification_bonus(&rules, &game, id), 6);
    game.players.get_mut(PlayerId(0)).unwrap().envoys.clear();
    assert!(!diplomacy::has_suzerain_ability(
        &game,
        PlayerId(0),
        SuzerainAbility::Granada
    ));
    for owner in [None, Some(PlayerId(0)), Some(PlayerId(1)), Some(cs)] {
        game.board.get_mut(PlotId(0)).unwrap().owner = owner;
        assert_eq!(tactics::fortification_bonus(&rules, &game, id), 6);
        assert_eq!(diplomacy::special_improvement_defense(&game, PlotId(0)), 4);
    }
}

#[test]
fn definitions_control_automatic_fortification_for_all_occupants() {
    let (mut rules, mut game) = fixture();
    let id = unit(&mut game, PlayerId(0), "builder", PlotId(0));
    assert!(!rules.units["builder"].can_fortify);
    for kind in ["fort", "roman_fort", "pa", "great_wall", "alcazar"] {
        assert!(rules.improvements[kind].automatic_fortification, "{kind}");
        improvement(&mut game, PlotId(0), kind);
        assert_eq!(tactics::fortification_bonus(&rules, &game, id), 6, "{kind}");
        rules
            .improvements
            .get_mut(kind)
            .unwrap()
            .automatic_fortification = false;
        assert_eq!(tactics::fortification_bonus(&rules, &game, id), 0, "{kind}");
        rules.improvements.remove(kind);
        assert_eq!(tactics::fortification_bonus(&rules, &game, id), 0, "{kind}");
    }
    rules.improvements.insert(
        "custom".into(),
        ImprovementDef {
            automatic_fortification: true,
            ..Default::default()
        },
    );
    improvement(&mut game, PlotId(0), "custom");
    assert_eq!(tactics::fortification_bonus(&rules, &game, id), 6);
    assert_eq!(tactics::fort_defense_bonus(&game, PlotId(0)), 0);
    let mut definition = serde_json::to_value(ImprovementDef::default()).unwrap();
    definition
        .as_object_mut()
        .unwrap()
        .remove("automatic_fortification");
    assert!(
        !serde_json::from_value::<ImprovementDef>(definition)
            .unwrap()
            .automatic_fortification
    );
}

#[test]
fn seeded_military_defense_is_ten_total_and_snapshot_replays_rng() {
    let (rules, mut game) = fixture();
    let target = game.board.neighbors(PlotId(0))[0];
    let attacker = unit(&mut game, PlayerId(0), "archer", PlotId(0));
    let defender = unit(&mut game, PlayerId(1), "warrior", target);
    improvement(&mut game, target, "alcazar");
    let mut automatic = Simulator {
        rules: Arc::new(rules.clone()),
        game: game.clone(),
    };
    let snapshot = automatic.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(automatic.rules.clone(), &snapshot).unwrap();
    let mut no_auto_rules = rules;
    no_auto_rules
        .improvements
        .get_mut("alcazar")
        .unwrap()
        .automatic_fortification = false;
    let mut flat_only = Simulator {
        rules: Arc::new(no_auto_rules),
        game: game.clone(),
    };
    let u = game.units.get_mut(defender).unwrap();
    u.fortified = true;
    u.fortified_turns = 2;
    u.standing_order = StandingOrder::Fortify;
    let mut manually_fortified = Simulator {
        rules: automatic.rules.clone(),
        game,
    };
    let command = Command::Attack {
        mode: AttackMode::Ranged,
        attacker,
        target: AttackTarget::Unit(defender),
    };
    for sim in [
        &mut automatic,
        &mut restored,
        &mut flat_only,
        &mut manually_fortified,
    ] {
        sim.execute(PlayerId(0), command.clone()).unwrap();
    }
    assert!(
        automatic.game.units.get(defender).unwrap().hp
            > flat_only.game.units.get(defender).unwrap().hp
    );
    assert_eq!(
        automatic.game.units.get(defender).unwrap().hp,
        manually_fortified.game.units.get(defender).unwrap().hp
    );
    assert_eq!(
        automatic.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(automatic.game.rng, flat_only.game.rng);
    assert_eq!(automatic.game.rng, manually_fortified.game.rng);
    assert_eq!(
        automatic.game.units.get(defender).unwrap().fortified_turns,
        0
    );
}

#[test]
fn religious_combat_preserves_shared_automatic_fortification_convention() {
    let (rules, mut game) = fixture();
    let first = game.world.religions.insert(Religion {
        founder: PlayerId(0),
        name: "First".into(),
        ..Default::default()
    });
    let second = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Second".into(),
        ..Default::default()
    });
    let attacker = unit(&mut game, PlayerId(0), "apostle", PlotId(10));
    let defender = unit(&mut game, PlayerId(1), "apostle", PlotId(11));
    for (id, faith) in [(attacker, first), (defender, second)] {
        let u = game.units.get_mut(id).unwrap();
        u.religion = Some(faith);
        u.religious_strength = 110;
    }
    assert!(!rules.units["apostle"].can_fortify);
    let mut alcazar = game.clone();
    improvement(&mut alcazar, PlotId(11), "alcazar");
    let command = c6_sim::religion::Command::TheologicalCombat { attacker, defender };
    c6_sim::religion::validate(&rules, &alcazar, PlayerId(0), &command).unwrap();
    c6_sim::religion::apply(&rules, &mut game, PlayerId(0), command.clone());
    c6_sim::religion::apply(&rules, &mut alcazar, PlayerId(0), command);
    assert!(alcazar.units.get(defender).unwrap().hp > game.units.get(defender).unwrap().hp);
    assert!(alcazar.units.get(attacker).unwrap().hp < game.units.get(attacker).unwrap().hp);
    assert_eq!(game.rng, alcazar.rng);
}
