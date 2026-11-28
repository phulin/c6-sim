//! Explicit player choices for dual melee/ranged units in the independent simulator.
//! See docs/tactics.md for public references; these are simulator regressions.
use c6_sim::research::membership::TechnologyId;
#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
use c6_sim::{
    air,
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game) {
    let mut rules = Ruleset::stock();
    air::install_rules(&mut rules);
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
    game.systems.geography.unit_gifts.clear();
    game.systems.geography.fjord_visits.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.visible
            .extend((0..game.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut game.board.plots {
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        p.hills = false;
        p.owner = None;
    }
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (rules, game)
}
fn unit(rules: &Ruleset, game: &mut Game, owner: u32, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner: PlayerId(owner),
        kind,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(rules.units[kind].movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players
        .get_mut(PlayerId(owner))
        .unwrap()
        .units
        .push(id);
    id
}
fn city(game: &mut Game, owner: u32, plot: PlotId) -> CityId {
    let id = game.cities.insert(City {
        owner: PlayerId(owner),
        founder: PlayerId(owner),
        plot,
        hp: 200,
        population: 3,
        ..Default::default()
    });
    legacy_fortifications::perimeter(game, id);
    game.players
        .get_mut(PlayerId(owner))
        .unwrap()
        .cities
        .push(id);
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(id);
    tile.owner = Some(PlayerId(owner));
    id
}

fn sim(kind: UnitKind, distance: u32) -> (Simulator, UnitId, UnitId) {
    let (rules, mut game) = fixture();
    let from = PlotId(0);
    let to = (0..game.board.plots.len())
        .map(|n| PlotId(n as u32))
        .find(|to| game.board.distance(from, *to) == Some(distance))
        .unwrap();
    let a = unit(&rules, &mut game, 0, kind, from);
    let b = unit(&rules, &mut game, 1, UnitKind::Warrior, to);
    for (_, player) in game.players.iter_mut() {
        player.discovered = (*player.visible).clone();
        player.known_plots = game
            .board
            .plots
            .iter()
            .enumerate()
            .map(|(n, t)| (PlotId(n as u32), t.clone()))
            .collect();
    }
    visibility::refresh_visibility(&rules, &mut game);
    (
        Simulator {
            rules: Arc::new(rules),
            game,
        },
        a,
        b,
    )
}
fn order(a: UnitId, b: UnitId, mode: AttackMode) -> Command {
    Command::Attack {
        attacker: a,
        target: AttackTarget::Unit(b),
        mode,
    }
}
#[test]
fn both_hybrids_offer_explicit_adjacent_modes_and_execute_with_chosen_consequences() {
    for kind in [UnitKind::Immortal, UnitKind::GiantDeathRobot] {
        for mode in [AttackMode::Melee, AttackMode::Ranged] {
            let (mut s, a, b) = sim(kind, 1);
            let before = s.snapshot_json().unwrap();
            let command = order(a, b, mode);
            assert!(
                s.player_view().unwrap().allows(&command).unwrap(),
                "{kind} {mode:?}"
            );
            s.validate(PlayerId(0), &command).unwrap();
            assert_eq!(before, s.snapshot_json().unwrap());
            s.execute(PlayerId(0), command).unwrap();
            assert_eq!(s.game.units.get(a).unwrap().attacks_remaining, 0);
            assert_eq!(
                s.game.units.get(a).unwrap().hp == 100,
                mode == AttackMode::Ranged
            );
            assert_eq!(
                s.game.units.get(a).unwrap().movement,
                c6_sim::MovementPoints::ZERO
            );
        }
    }
}
#[test]
fn hybrid_range_two_and_unsupported_modes_reject_atomically() {
    for kind in [
        UnitKind::Immortal,
        UnitKind::GiantDeathRobot,
        UnitKind::Archer,
        UnitKind::Quadrireme,
        UnitKind::Catapult,
    ] {
        let (mut s, a, b) = sim(kind, 2);
        let before = serde_json::to_vec(&s.game).unwrap();
        for mode in [AttackMode::Melee, AttackMode::Ranged, AttackMode::Bombard] {
            let expected = s.rules.units[kind].attack_modes.contains(&mode)
                && mode != AttackMode::Melee
                && s.rules.units[kind].range >= 2;
            let command = order(a, b, mode);
            assert_eq!(
                s.validate(PlayerId(0), &command).is_ok(),
                expected,
                "{kind} {mode:?}"
            );
            assert_eq!(serde_json::to_vec(&s.game).unwrap(), before);
            if !expected {
                assert!(s.execute(PlayerId(0), command).is_err());
                assert_eq!(serde_json::to_vec(&s.game).unwrap(), before);
            }
        }
    }
}
#[test]
fn explicit_modes_survive_snapshot_continuation_and_definition_identity_changes() {
    for mode in [AttackMode::Melee, AttackMode::Ranged] {
        let (mut s, a, b) = sim(UnitKind::Immortal, 1);
        let mut rules = (*s.rules).clone();
        let renamed = rules.units[UnitKind::Immortal].clone();
        rules.units.insert(UnitKind::Trebuchet, renamed);
        s.game.units.get_mut(a).unwrap().kind = UnitKind::Trebuchet;
        s.rules = Arc::new(rules);
        let mut copy =
            Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
        s.execute(PlayerId(0), order(a, b, mode)).unwrap();
        copy.execute(PlayerId(0), order(a, b, mode)).unwrap();
        assert_eq!(s.snapshot_json().unwrap(), copy.snapshot_json().unwrap());
    }
}
#[test]
fn terrain_and_line_of_sight_and_exhausted_budgets_respect_mode() {
    for kind in [UnitKind::Immortal, UnitKind::GiantDeathRobot] {
        let (mut s, a, b) = sim(kind, 1);
        let to = s.game.units.get(b).unwrap().plot;
        s.game.board.get_mut(to).unwrap().terrain = Terrain::Mountain;
        for (_, player) in s.game.players.iter_mut() {
            player.known_plots.get_mut(&to).unwrap().terrain = Terrain::Mountain;
        }
        let before = s.snapshot_json().unwrap();
        assert!(
            s.execute(PlayerId(0), order(a, b, AttackMode::Melee))
                .is_err()
        );
        assert_eq!(s.snapshot_json().unwrap(), before);
        assert!(
            s.validate(PlayerId(0), &order(a, b, AttackMode::Ranged))
                .is_ok()
        );
        s.game.units.get_mut(a).unwrap().attacks_remaining = 0;
        for mode in [AttackMode::Melee, AttackMode::Ranged] {
            assert!(s.validate(PlayerId(0), &order(a, b, mode)).is_err());
        }
        let (mut s, a, b) = sim(kind, 2);
        let from = s.game.units.get(a).unwrap().plot;
        let to = s.game.units.get(b).unwrap().plot;
        let mid = s
            .game
            .board
            .neighbors(from)
            .into_iter()
            .find(|m| s.game.board.distance(*m, to) == Some(1))
            .unwrap();
        s.game.board.get_mut(mid).unwrap().feature = Some(Feature::Woods);
        s.game.board.get_mut(mid).unwrap().original_vegetation =
            c6_sim::model::OriginalVegetation::Intact(c6_sim::model::VegetationKind::Woods);
        for (_, player) in s.game.players.iter_mut() {
            player.known_plots.get_mut(&mid).unwrap().feature = Some(Feature::Woods);
            player
                .known_plots
                .get_mut(&mid)
                .unwrap()
                .original_vegetation =
                c6_sim::model::OriginalVegetation::Intact(c6_sim::model::VegetationKind::Woods);
        }
        // GDR's stock range three follows this simulator's existing indirect-fire rule.
        let result = s.validate(PlayerId(0), &order(a, b, AttackMode::Ranged));
        assert_eq!(result.is_err(), s.rules.units[kind].range <= 2);
    }
}
#[test]
fn attack_schema_requires_a_mode_and_duplicate_capabilities_reject() {
    let (s, a, b) = sim(UnitKind::Immortal, 1);
    let mut command = serde_json::to_value(order(a, b, AttackMode::Melee)).unwrap();
    command["Attack"].as_object_mut().unwrap().remove("mode");
    assert!(serde_json::from_value::<Command>(command).is_err());
    let mut rules = (*s.rules).clone();
    rules
        .units
        .get_mut(UnitKind::Immortal)
        .unwrap()
        .attack_modes
        .push(AttackMode::Melee);
    assert!(Simulator::new(Arc::new(rules), s.game).is_err());
}
#[test]
fn gdr_particle_beam_bonus_applies_only_to_the_chosen_ranged_method() {
    let (mut s, a, b) = sim(UnitKind::GiantDeathRobot, 1);
    let to = s.game.units.get(b).unwrap().plot;
    let from = s.game.units.get(a).unwrap().plot;
    let c = city(&mut s.game, 1, to);
    for mode in [AttackMode::Melee, AttackMode::Ranged] {
        let context = c6_sim::tactics::CombatContext {
            opponent: Some(c6_sim::engine::AttackTarget::City(c)),
            attacking: true,
            method: mode.into(),
            from,
            to,
        };
        let before = c6_sim::tactics::combat_modifier(&s.rules, &s.game, a, &context);
        s.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .technologies
            .insert(TechnologyId::AdvancedPowerCells);
        let after = c6_sim::tactics::combat_modifier(&s.rules, &s.game, a, &context);
        assert_eq!(
            c6_sim::tactics::siege_wall_multiplier(&s.rules, &s.game, a, c, mode.into()),
            if mode == AttackMode::Ranged { 100 } else { 15 }
        );
        assert_eq!(
            after - before,
            if mode == AttackMode::Ranged { 30 } else { 0 }
        );
        s.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .technologies
            .remove(&TechnologyId::AdvancedPowerCells);
    }
}
#[test]
fn defensive_melee_strength_does_not_offer_or_admit_adjacent_melee_attacks() {
    for kind in [UnitKind::Archer, UnitKind::Quadrireme, UnitKind::Catapult] {
        let (mut s, a, b) = sim(kind, 1);
        let command = order(a, b, AttackMode::Melee);
        let before = s.snapshot_json().unwrap();
        assert!(!s.player_view().unwrap().allows(&command).unwrap());
        assert!(s.execute(PlayerId(0), command).is_err());
        assert_eq!(s.snapshot_json().unwrap(), before);
    }
}
