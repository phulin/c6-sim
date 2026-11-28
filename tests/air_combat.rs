use c6_sim::model::DistrictKind;
#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
use c6_sim::{
    Simulator,
    air::{self, Command, Target},
    content::stock_ruleset,
    diplomacy::{Alliance, AllianceKind},
    fortifications::{self, FortifiedSiteId},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    tactics::combat_damage,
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
fn stock_air_attack_targets_a_combat_guard_before_zero_strength_support() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    city(&mut game, 0, 0);
    let bomber = unit(&mut game, 0, "bomber", 0);
    let support = unit(&mut game, 1, "battering_ram", 2);
    let guard = unit(&mut game, 1, "tank", 2);
    air::reconcile(&rules, &mut game);
    let mut exposed = game.clone();
    exposed.units.get_mut(guard).unwrap().plot = PlotId(3);

    for (mut game, defender) in [(game, guard), (exposed, support)] {
        c6_sim::visibility::refresh_visibility(&rules, &mut game);
        let mut sim = Simulator {
            rules: rules.clone().into(),
            game,
        };
        let strike = engine_air(plot_strike(bomber, 2));
        let view = sim.player_view().unwrap();
        assert!(view.allows(&strike).unwrap());
        assert!(view.allows(&order(bomber, defender)).unwrap());
        let strikes_at_plot = view
            .air_options(bomber)
            .iter()
            .filter(|family| family.choices.contains(&strike))
            .count();
        assert_eq!(strikes_at_plot, 1);
        sim.execute(actor, strike).unwrap();
        assert!(
            sim.game
                .units
                .get(defender)
                .is_none_or(|unit| unit.hp < 100)
        );
        if defender == guard {
            assert_eq!(sim.game.units.get(support).unwrap().hp, 100);
        }
    }
}

#[test]
fn stock_air_attack_checks_aircraft_and_selects_execution_defender_independently() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    city(&mut game, 0, 0);
    city(&mut game, 0, 1);
    city(&mut game, 1, 5);
    let bomber = unit(&mut game, 0, "bomber", 0);
    let fighter = unit(&mut game, 0, "fighter", 1);
    let aircraft = unit(&mut game, 1, "jet_fighter", 3);
    let guard = unit(&mut game, 1, "warrior", 3);
    let tile = game.board.get_mut(PlotId(3)).unwrap();
    tile.owner = Some(PlayerId(1));
    tile.improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    air::reconcile(&rules, &mut game);
    assert_eq!(
        game.systems.air.aircraft[&aircraft].base,
        air::Base::Airstrip(PlotId(3))
    );
    let mut veto = game.clone();
    veto.units.get_mut(aircraft).unwrap().owner = PlayerId(2);
    veto.players.get_mut(actor).unwrap().team = Some(4);
    veto.players.get_mut(PlayerId(2)).unwrap().team = Some(4);
    assert!(air::validate(&rules, &veto, actor, &plot_strike(bomber, 3)).is_err());
    assert!(
        air::validate(
            &rules,
            &game,
            actor,
            &Command::Strike {
                unit: bomber,
                target: Target::Unit(aircraft),
            }
        )
        .is_err()
    );
    air::apply(&rules, &mut game, actor, plot_strike(bomber, 3));
    assert!(game.units.get(guard).is_none_or(|unit| unit.hp < 100));
    assert_eq!(game.units.get(aircraft).unwrap().hp, 100);
    air::apply(&rules, &mut game, actor, plot_strike(fighter, 3));
    assert!(game.units.get(aircraft).is_none_or(|unit| unit.hp < 100));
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
fn stock_reactions_prioritize_center_then_direction_and_plot_entry_after_save() {
    let (mut rules, mut game) = fixture();
    rules.units.get_mut("bomber").unwrap().melee = 125;
    city(&mut game, 0, 0);
    city(&mut game, 1, 1);
    city(&mut game, 2, 5);
    city(&mut game, 2, 6);
    let bomber = unit(&mut game, 0, "bomber", 0);
    let first_id = unit(&mut game, 1, "fighter", 1);
    let first_entry = unit(&mut game, 2, "fighter", 5);
    let other_direction = unit(&mut game, 2, "fighter", 6);
    let target_plot = PlotId(3);
    let target = unit(&mut game, 1, "tank", target_plot.0);
    air::reconcile(&rules, &mut game);
    let hex = game.board.hex(target_plot).unwrap();
    let earlier = game.board.id_at(hex.neighbor(5)).unwrap();
    let later = game.board.id_at(hex.neighbor(0)).unwrap();
    let (actor, teammate) = (PlayerId(0), PlayerId(2));
    game.players.get_mut(actor).unwrap().team = Some(4);
    game.players.get_mut(teammate).unwrap().team = Some(4);

    for (center_wins, expected) in [(true, first_id), (false, first_entry)] {
        let mut game = game.clone();
        for (unit, plot) in [
            (first_entry, earlier),
            (first_id, if center_wins { target_plot } else { earlier }),
            (other_direction, later),
        ] {
            let owner = game.units.get(unit).unwrap().owner;
            air::apply(&rules, &mut game, owner, Command::Patrol { unit, plot });
            assert_eq!(game.systems.air.aircraft[&unit].patrol, Some(plot));
        }
        if center_wins {
            game.units.get_mut(first_id).unwrap().kind = "biplane".into();
        }
        let saved = serde_json::to_vec(&game).unwrap();
        let mut restored: Game = serde_json::from_slice(&saved).unwrap();
        let cmd = Command::Strike {
            unit: bomber,
            target: Target::Unit(target),
        };
        let outcome = air::apply(&rules, &mut game, actor, cmd.clone());
        assert_eq!(outcome, air::apply(&rules, &mut restored, actor, cmd));
        assert_eq!(
            serde_json::to_value(&game).unwrap(),
            serde_json::to_value(&restored).unwrap()
        );
        for id in [first_id, first_entry, other_direction] {
            assert_eq!(
                game.units.get(id).is_none_or(|unit| unit.hp < 100),
                id == expected
            );
        }
        assert!(game.units.get(target).unwrap().hp < 100);
    }
}

#[test]
fn stock_reaction_exchange_applies_bomber_attack_and_anti_air_defense_promotions() {
    let (mut rules, mut game, bomber, tank, sam) = aa_fixture();
    rules.units.get_mut("bomber").unwrap().melee = 100;
    city(&mut game, 2, 5);
    let fighter = unit(&mut game, 2, "fighter", 5);
    air::reconcile(&rules, &mut game);
    patrol(&mut game, fighter, 4);
    for (id, promotion) in [(bomber, "box_formation"), (sam, "proximity_fuses")] {
        game.units
            .get_mut(id)
            .unwrap()
            .promotions
            .insert(promotion.into());
    }
    let mut expected = game.rng.clone();
    let fighter_roll = 24 + expected.gameplay.below(12).unwrap();
    let striker_roll = 24 + expected.gameplay.below(12).unwrap();
    let ground_roll = 24 + expected.gameplay.below(12).unwrap();
    expected.gameplay.below(12).unwrap();
    air::apply(
        &rules,
        &mut game,
        PlayerId(0),
        Command::Strike {
            unit: bomber,
            target: Target::Unit(tank),
        },
    );
    assert_eq!(game.rng, expected);
    assert_eq!(
        game.units.get(fighter).unwrap().hp,
        100 - combat_damage(7, striker_roll)
    );
    assert_eq!(
        game.units.get(bomber).unwrap().hp,
        100 - combat_damage(-7, fighter_roll) - combat_damage(7, ground_roll)
    );
}

#[test]
fn stock_unit_and_city_strikes_land_after_lethal_fighter_and_consume_later_rolls() {
    let (mut rules, mut game) = fixture();
    rules.units.get_mut("bomber").unwrap().melee = 100;
    city(&mut game, 0, 0);
    city(&mut game, 2, 5);
    let city_target = city(&mut game, 1, 3);
    let bomber = unit(&mut game, 0, "bomber", 0);
    let interceptor = unit(&mut game, 2, "fighter", 5);
    let tank = unit(&mut game, 1, "tank", 2);
    let reaction_plot = game
        .board
        .neighbors(PlotId(3))
        .into_iter()
        .find(|&plot| game.board.distance(plot, PlotId(2)) == Some(1))
        .unwrap();
    unit(&mut game, 2, "mobile_sam", reaction_plot.0);
    air::reconcile(&rules, &mut game);
    patrol(&mut game, interceptor, reaction_plot.0);
    game.units.get_mut(bomber).unwrap().hp = 1;
    for (target, draw_count) in [(Target::Unit(tank), 4), (Target::City(city_target), 5)] {
        let mut game = game.clone();
        let mut expected = game.rng.clone();
        for _ in 0..draw_count {
            expected.gameplay.below(12).unwrap();
        }
        let events = air::apply(
            &rules,
            &mut game,
            PlayerId(0),
            Command::Strike {
                unit: bomber,
                target,
            },
        );
        assert!(!game.units.contains(bomber), "{events:?}");
        assert!(game.units.get(interceptor).unwrap().hp < 100);
        assert_eq!(game.rng, expected);
        match target {
            Target::Unit(id) => assert!(game.units.get(id).unwrap().hp < 100),
            Target::City(id) => assert!(game.cities.get(id).unwrap().hp < 200),
            Target::District(_) | Target::Plot(_) => unreachable!(),
        }
    }
}

#[test]
fn stock_anti_air_uses_fractional_embarked_support_and_excludes_direct_defender() {
    let (mut rules, mut game, bomber, tank, sam) = aa_fixture();
    rules.units.get_mut("bomber").unwrap().melee = 100;
    let supporter = unit(&mut game, 1, "anti_air_gun", 2);
    let unit = game.units.get_mut(supporter).unwrap();
    unit.embarked = true;
    unit.hp = 70;
    game.rng.gameplay = (0..100)
        .map(c6_sim::rng::Rng::stock_gameplay)
        .find(|rng| rng.clone().below(12) == Some(3))
        .unwrap();
    let mut expected = game.rng.clone();
    expected.gameplay.below(12).unwrap();
    expected.gameplay.below(12).unwrap();
    let attack = |game: &mut Game, target| {
        air::apply(
            &rules,
            game,
            PlayerId(0),
            Command::Strike {
                unit: bomber,
                target: Target::Unit(target),
            },
        );
        assert_eq!(game.rng, expected);
    };
    let mut direct = game.clone();
    direct.units.get_mut(tank).unwrap().plot = PlotId(4);
    attack(&mut game, tank);
    // A 70-HP contributor gives 900/256 strength. A base roll of 27
    // gives 31 damage with this fraction and 30 or 32 at 3 or 4 strength.
    assert_eq!(game.units.get(bomber).unwrap().hp, 69);
    assert_eq!(game.units.get(supporter).unwrap().hp, 70);
    attack(&mut direct, sam);
    assert!(direct.units.get(sam).unwrap().hp < 100);
    assert!(direct.units.get(bomber).unwrap().hp < 100);
}

fn printing(game: &mut Game, owner: PlayerId) {
    game.players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("printing".into());
}

fn military_alliance(game: &mut Game, owner: PlayerId, enemy: PlayerId) {
    let partner = PlayerId(2);
    game.systems.diplomacy.alliances.insert(
        Diplomacy::key(owner, partner),
        Alliance {
            a: owner,
            b: partner,
            kind: AllianceKind::Military,
            experience: 0,
            until: game.turn + 30,
            boost_elapsed: 0,
        },
    );
    game.diplomacy.relation_mut(partner, enemy).at_war = true;
}

#[test]
fn dogfight_counts_each_visibility_advantage_once() {
    let (r, mut g) = fixture();
    city(&mut g, 0, 0);
    city(&mut g, 1, 4);
    let attacker = unit(&mut g, 0, "fighter", 0);
    let defender = unit(&mut g, 1, "fighter", 4);
    air::reconcile(&r, &mut g);
    patrol(&mut g, defender, 3);

    let mut expected_rng = g.rng.clone();
    let attack_roll = 24 + expected_rng.gameplay.below(12).unwrap();
    let defense_roll = 24 + expected_rng.gameplay.below(12).unwrap();
    for (owner, advantage) in [(PlayerId(0), 3), (PlayerId(1), -3)] {
        let mut sim = Simulator {
            rules: r.clone().into(),
            game: g.clone(),
        };
        printing(&mut sim.game, owner);
        sim.execute(PlayerId(0), order(attacker, defender)).unwrap();
        assert_eq!(
            sim.game.units.get(defender).unwrap().hp,
            100 - combat_damage(advantage, attack_roll)
        );
        assert_eq!(
            sim.game.units.get(attacker).unwrap().hp,
            100 - combat_damage(-advantage, defense_roll)
        );
        assert_eq!(sim.game.rng, expected_rng);
    }
}

#[test]
fn authored_fighter_interception_counts_alliance_strength_only_in_a_shared_war() {
    let (mut r, mut g) = fixture();
    r.id = "authored-air-combat".into();
    city(&mut g, 0, 0);
    city(&mut g, 1, 4);
    let attacker = unit(&mut g, 0, "fighter", 0);
    let interceptor = unit(&mut g, 1, "fighter", 4);
    let target = unit(&mut g, 1, "tank", 3);
    air::reconcile(&r, &mut g);
    patrol(&mut g, interceptor, 4);
    printing(&mut g, PlayerId(0));
    military_alliance(&mut g, PlayerId(1), PlayerId(0));

    let mut expected_rng = g.rng.clone();
    let interception_roll = 24 + expected_rng.gameplay.below(12).unwrap();
    let retaliation_roll = 24 + expected_rng.gameplay.below(12).unwrap();
    // The interceptor has +5 from the shared war, and the attacking fighter has +3 from Printing.
    for (shared_war, advantage) in [(true, 2), (false, -3)] {
        let mut sim = Simulator {
            rules: r.clone().into(),
            game: g.clone(),
        };
        sim.game
            .diplomacy
            .relation_mut(PlayerId(0), PlayerId(2))
            .at_war = shared_war;
        sim.execute(PlayerId(0), order(attacker, target)).unwrap();
        assert_eq!(sim.game.units.get(target).unwrap().hp, 100);
        assert_eq!(
            sim.game.units.get(attacker).unwrap().hp,
            100 - combat_damage(advantage, interception_roll)
        );
        assert_eq!(
            sim.game.units.get(interceptor).unwrap().hp,
            100 - combat_damage(-advantage, retaliation_roll)
        );
        assert_eq!(sim.game.rng, expected_rng);
    }
}

#[test]
fn authored_fighter_interception_selects_by_live_strength_before_support() {
    let (mut r, mut g) = fixture();
    r.id = "authored-air-combat".into();
    city(&mut g, 0, 0);
    let target = city(&mut g, 1, 3);
    city(&mut g, 1, 4);
    city(&mut g, 1, 5);
    city(&mut g, 2, 8);
    let attacker = unit(&mut g, 0, "fighter", 0);
    let foreign = unit(&mut g, 2, "fighter", 8);
    let adjacent = unit(&mut g, 1, "fighter", 4);
    let center = unit(&mut g, 1, "fighter", 3);
    let supporter = unit(&mut g, 1, "fighter", 5);
    air::reconcile(&r, &mut g);
    patrol(&mut g, adjacent, 4);
    patrol(&mut g, center, 3);
    patrol(&mut g, supporter, 2);
    let foreign_patrol = g
        .board
        .neighbors(PlotId(3))
        .into_iter()
        .find(|plot| !matches!(plot.0, 2 | 4))
        .unwrap();
    patrol(&mut g, foreign, foreign_patrol.0);
    g.units.get_mut(supporter).unwrap().hp = 70;

    let mut expected_rng = g.rng.clone();
    let interception_roll = 24 + expected_rng.gameplay.below(12).unwrap();
    let retaliation_roll = 24 + expected_rng.gameplay.below(12).unwrap();
    let command =
        c6_sim::engine::Command::System(c6_sim::systems::SystemCommand::Air(Command::Strike {
            unit: attacker,
            target: Target::City(target),
        }));

    // Both other eligible fighters support the winner, including one on the
    // target tile when an adjacent fighter wins the selection.
    // An equally strong lower-ID fighter from another civilization wins
    // when it is at war, with zero support from the other civilization.
    for (adjacent_hp, center_hp, foreign_at_war, interceptor, support_bonus) in [
        (100, 70, false, adjacent, 10),
        (100, 100, false, adjacent, 10),
        (70, 100, false, center, 10),
        (100, 100, true, foreign, 0),
    ] {
        let mut game = g.clone();
        game.units.get_mut(adjacent).unwrap().hp = adjacent_hp;
        game.units.get_mut(center).unwrap().hp = center_hp;
        game.diplomacy.relation_mut(PlayerId(0), PlayerId(2)).at_war = foreign_at_war;
        let mut sim = Simulator {
            rules: r.clone().into(),
            game,
        };
        sim.execute(PlayerId(0), command.clone()).unwrap();

        assert_eq!(
            sim.game.units.get(attacker).unwrap().hp,
            100 - combat_damage(support_bonus, interception_roll)
        );
        for (id, hp) in [
            (adjacent, adjacent_hp),
            (center, center_hp),
            (supporter, 70),
            (foreign, 100),
        ] {
            let unit = sim.game.units.get(id).unwrap();
            if id == interceptor {
                assert_eq!(
                    unit.hp,
                    hp - combat_damage(-support_bonus, retaliation_roll)
                );
                assert_eq!(unit.activity, UnitActivity::Attacked);
            } else {
                assert_eq!(unit.hp, hp);
                assert_eq!(unit.activity, UnitActivity::Idle);
            }
        }
        assert_eq!(sim.game.cities.get(target).unwrap().outer_defense.damage, 0);
        assert_eq!(sim.game.rng, expected_rng);
    }
}

#[test]
fn aa_interception_and_bombardment_each_apply_their_own_diplomatic_strength() {
    let (mut r, g, bomber, target, aa) = aa_fixture();
    let bomber_def = r.units.get_mut("bomber").unwrap();
    bomber_def.melee = 100; // The SAM has 100 AA strength.
    bomber_def.bombard = 80;
    r.units.get_mut("tank").unwrap().melee = 80;

    let mut expected_rng = g.rng.clone();
    let interception_roll = 24 + expected_rng.gameplay.below(12).unwrap();
    let bombardment_roll = 24 + expected_rng.gameplay.below(12).unwrap();
    let actor = PlayerId(0);
    let strike = Command::Strike {
        unit: bomber,
        target: Target::Unit(target),
    };
    for (ally, enemy, advantage) in [
        (PlayerId(0), PlayerId(1), 2),
        (PlayerId(1), PlayerId(0), -2),
    ] {
        let mut sim = Simulator {
            rules: r.clone().into(),
            game: g.clone(),
        };
        military_alliance(&mut sim.game, ally, enemy);
        printing(&mut sim.game, enemy);
        let engine_order = order(bomber, target);
        let before = serde_json::to_vec(&sim.game).unwrap();
        air::validate(&r, &sim.game, actor, &strike).unwrap();
        sim.validate(actor, &engine_order).unwrap();
        assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);

        let mut direct = sim.game.clone();
        let events = air::apply(&r, &mut direct, actor, strike.clone());
        let report = sim.execute(actor, engine_order).unwrap();
        assert_eq!(events, ["air operation completed (approximate rules)"]);
        assert!(report.events.starts_with(&events));
        assert!(report.movement.is_none());

        let wounds = combat_damage(-advantage, interception_roll);
        let wound_fraction = (wounds as f32 * 0.01_f32 * 256.0).floor() as i32;
        let strength_difference = (advantage - 17) * 256 - 10 * wound_fraction;
        let exponent = ((strength_difference * 10) >> 8) as f32 / 256.0;
        let bombardment_damage = (bombardment_roll as f32 * exponent.exp()).round() as i32;
        for game in [&direct, &sim.game] {
            let aircraft = game.units.get(bomber).unwrap();
            assert_eq!(game.units.get(aa).unwrap().hp, 100);
            assert_eq!(aircraft.hp, 100 - wounds);
            assert_eq!(aircraft.attacks_remaining, 0);
            assert_eq!(aircraft.movement, c6_sim::MovementPoints::ZERO);
            assert_eq!(aircraft.activity, UnitActivity::Attacked);
            assert_eq!(game.units.get(target).unwrap().hp, 100 - bombardment_damage);
            assert_eq!(game.rng, expected_rng);
        }
    }
}

#[test]
fn city_strike_applies_attacking_alliance_bonus_and_visibility_margin() {
    let (mut r, mut g) = fixture();
    city(&mut g, 0, 0);
    let target = city(&mut g, 1, 3);
    g.cities.get_mut(target).unwrap().outer_defense.damage = 50;
    let bomber = unit(&mut g, 0, "bomber", 0);
    air::reconcile(&r, &mut g);
    printing(&mut g, PlayerId(1));
    r.units.get_mut("bomber").unwrap().bombard =
        c6_sim::tactics::city_defense_strength(&r, &g, target);
    let mut expected_rng = g.rng.clone();
    let inner_roll = 24 + expected_rng.gameplay.below(12).unwrap();
    let wall_roll = 24 + expected_rng.gameplay.below(12).unwrap();
    for (ally, enemy, advantage) in [
        (PlayerId(0), PlayerId(1), 2),
        (PlayerId(1), PlayerId(0), -3),
    ] {
        let mut sim = Simulator {
            rules: r.clone().into(),
            game: g.clone(),
        };
        military_alliance(&mut sim.game, ally, enemy);
        sim.execute(
            PlayerId(0),
            c6_sim::engine::Command::System(c6_sim::systems::SystemCommand::Air(Command::Strike {
                unit: bomber,
                target: Target::City(target),
            })),
        )
        .unwrap();
        let city = sim.game.cities.get(target).unwrap();
        let inner_damage = (combat_damage(advantage, inner_roll) + 1) / 2;
        assert_eq!(city.hp, 200 - inner_damage);
        assert_eq!(
            city.outer_defense.damage,
            50 + combat_damage(advantage, wall_roll) as u32
        );
        assert_eq!(sim.game.rng, expected_rng);
    }
}

#[test]
fn air_strike_uses_the_same_fractional_city_defense_for_both_layers() {
    let (mut rules, mut game) = fixture();
    city(&mut game, 0, 0);
    let target = city(&mut game, 1, 3);
    game.board.get_mut(PlotId(3)).unwrap().hills = true;
    game.systems.tactics.strongest_melee.insert(PlayerId(1), 50);
    let center = game.cities.get_mut(target).unwrap();
    center.hp = 190;
    center.outer_defense.damage = 50;
    rules.units.get_mut("bomber").unwrap().bombard = 46;
    let bomber = unit(&mut game, 0, "bomber", 0);
    air::reconcile(&rules, &mut game);
    game.rng.gameplay.state = 1977;
    let mut expected_rng = game.rng.clone();
    assert_eq!(
        [0; 2].map(|_| 24 + expected_rng.gameplay.below(12).unwrap()),
        [35, 35]
    );
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };

    sim.execute(
        PlayerId(0),
        c6_sim::Command::System(c6_sim::systems::SystemCommand::Air(Command::Strike {
            unit: bomber,
            target: Target::City(target),
        })),
    )
    .unwrap();
    let center = sim.game.cities.get(target).unwrap();
    assert_eq!(center.hp, 172);
    assert_eq!(center.outer_defense.damage, 86);
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn air_strike_strength_distinguishes_land_units_from_ships() {
    let (mut r, mut g) = fixture();
    city(&mut g, 0, 0);
    g.board.get_mut(PlotId(2)).unwrap().terrain = Terrain::Coast;
    r.units.get_mut("frigate").unwrap().melee = 80;
    r.units.get_mut("tank").unwrap().melee = 80;
    let ship = unit(&mut g, 1, "frigate", 2);
    let land = unit(&mut g, 1, "tank", 3);
    let mut expected_rng = g.rng.clone();
    let roll = 24 + expected_rng.gameplay.below(12).unwrap();

    for (kind, land_modifier) in [
        ("bomber", -17),
        ("jet_bomber", -17),
        ("fighter", 0),
        ("jet_fighter", 0),
    ] {
        let def = r.units.get_mut(kind).unwrap();
        if def.class == c6_sim::rules::UnitClass::AirFighter {
            def.ranged = 80;
        } else {
            def.bombard = 80;
        }
        for (target, modifier) in [(land, land_modifier), (ship, 0)] {
            let mut game = g.clone();
            let attacker = unit(&mut game, 0, kind, 0);
            air::reconcile(&r, &mut game);
            let mut sim = Simulator {
                rules: r.clone().into(),
                game,
            };
            sim.execute(PlayerId(0), order(attacker, target)).unwrap();
            assert_eq!(
                sim.game.units.get(target).unwrap().hp,
                100 - combat_damage(modifier, roll),
                "{kind} striking {}",
                sim.game.units.get(target).unwrap().kind,
            );
            assert_eq!(sim.game.rng, expected_rng);
        }
    }
}

#[test]
fn air_strikes_resolve_city_and_encampment_defense_layers_separately() {
    let (r, mut g) = fixture();
    city(&mut g, 0, 0);
    let city = city(&mut g, 1, 3);
    let plot = PlotId(2);
    let district = g.districts.insert(District {
        city,
        kind: DistrictKind::Encampment,
        plot,
        fortification: Some(Default::default()),
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(district);
    let tile = g.board.get_mut(plot).unwrap();
    tile.district = Some(district);
    tile.owner = Some(PlayerId(1));
    let center = g.board.get(PlotId(3)).unwrap().district.unwrap();
    g.rng.gameplay = c6_sim::rng::Rng::new(0);

    for (kind, modifier, wall_percent) in [
        ("biplane", -17, 50),
        ("fighter", -17, 50),
        ("p51_mustang", -17, 50),
        ("jet_fighter", -17, 50),
        ("bomber", 0, 100),
        ("jet_bomber", 0, 100),
    ] {
        for (target, site) in [
            (Target::City(city), FortifiedSiteId::City(city)),
            (
                Target::District(district),
                FortifiedSiteId::District(district),
            ),
        ] {
            for (capacity, prior_damage) in [(0, 0), (100, 0), (100, 75), (100, 97), (100, 100)] {
                let mut game = g.clone();
                if capacity == 0 {
                    game.districts
                        .get_mut(center)
                        .unwrap()
                        .buildings
                        .remove("ancient_walls");
                }
                fortifications::outer_mut(&mut game, site).unwrap().damage = prior_damage;
                let mut rules = r.clone();
                let defense = match target {
                    Target::City(id) => c6_sim::tactics::city_defense_strength(&rules, &game, id),
                    Target::District(id) => fortifications::district_defense(&rules, &game, id),
                    Target::Unit(_) | Target::Plot(_) => unreachable!(),
                };
                let def = rules.units.get_mut(kind).unwrap();
                if def.class == c6_sim::rules::UnitClass::AirFighter {
                    def.ranged = defense;
                } else {
                    def.bombard = defense;
                }
                let attacker = unit(&mut game, 0, kind, 0);
                air::reconcile(&rules, &mut game);
                let before = fortifications::site(&rules, &game, site).unwrap();
                assert_eq!(before.capacity, capacity);
                let mut expected_rng = game.rng.clone();
                let inner_roll = 24 + expected_rng.gameplay.below(12).unwrap();
                let wall_roll = 24 + expected_rng.gameplay.below(12).unwrap();
                let raw_inner = combat_damage(modifier, inner_roll);
                let (outer, inner) = if prior_damage == capacity {
                    (0, raw_inner.min(before.inner_max))
                } else {
                    let raw_outer = combat_damage(modifier, wall_roll);
                    let wall_protection = (256 * before.remaining / capacity) as i32;
                    (
                        (raw_outer.min(before.inner_max) * wall_percent / 100) as u32,
                        (raw_inner - raw_inner * wall_protection / 256).clamp(1, before.inner_max),
                    )
                };
                let mut sim = Simulator {
                    rules: rules.into(),
                    game,
                };
                sim.execute(
                    PlayerId(0),
                    c6_sim::engine::Command::System(c6_sim::systems::SystemCommand::Air(
                        Command::Strike {
                            unit: attacker,
                            target,
                        },
                    )),
                )
                .unwrap();
                let after = fortifications::site(&sim.rules, &sim.game, site).unwrap();
                let case = format!(
                    "{kind} striking {target:?} with {prior_damage}/{capacity} wall damage"
                );
                assert_eq!(
                    after.damage,
                    prior_damage + outer.min(before.remaining),
                    "{case}"
                );
                assert_eq!(after.inner_hp, before.inner_hp - inner, "{case}");
                assert_eq!(after.last_damage_turn, Some(sim.game.turn), "{case}");
                assert_eq!(sim.game.rng, expected_rng, "{case}");
            }
        }
    }
}

#[test]
fn dogfight_discovery_execution_and_snapshot_state() {
    let (mut r, mut g) = fixture();
    city(&mut g, 0, 0);
    city(&mut g, 1, 4);
    let a = unit(&mut g, 0, "fighter", 0);
    let d = unit(&mut g, 1, "fighter", 4);
    air::reconcile(&r, &mut g);
    patrol(&mut g, d, 3);
    // Ranged strength must not drive a dogfight, and no base information is exposed.
    r.units.get_mut("fighter").unwrap().ranged = 1000;
    let before = g.rng.clone();
    let cmd = c6_sim::Command::System(c6_sim::systems::SystemCommand::Air(Command::Strike {
        unit: a,
        target: Target::Plot(PlotId(3)),
    }));
    assert!(advertised(&r, &g, &cmd));
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    assert!(
        view.air_options(a)
            .iter()
            .any(|family| family.choices.contains(&cmd))
    );
    let defender = view.entity_knowledge().unwrap().units.current(d).unwrap();
    assert!(defender.patrolling);
    assert_eq!(defender.plot, PlotId(3));
    assert!(view.owned_unit(d).is_none());
    assert_eq!(before, sim.game.rng);
    sim.execute(PlayerId(0), cmd).unwrap();
    for id in [a, d] {
        assert!(sim.game.units.get(id).unwrap().hp < 100);
    }
    assert_eq!(sim.game.units.get(a).unwrap().attacks_remaining, 0);
    assert_eq!(sim.game.rng.map, before.map);
    assert_eq!(sim.game.rng.policy, before.policy);
    let mut expected = before.gameplay;
    for _ in 0..2 {
        expected.below(12).unwrap();
    }
    assert_eq!(sim.game.rng.gameplay, expected);
    // Restore the same pre-encounter input via serialized authoritative state.
    let saved = serde_json::to_vec(&sim.game).unwrap();
    let restored: Game = serde_json::from_slice(&saved).unwrap();
    assert_eq!(restored.rng, sim.game.rng);
    assert_eq!(restored.systems.air.aircraft, sim.game.systems.air.aircraft);
}
#[test]
fn stock_ground_ranged_selects_surface_defender_on_an_air_patrol_plot() {
    use c6_sim::engine::{AttackMode, AttackTarget, Command};

    let (r, mut g) = fixture();
    city(&mut g, 1, 4);
    let a = unit(&mut g, 0, "archer", 1);
    let d = unit(&mut g, 1, "fighter", 4);
    air::reconcile(&r, &mut g);
    patrol(&mut g, d, 2);
    let cmd = |target| Command::Attack {
        mode: AttackMode::Ranged,
        attacker: a,
        target,
    };
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let before = sim.snapshot_json().unwrap();
    let plot_order = cmd(AttackTarget::Plot(PlotId(2)));
    let patrol_order = cmd(AttackTarget::Unit(d));
    for rejected in [&plot_order, &patrol_order] {
        assert!(!advertised(&sim.rules, &sim.game, rejected));
        assert!(sim.validate(PlayerId(0), rejected).is_err());
        assert!(sim.execute(PlayerId(0), rejected.clone()).is_err());
    }
    assert_eq!(sim.snapshot_json().unwrap(), before);

    let defender = unit(&mut sim.game, 1, "warrior", 2);
    assert!(advertised(&sim.rules, &sim.game, &plot_order));
    assert!(!advertised(&sim.rules, &sim.game, &patrol_order));
    sim.execute(PlayerId(0), plot_order).unwrap();
    assert!(sim.game.units.get(defender).unwrap().hp < 100);
    assert_eq!(sim.game.units.get(d).unwrap().hp, 100);
}
#[test]
fn fighter_and_aa_are_distinct_and_depleted_patrol_intercepts_repeatedly() {
    let (mut r, mut g) = fixture();
    // Mild defense keeps the bomber and fighter alive through two attempts.
    r.units.get_mut("bomber").unwrap().melee = 110;
    r.units.get_mut("fighter").unwrap().melee = 100;
    city(&mut g, 0, 0);
    city(&mut g, 1, 4);
    let a = unit(&mut g, 0, "bomber", 0);
    let d = unit(&mut g, 1, "fighter", 4);
    let target = unit(&mut g, 1, "tank", 3);
    unit(&mut g, 1, "anti_air_gun", 2);
    air::reconcile(&r, &mut g);
    patrol(&mut g, d, 3);
    g.units.get_mut(d).unwrap().movement = c6_sim::MovementPoints::ZERO;
    g.units.get_mut(d).unwrap().attacks_remaining = 0;
    let mut sim = c6_sim::engine::Simulator {
        rules: r.into(),
        game: g,
    };
    let before = sim.game.rng.clone();
    sim.execute(PlayerId(0), order(a, target)).unwrap();
    let mut expected = before.gameplay;
    // Fighter damage, reciprocal fighter damage, AA damage, and bomber strike.
    for _ in 0..4 {
        expected.below(12).unwrap();
    }
    assert_eq!(sim.game.rng.gameplay, expected);
    let hp = sim.game.units.get(d).unwrap().hp;
    assert!(hp < 100);
    let u = sim.game.units.get_mut(a).unwrap();
    u.hp = 100;
    u.movement = c6_sim::MovementPoints::ONE;
    u.attacks_remaining = 1;
    sim.execute(PlayerId(0), order(a, target)).unwrap();
    assert!(sim.game.units.get(d).is_none_or(|u| u.hp < hp));
    assert_eq!(sim.game.units.get(a).unwrap().attacks_remaining, 0);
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
fn stronger_visible_patrol_wins_unit_selection_until_it_occupies_a_city() {
    let (mut r, mut g) = fixture();
    r.units.get_mut("fighter").unwrap().melee = 95;
    city(&mut g, 0, 0);
    city(&mut g, 1, 4);
    let a = unit(&mut g, 0, "fighter", 0);
    let b = unit(&mut g, 0, "bomber", 0);
    // Give bomber its own base slot.
    city(&mut g, 0, 1);
    g.units.get_mut(b).unwrap().plot = PlotId(1);
    let d = unit(&mut g, 1, "fighter", 4);
    let target = unit(&mut g, 1, "tank", 3);
    air::reconcile(&r, &mut g);
    patrol(&mut g, d, 3);
    assert!(!advertised(&r, &g, &order(a, target)));
    assert!(advertised(&r, &g, &order(a, d)));
    assert!(advertised(&r, &g, &order(b, target)));
    assert!(!advertised(&r, &g, &order(b, d)));
    patrol(&mut g, d, 4);
    assert!(!advertised(&r, &g, &order(a, d)));
    let before = serde_json::to_string(&g).unwrap();
    let mut sim = c6_sim::engine::Simulator {
        rules: r.into(),
        game: g,
    };
    let actor = PlayerId(0);
    let strike = Command::Strike {
        unit: a,
        target: Target::Unit(d),
    };
    let engine_order = order(a, d);
    let message = "The specified target is not the selected Air Attack defender";
    let error = c6_sim::engine::Error::Invalid(message.into());
    assert_eq!(
        air::validate(&sim.rules, &sim.game, actor, &strike),
        Err(message.into())
    );
    assert_eq!(sim.validate(actor, &engine_order), Err(error.clone()));
    assert_eq!(sim.execute(actor, engine_order).unwrap_err(), error);
    assert_eq!(
        air::apply(&sim.rules, &mut sim.game, actor, strike),
        [message]
    );
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);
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
fn dogfight_reciprocal_death_uses_each_killer_once() {
    let (r, mut g) = fixture();
    city(&mut g, 0, 0);
    city(&mut g, 1, 4);
    let a = unit(&mut g, 0, "fighter", 0);
    let d = unit(&mut g, 1, "fighter", 4);
    air::reconcile(&r, &mut g);
    patrol(&mut g, d, 3);
    g.units.get_mut(a).unwrap().hp = 1;
    g.units.get_mut(d).unwrap().hp = 1;
    let mut sim = c6_sim::engine::Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(PlayerId(0), order(a, d)).unwrap();
    assert!(!sim.game.units.contains(a) && !sim.game.units.contains(d));
    for owner in [PlayerId(0), PlayerId(1)] {
        let history = &sim.game.systems.research_boosts.players[&owner];
        assert_eq!(
            history.counters[&c6_sim::research_boosts::Historical::FighterKill],
            1
        );
    }
    assert!(!sim.game.systems.air.aircraft.contains_key(&a));
    assert!(!sim.game.systems.air.aircraft.contains_key(&d));
}
#[test]
fn authored_naval_fire_can_target_a_patrol_while_stock_naval_fire_rejects() {
    let (r, mut g) = fixture();
    city(&mut g, 1, 4);
    let a = unit(&mut g, 0, "battleship", 1);
    let d = unit(&mut g, 1, "fighter", 4);
    air::reconcile(&r, &mut g);
    patrol(&mut g, d, 2);
    g.board.get_mut(PlotId(2)).unwrap().terrain = Terrain::Coast;
    let cmd = c6_sim::engine::Command::Attack {
        mode: c6_sim::engine::AttackMode::Ranged,
        attacker: a,
        target: c6_sim::engine::AttackTarget::Unit(d),
    };
    let mut sim = c6_sim::engine::Simulator {
        rules: r.into(),
        game: g,
    };
    assert!(!advertised(&sim.rules, &sim.game, &cmd));
    assert!(sim.validate(PlayerId(0), &cmd).is_err());
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(PlayerId(0), cmd.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    std::sync::Arc::make_mut(&mut sim.rules).id = "authored".into();
    sim.game.ruleset_id = sim.rules.id.clone();
    assert!(advertised(&sim.rules, &sim.game, &cmd));
    sim.execute(PlayerId(0), cmd).unwrap();
    assert!(sim.game.units.get(d).unwrap().hp < 100);
    assert_eq!(sim.game.units.get(a).unwrap().hp, 100);
}
#[test]
fn strongest_interceptor_and_same_category_support_are_deterministic() {
    let (mut r, mut g) = fixture();
    r.units.get_mut("bomber").unwrap().melee = 110;
    city(&mut g, 0, 0);
    city(&mut g, 1, 4);
    city(&mut g, 1, 5);
    let a = unit(&mut g, 0, "bomber", 0);
    let weak = unit(&mut g, 1, "biplane", 4);
    let strong = unit(&mut g, 1, "fighter", 5);
    let target = unit(&mut g, 1, "tank", 3);
    air::reconcile(&r, &mut g);
    patrol(&mut g, weak, 2);
    patrol(&mut g, strong, 3);
    let mut without = g.clone();
    without.systems.air.aircraft.get_mut(&weak).unwrap().patrol = None;
    without.units.get_mut(weak).unwrap().plot = PlotId(4);
    let mut baseline = c6_sim::engine::Simulator {
        rules: r.clone().into(),
        game: without,
    };
    baseline.execute(PlayerId(0), order(a, target)).unwrap();
    let mut sim = c6_sim::engine::Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(PlayerId(0), order(a, target)).unwrap();
    assert_eq!(sim.game.units.get(weak).unwrap().hp, 100);
    assert!(sim.game.units.get(strong).unwrap().hp < 100);
    assert!(sim.game.units.get(a).unwrap().hp < baseline.game.units.get(a).unwrap().hp);
}
#[test]
fn patrol_requires_more_than_open_borders_or_a_legacy_alliance_flag() {
    let (r, mut g) = fixture();
    city(&mut g, 0, 0);
    let a = unit(&mut g, 0, "fighter", 0);
    air::reconcile(&r, &mut g);
    g.board.get_mut(PlotId(2)).unwrap().owner = Some(PlayerId(2));
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .known_plots
        .insert(PlotId(2), g.board.get(PlotId(2)).unwrap().clone());
    assert!(c6_sim::diplomacy::has_open_borders(
        &r,
        &g,
        PlayerId(2),
        PlayerId(0)
    ));
    let cmd = Command::Patrol {
        unit: a,
        plot: PlotId(2),
    };
    let before = g.rng.clone();
    let order = c6_sim::Command::System(c6_sim::systems::SystemCommand::Air(cmd.clone()));
    for legacy_flag in [false, true] {
        g.diplomacy.relation_mut(PlayerId(0), PlayerId(2)).alliance = legacy_flag;
        assert!(air::validate(&r, &g, PlayerId(0), &cmd).is_err());
        assert!(!advertised(&r, &g, &order));
    }
    assert_eq!(g.rng, before);
    let neutral = Command::Patrol {
        unit: a,
        plot: PlotId(3),
    };
    assert!(air::validate(&r, &g, PlayerId(0), &neutral).is_ok());
}
#[test]
fn low_health_surviving_bomber_keeps_ordinary_strike_and_uses_bombard() {
    let (mut r, mut g) = fixture();
    city(&mut g, 0, 0);
    let a = unit(&mut g, 0, "bomber", 0);
    let target = unit(&mut g, 1, "tank", 3);
    r.units.get_mut("bomber").unwrap().ranged = 1;
    air::reconcile(&r, &mut g);
    g.units.get_mut(a).unwrap().hp = 20;
    let mut sim = c6_sim::engine::Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(PlayerId(0), order(a, target)).unwrap();
    assert!(sim.game.units.get(target).unwrap().hp < 100);
    assert!(sim.game.units.get(target).unwrap().hp > 0);
    assert_eq!(sim.game.units.get(a).unwrap().hp, 20);
}
fn aa_fixture() -> (Ruleset, Game, UnitId, UnitId, UnitId) {
    let (mut r, mut g) = fixture();
    r.units.get_mut("bomber").unwrap().melee = 110;
    city(&mut g, 0, 0);
    let bomber = unit(&mut g, 0, "bomber", 0);
    let target = unit(&mut g, 1, "tank", 3);
    let aa = unit(&mut g, 1, "mobile_sam", 3);
    air::reconcile(&r, &mut g);
    (r, g, bomber, target, aa)
}
fn bomber_hp_after(r: &Ruleset, g: Game, bomber: UnitId, target: UnitId) -> i32 {
    let mut sim = c6_sim::engine::Simulator {
        rules: r.clone().into(),
        game: g,
    };
    sim.execute(PlayerId(0), order(bomber, target)).unwrap();
    sim.game.units.get(bomber).unwrap().hp
}
#[test]
fn aa_support_is_same_owner_adjacent_and_embarked_units_only_support() {
    let (r, g, bomber, target, _) = aa_fixture();
    let baseline = bomber_hp_after(&r, g.clone(), bomber, target);
    // A foreign owner's AA cannot inflate the stronger interceptor.
    let mut foreign = g.clone();
    unit(&mut foreign, 2, "anti_air_gun", 2);
    assert_eq!(bomber_hp_after(&r, foreign, bomber, target), baseline);
    // Same-hex AA does not provide adjacency support.
    let mut same_hex = g.clone();
    unit(&mut same_hex, 1, "anti_air_gun", 3);
    assert_eq!(bomber_hp_after(&r, same_hex, bomber, target), baseline);
    let mut embarked = g.clone();
    let helper = unit(&mut embarked, 1, "anti_air_gun", 2);
    embarked.units.get_mut(helper).unwrap().embarked = true;
    assert!(bomber_hp_after(&r, embarked, bomber, target) < baseline);
    // Without a non-embarked AA, no AA encounter can begin.
    let mut alone = g;
    let main = alone
        .units
        .iter()
        .find(|(_, u)| u.kind == "mobile_sam")
        .unwrap()
        .0;
    alone.units.get_mut(main).unwrap().embarked = true;
    assert_eq!(bomber_hp_after(&r, alone, bomber, target), 100);
}
#[test]
fn stock_anti_air_ranks_without_adjacency_support() {
    let (r, mut g, bomber, target, main) = aa_fixture();
    // Support raises the 90-strength Destroyer's attack above the Mobile SAM's
    // 100, but it does not affect the ranking between the two center units.
    let naval = unit(&mut g, 2, "destroyer", 3);
    let adjacent: Vec<_> = g.board.neighbors(PlotId(3)).into_iter().take(3).collect();
    for plot in adjacent {
        let helper = unit(&mut g, 2, "anti_air_gun", plot.0);
        g.units.get_mut(helper).unwrap().embarked = true;
    }
    let mut naval_only = g.clone();
    naval_only.units.get_mut(main).unwrap().embarked = true;
    let naval_result = bomber_hp_after(&r, naval_only, bomber, target);
    let mut sam_only = g.clone();
    sam_only.units.get_mut(naval).unwrap().embarked = true;
    let sam_result = bomber_hp_after(&r, sam_only, bomber, target);
    assert!(naval_result < sam_result);
    let mut sim = c6_sim::engine::Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(PlayerId(0), order(bomber, target)).unwrap();
    assert_eq!(sim.game.units.get(bomber).unwrap().hp, sam_result);
    assert_eq!(sim.game.units.get(naval).unwrap().experience, 0);
    assert_eq!(sim.game.units.get(main).unwrap().experience, 0);
}
#[test]
fn directly_targeted_aa_shares_support_and_gdr_upgrade_strength() {
    let (r, mut g, bomber, tank, aa) = aa_fixture();
    g.units.get_mut(aa).unwrap().kind = "destroyer".into();
    g.units.get_mut(tank).unwrap().plot = PlotId(4);
    let target_hp = |game: Game| {
        let mut sim = c6_sim::engine::Simulator {
            rules: r.clone().into(),
            game,
        };
        sim.execute(PlayerId(0), order(bomber, aa)).unwrap();
        sim.game.units.get(aa).unwrap().hp
    };
    let baseline = target_hp(g.clone());
    let mut support = g.clone();
    let helper = unit(&mut support, 1, "anti_air_gun", 2);
    support.units.get_mut(helper).unwrap().embarked = true;
    assert!(target_hp(support) > baseline);
    let mut foreign = g.clone();
    let helper = unit(&mut foreign, 2, "anti_air_gun", 2);
    foreign.units.get_mut(helper).unwrap().embarked = true;
    assert_eq!(target_hp(foreign), baseline);
    let mut same_hex = g.clone();
    let helper = unit(&mut same_hex, 1, "anti_air_gun", 3);
    same_hex.units.get_mut(helper).unwrap().embarked = true;
    assert_eq!(target_hp(same_hex), baseline);
    // The upgraded GDR must strengthen both its interception and direct defense.
    let (mut r, mut g, bomber, target, _) = aa_fixture();
    let gdr = unit(&mut g, 1, "giant_death_robot", 3);
    g.units.get_mut(target).unwrap().plot = PlotId(4);
    r.units.get_mut("bomber").unwrap().melee = 130;
    r.units.get_mut("bomber").unwrap().bombard = 100;
    for embarked in [false, true] {
        let mut base = g.clone();
        if embarked {
            base.units.get_mut(gdr).unwrap().embarked = true;
            base.board.get_mut(PlotId(3)).unwrap().terrain = Terrain::Coast;
        }
        let mut upgraded = base.clone();
        upgraded
            .players
            .get_mut(PlayerId(1))
            .unwrap()
            .technologies
            .insert("advanced_ai".into());
        let mut low = c6_sim::engine::Simulator {
            rules: r.clone().into(),
            game: base,
        };
        let mut high = c6_sim::engine::Simulator {
            rules: r.clone().into(),
            game: upgraded,
        };
        low.execute(PlayerId(0), order(bomber, gdr)).unwrap();
        high.execute(PlayerId(0), order(bomber, gdr)).unwrap();
        assert!(high.game.units.get(gdr).unwrap().hp > low.game.units.get(gdr).unwrap().hp);
        let high_bomber_hp = high.game.units.get(bomber).map_or(0, |unit| unit.hp);
        assert!(high_bomber_hp < low.game.units.get(bomber).unwrap().hp);
        assert_eq!(high.game.units.get(target).unwrap().hp, 100);
    }
}

#[test]
fn authored_interception_diverts_direct_dogfight_from_intended_patrol() {
    let (mut r, mut g) = fixture();
    r.id = "authored-air-combat".into();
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
    assert_eq!(sim.game.units.get(intended).unwrap().hp, 100);
    assert!(sim.game.units.get(interceptor).unwrap().hp < 100);
    let attacker = sim.game.units.get(attacker).unwrap();
    let mut expected = before;
    let interception_roll = 24 + expected.gameplay.below(12).unwrap();
    assert_eq!(attacker.hp, 100 - combat_damage(10, interception_roll));
    assert_eq!(attacker.attacks_remaining, 0);
    assert_eq!(attacker.movement, c6_sim::MovementPoints::ZERO);
    // The intended target is excluded from interception and cannot support
    // the other fighter. The remaining draw is for reciprocal damage.
    expected.gameplay.below(12).unwrap();
    assert_eq!(sim.game.rng, expected);
}
