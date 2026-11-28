use c6_sim::model::DistrictKind;
#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
use c6_sim::{
    Simulator,
    air::{self, Command, Target},
    content::stock_ruleset,
    diplomacy::{Alliance, AllianceKind},
    fortifications::{self},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
fn fixture() -> (Ruleset, Game) {
    let mut r = stock_ruleset();
    air::install_rules(&mut r);
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.units = Default::default();
    g.cities = Default::default();
    g.districts = Default::default();
    g.systems.air = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.resources.insert("uranium".into(), 100);
        p.cities.clear();
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut g.board.plots {
        *p = Plot::default();
    }
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (r, g)
}
fn unit(g: &mut Game, owner: u32, kind: &str, plot: u32) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot: PlotId(plot),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(10),
        attacks_remaining: 1,
        charges: 3,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn city(g: &mut Game, owner: u32, plot: u32) -> CityId {
    let id = g.cities.insert(City {
        owner: PlayerId(owner),
        founder: PlayerId(owner),
        plot: PlotId(plot),
        population: 8,
        hp: 200,
        ..Default::default()
    });
    legacy_fortifications::perimeter(g, id);
    g.players.get_mut(PlayerId(owner)).unwrap().cities.push(id);
    g.board.get_mut(PlotId(plot)).unwrap().city = Some(id);
    g.board.get_mut(PlotId(plot)).unwrap().owner = Some(PlayerId(owner));
    id
}
fn order(unit: UnitId, target: UnitId) -> c6_sim::engine::Command {
    c6_sim::engine::Command::System(c6_sim::systems::SystemCommand::Air(Command::Strike {
        unit,
        target: Target::Unit(target),
    }))
}

fn plot_strike(unit: UnitId, plot: u32) -> Command {
    Command::Strike {
        unit,
        target: Target::Plot(PlotId(plot)),
    }
}

fn engine_air(command: Command) -> c6_sim::Command {
    c6_sim::Command::System(c6_sim::systems::SystemCommand::Air(command))
}
fn advertised(r: &Ruleset, g: &Game, order: &c6_sim::engine::Command) -> bool {
    let mut sim = Simulator {
        rules: r.clone().into(),
        game: g.clone(),
    };
    if matches!(order, c6_sim::Command::Attack { .. }) {
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    }
    sim.player_view().unwrap().allows(order).unwrap()
}
fn patrol(g: &mut Game, id: UnitId, plot: u32) {
    g.units.get_mut(id).unwrap().plot = PlotId(plot);
    g.systems.air.aircraft.get_mut(&id).unwrap().patrol = Some(PlotId(plot));
}

#[test]
fn stock_air_attack_location_can_resolve_without_primary_damage() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    city(&mut game, 0, 0);
    city(&mut game, 1, 4);
    let bomber = unit(&mut game, 0, "bomber", 0);
    let aircraft = unit(&mut game, 1, "jet_fighter", 4);
    air::reconcile(&rules, &mut game);
    patrol(&mut game, aircraft, 3);
    game.units.get_mut(bomber).unwrap().attacks_remaining = 2;
    let movement = game.units.get(bomber).unwrap().movement;
    let mut expected = game.rng.clone();
    for _ in 0..2 {
        expected.gameplay.below(12).unwrap();
    }
    let strike = plot_strike(bomber, 3);
    air::validate(&rules, &game, actor, &strike).unwrap();
    air::apply(&rules, &mut game, actor, strike);
    assert_eq!(game.rng, expected);
    assert_eq!(game.units.get(bomber).unwrap().attacks_remaining, 1);
    assert_eq!(game.units.get(bomber).unwrap().movement, movement);
}

#[test]
fn stock_air_attack_checks_neutral_units_without_contact_or_a_declaration() {
    let (rules, mut game) = fixture();
    let (actor, neutral) = (PlayerId(0), PlayerId(2));
    city(&mut game, 0, 0);
    let bomber = unit(&mut game, 0, "bomber", 0);
    let defender = unit(&mut game, 2, "tank", 3);
    game.players.get_mut(actor).unwrap().met.remove(&neutral);
    air::reconcile(&rules, &mut game);
    let strike = plot_strike(bomber, 3);
    let command = engine_air(strike.clone());
    assert!(advertised(&rules, &game, &command));
    assert!(air::validate(&rules, &game, actor, &strike).is_ok());

    let mut protected = game.clone();
    protected.diplomacy.relation_mut(actor, neutral).friendship = true;
    assert!(air::validate(&rules, &protected, actor, &strike).is_err());
    protected.diplomacy.relation_mut(actor, neutral).friendship = false;
    protected.diplomacy.relation_mut(actor, neutral).peace_until = game.turn + 1;
    assert!(air::validate(&rules, &protected, actor, &strike).is_err());
    protected.turn += 1;
    assert!(air::validate(&rules, &protected, actor, &strike).is_ok());
    protected.players.get_mut(neutral).unwrap().civilization = "canada".into();
    assert!(air::validate(&rules, &protected, actor, &strike).is_err());

    let rng = game.rng.clone();
    air::apply(&rules, &mut game, actor, strike);
    assert_eq!(game.units.get(defender).unwrap().hp, 100);
    assert_eq!(game.units.get(bomber).unwrap().attacks_remaining, 0);
    assert_eq!(game.rng, rng);
    assert!(!c6_sim::query::at_war(&game, actor, neutral));
}

#[test]
fn stock_air_attack_hits_a_defensible_site_before_armed_residents() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    city(&mut game, 0, 0);
    let defender_city = city(&mut game, 1, 4);
    let fighter = unit(&mut game, 0, "fighter", 0);
    let resident = unit(&mut game, 1, "modern_armor", 3);
    let plot = PlotId(3);
    let district = game.districts.insert(District {
        city: defender_city,
        kind: DistrictKind::Encampment,
        plot,
        fortification: Some(fortifications::DistrictFortification {
            inner_hp: 0,
            ..Default::default()
        }),
        ..Default::default()
    });
    game.cities
        .get_mut(defender_city)
        .unwrap()
        .districts
        .push(district);
    let tile = game.board.get_mut(plot).unwrap();
    tile.district = Some(district);
    tile.owner = Some(PlayerId(1));
    air::reconcile(&rules, &mut game);
    assert!(
        air::validate(
            &rules,
            &game,
            actor,
            &Command::Strike {
                unit: fighter,
                target: Target::Unit(resident),
            }
        )
        .is_err()
    );
    game.units.get_mut(fighter).unwrap().attacks_remaining = 2;
    let movement = game.units.get(fighter).unwrap().movement;
    let strike = plot_strike(fighter, plot.0);
    air::validate(&rules, &game, actor, &strike).unwrap();
    air::apply(&rules, &mut game, actor, strike.clone());
    assert_eq!(game.units.get(resident).unwrap().hp, 100);
    let attacker = game.units.get(fighter).unwrap();
    assert_eq!(attacker.attacks_remaining, 1);
    assert_eq!(attacker.movement, movement);
    air::apply(&rules, &mut game, actor, strike);
    assert!(game.units.get(fighter).unwrap().movement.is_empty());
}

#[test]
fn stock_air_attack_after_deploy_uses_patrol_origin_and_finishes_unit_strikes() {
    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    rules.units.get_mut("fighter").unwrap().range = 2;
    let home = city(&mut game, 0, 0);
    let fighter = unit(&mut game, 0, "fighter", 0);
    let defender = unit(&mut game, 1, "tank", 4);
    air::reconcile(&rules, &mut game);
    let strike = plot_strike(fighter, 4);
    assert!(air::validate(&rules, &game, actor, &strike).is_err());
    air::apply(
        &rules,
        &mut game,
        actor,
        Command::Patrol {
            unit: fighter,
            plot: PlotId(2),
        },
    );
    assert!(game.units.get(fighter).unwrap().movement.is_empty());
    assert!(air::validate(&rules, &game, actor, &strike).is_ok());
    let unit = game.units.get_mut(fighter).unwrap();
    unit.movement = c6_sim::MovementPoints::ONE;
    unit.attacks_remaining = 2;
    unit.standing_order = StandingOrder::Alert;
    air::apply(&rules, &mut game, actor, strike);
    let unit = game.units.get(fighter).unwrap();
    assert_eq!(unit.attacks_remaining, 1);
    assert!(unit.movement.is_empty());
    assert_eq!(unit.standing_order, StandingOrder::Alert);
    assert_eq!(unit.plot, PlotId(2));
    assert_eq!(
        game.systems.air.aircraft[&fighter].base,
        air::Base::City(home)
    );
    assert_eq!(game.systems.air.aircraft[&fighter].patrol, Some(PlotId(2)));
    assert!(game.units.get(defender).unwrap().hp < 100);
    assert!(!advertised(
        &rules,
        &game,
        &engine_air(plot_strike(fighter, 0))
    ));
}

#[test]
fn stock_hidden_fighter_reacts_without_diverting_or_changing_admission() {
    let (r, mut g) = fixture();
    city(&mut g, 0, 0);
    city(&mut g, 1, 4);
    let a = unit(&mut g, 0, "fighter", 0);
    let d = unit(&mut g, 1, "fighter", 4);
    let target = unit(&mut g, 1, "tank", 3);
    air::reconcile(&r, &mut g);
    patrol(&mut g, d, 4);
    // Hidden adjacent patrols affect resolution, not offered/admitted decisions.
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&PlotId(4));
    let cmd = order(a, target);
    assert!(advertised(&r, &g, &cmd));
    let mut sim = c6_sim::engine::Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(PlayerId(0), cmd).unwrap();
    assert!(sim.game.units.get(target).unwrap().hp < 100);
    assert_eq!(sim.game.units.get(a).unwrap().attacks_remaining, 0);
    assert!(sim.game.units.get(d).unwrap().hp < 100);
}
#[test]
fn stock_neutral_and_allied_fighters_and_aa_can_fire() {
    for allied in [false, true] {
        let (mut r, mut g) = fixture();
        r.units.get_mut("bomber").unwrap().melee = 110;
        city(&mut g, 0, 0);
        city(&mut g, 2, 4);
        let a = unit(&mut g, 0, "bomber", 0);
        let fighter = unit(&mut g, 2, "fighter", 4);
        let target = unit(&mut g, 1, "tank", 3);
        unit(&mut g, 2, "anti_air_gun", 2);
        if allied {
            let (a, b) = (PlayerId(0), PlayerId(2));
            g.systems.diplomacy.alliances.insert(
                Diplomacy::key(a, b),
                Alliance {
                    a,
                    b,
                    kind: AllianceKind::Research,
                    experience: 0,
                    until: g.turn + 30,
                    boost_elapsed: 0,
                },
            );
        }
        air::reconcile(&r, &mut g);
        patrol(&mut g, fighter, 2);
        let cmd = order(a, target);
        assert!(advertised(&r, &g, &cmd));
        let mut expected = g.rng.clone();
        for _ in 0..4 {
            expected.gameplay.below(12).unwrap();
        }
        let mut sim = c6_sim::engine::Simulator {
            rules: r.into(),
            game: g,
        };
        sim.execute(PlayerId(0), cmd).unwrap();
        assert_eq!(sim.game.rng, expected);
        assert!(sim.game.units.get(a).unwrap().hp < 100);
        assert!(sim.game.units.get(fighter).unwrap().hp < 100);
        assert!(
            sim.game
                .diplomacy
                .relation(PlayerId(0), PlayerId(2))
                .is_none_or(|relation| !relation.at_war)
        );
        // Basing remains an explicit ownership restriction, even with an alliance.
        let foreign = sim.game.systems.air.aircraft[&fighter].base;
        let u = sim.game.units.get_mut(a).unwrap();
        u.movement = c6_sim::MovementPoints::ONE;
        assert!(
            air::validate(
                &sim.rules,
                &sim.game,
                PlayerId(0),
                &Command::Rebase {
                    unit: a,
                    base: foreign
                }
            )
            .is_err()
        );
    }
}

#[test]
fn direct_dogfight_can_damage_the_selected_fighter_and_a_second_patrol() {
    let (mut r, mut g) = fixture();
    r.units.get_mut("fighter").unwrap().melee = 110;
    r.units.get_mut("jet_fighter").unwrap().melee = 120;
    city(&mut g, 0, 0);
    city(&mut g, 1, 4);
    city(&mut g, 1, 5);
    let attacker = unit(&mut g, 0, "fighter", 0);
    let intended = unit(&mut g, 1, "fighter", 4);
    let interceptor = unit(&mut g, 1, "jet_fighter", 5);
    air::reconcile(&r, &mut g);
    patrol(&mut g, intended, 3);
    patrol(&mut g, interceptor, 2);
    let cmd = order(attacker, intended);
    let before = g.rng.clone();
    assert!(advertised(&r, &g, &cmd));
    assert_eq!(g.rng, before);
    let mut sim = c6_sim::engine::Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(PlayerId(0), cmd).unwrap();
    assert!(sim.game.units.get(intended).unwrap().hp < 100);
    assert!(sim.game.units.get(interceptor).unwrap().hp < 100);
    let attacker = sim.game.units.get(attacker).unwrap();
    assert_eq!(attacker.attacks_remaining, 0);
    assert_eq!(attacker.movement, c6_sim::MovementPoints::ZERO);
    assert_ne!(sim.game.rng.gameplay, before.gameplay);
}
