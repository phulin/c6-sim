#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
use c6_sim::{
    action_space::{ActionFamily, Availability},
    engine::{AttackTarget, Command, Simulator},
    fortifications::FortifiedSiteId,
    geography::{self, Sight},
    ids::*,
    model::*,
    player_view::TacticalAvailability,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

fn fixture() -> (Simulator, UnitId, UnitId, PlotId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = Simulator::new(rules, game).unwrap();
    s.game.units = Default::default();
    for (_, p) in s.game.players.iter_mut() {
        p.units.clear();
    }
    s.game.board.cliff_edges.clear();
    for (_, player) in s.game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for t in &mut s.game.board.plots {
        t.terrain = Terrain::Grassland;
        t.hills = false;
        t.feature = None;
    }
    let from = s.game.board.id_at(c6_sim::hex::Hex { q: 3, r: 3 }).unwrap();
    let mid = s.game.board.id_at(c6_sim::hex::Hex { q: 4, r: 3 }).unwrap();
    let to = s.game.board.id_at(c6_sim::hex::Hex { q: 5, r: 3 }).unwrap();
    let mut add = |owner, kind: &str, plot| {
        let id = s.game.units.insert(Unit {
            owner,
            kind: kind.into(),
            plot,
            hp: 100,
            movement: c6_sim::MovementPoints::from_whole(2),
            attacks_remaining: 1,
            ..Default::default()
        });
        s.game.players.get_mut(owner).unwrap().units.push(id);
        id
    };
    let attacker = add(PlayerId(0), "archer", from);
    let target = add(PlayerId(1), "warrior", to);
    s.game
        .diplomacy
        .relation_mut(PlayerId(0), PlayerId(1))
        .at_war = true;
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    for (_, p) in s.game.players.iter_mut() {
        p.visible = [from, mid, to].into();
        p.discovered.extend([from, mid, to]);
        p.known_plots = [from, mid, to]
            .into_iter()
            .map(|id| (id, s.game.board.get(id).unwrap().clone()))
            .collect();
    }
    (s, attacker, target, mid)
}
fn advertised(s: &Simulator, attacker: UnitId, target: UnitId) -> Vec<Availability> {
    let plot = s.game.units.get(target).unwrap().plot;
    s.player_view()
        .unwrap()
        .attack_options(attacker)
        .into_iter()
        .filter_map(|f| match f.choices {
            ActionFamily::Attack(a)
                if a.attacker == attacker && a.targets.contains(&AttackTarget::Plot(plot)) =>
            {
                Some(f.availability)
            }
            _ => None,
        })
        .collect()
}
#[test]
fn known_blockers_prune_the_same_attack_that_admission_rejects() {
    let (mut s, attacker, target, mid) = fixture();
    assert!(!advertised(&s, attacker, target).is_empty());
    let command = Command::Attack {
        mode: c6_sim::engine::AttackMode::Ranged,
        attacker,
        target: AttackTarget::Plot(s.game.units.get(target).unwrap().plot),
    };
    s.validate(PlayerId(0), &command).unwrap();
    s.game.board.get_mut(mid).unwrap().feature = Some(Feature::Woods);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .known_plots
        .get_mut(&mid)
        .unwrap()
        .feature = Some(Feature::Woods);
    assert!(advertised(&s, attacker, target).is_empty());
    assert!(format!("{:?}", s.validate(PlayerId(0), &command)).contains("ranged target obscured"));
}
#[test]
fn unknown_blockers_do_not_turn_validation_into_a_truth_oracle() {
    let (mut s, attacker, target, mid) = fixture();
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&mid);
    let command = Command::Attack {
        mode: c6_sim::engine::AttackMode::Ranged,
        attacker,
        target: AttackTarget::Plot(s.game.units.get(target).unwrap().plot),
    };
    let before = s.snapshot_json().unwrap();
    let rejection = format!("{:?}", s.validate(PlayerId(0), &command));
    assert!(rejection.contains("ranged line of sight unconfirmed"));
    assert!(s.execute(PlayerId(0), command.clone()).is_err());
    assert_eq!(before, s.snapshot_json().unwrap());
    assert!(matches!(
        advertised(&s, attacker, target).as_slice(),
        [Availability::Unconfirmed { .. }]
    ));
    s.game.board.get_mut(mid).unwrap().feature = Some(Feature::Woods);
    assert_eq!(
        rejection,
        format!("{:?}", s.validate(PlayerId(0), &command))
    );
    assert!(matches!(
        advertised(&s, attacker, target).as_slice(),
        [Availability::Unconfirmed { .. }]
    ));
    let u = s.game.units.get(attacker).unwrap();
    let v = s.game.units.get(target).unwrap();
    assert_eq!(
        geography::actor_line_of_sight(&s.game, PlayerId(0), u.plot, v.plot),
        Sight::Unconfirmed
    );
}

#[test]
fn city_bombardment_uses_clear_blocked_and_unknown_actor_rays() {
    let (mut s, attacker, target, mid) = fixture();
    let from = s.game.units.get(attacker).unwrap().plot;
    let city = s.game.cities.insert(City {
        owner: PlayerId(0),
        plot: from,
        hp: 200,
        ..Default::default()
    });
    legacy_fortifications::perimeter(&mut s.game, city);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .cities
        .push(city);
    let command = c6_sim::tactics::Command::CityRangedAttack { city, target };
    let offered = |s: &Simulator| {
        s.player_view()
            .unwrap()
            .defensive_strike_options(FortifiedSiteId::City(city))
            .into_iter()
            .filter(|option| option.target == target)
            .map(|option| option.availability)
            .collect::<Vec<_>>()
    };
    assert!(!offered(&s).is_empty());
    c6_sim::tactics::validate(&s.rules, &s.game, PlayerId(0), &command).unwrap();
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .known_plots
        .get_mut(&mid)
        .unwrap()
        .feature = Some(Feature::Woods);
    assert!(offered(&s).is_empty());
    assert!(c6_sim::tactics::validate(&s.rules, &s.game, PlayerId(0), &command).is_err());
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&mid);
    assert!(matches!(
        offered(&s).as_slice(),
        [TacticalAvailability::Unconfirmed]
    ));
    let cmd = Command::System(c6_sim::systems::SystemCommand::Tactics(command));
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(PlayerId(0), cmd.clone()).is_err());
    assert_eq!(before, s.snapshot_json().unwrap());
    s.game.board.get_mut(mid).unwrap().terrain = Terrain::Mountain;
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(PlayerId(0), cmd).is_err());
    assert_eq!(before, s.snapshot_json().unwrap());
}
