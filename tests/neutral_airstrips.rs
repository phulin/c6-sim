use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
use c6_sim::{
    Simulator,
    air::{self, Base, Command, Target},
    content::stock_ruleset,
    engine::Currency,
    ids::*,
    model::*,
    player_view::ConstructionMethod,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    tactics::{self, EngineerWork, PillageTarget},
};
fn fixture() -> (Ruleset, Game) {
    let mut r = stock_ruleset();
    air::install_rules(&mut r);
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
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
fn simulator(rules: &Ruleset, game: &Game) -> Simulator {
    Simulator {
        rules: rules.clone().into(),
        game: game.clone(),
    }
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
fn act(r: &Ruleset, g: &mut Game, c: Command) {
    air::validate(r, g, PlayerId(0), &c).unwrap();
    air::apply(r, g, PlayerId(0), c);
}

fn engineer(r: &Ruleset, g: &mut Game, owner: u32, plot: u32, work: EngineerWork) -> UnitId {
    let id = unit(g, owner, "military_engineer", plot);
    g.players
        .get_mut(PlayerId(owner))
        .unwrap()
        .technologies
        .extend(["siege_tactics".into(), "flight".into()]);
    let cmd = tactics::Command::Engineer { unit: id, work };
    tactics::validate(r, g, PlayerId(owner), &cmd).unwrap();
    tactics::apply(r, g, PlayerId(owner), cmd);
    id
}

#[test]
fn stock_airstrip_rebase_uses_builder_ownership_and_hides_unknown_sites() {
    use c6_sim::engine::Command as Core;

    let (r, mut g) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let plot = PlotId(3);
    let base = Base::Airstrip(plot);
    city(&mut g, actor.0, 0);
    city(&mut g, rival.0, 4);
    let fighter = unit(&mut g, actor.0, "fighter", 0);
    let foreign = unit(&mut g, rival.0, "fighter", 4);
    engineer(&r, &mut g, actor.0, plot.0, EngineerWork::Airstrip);
    air::reconcile(&r, &mut g);
    assert!(g.board.get(plot).unwrap().owner.is_none());
    assert_eq!(air::base_info(&r, &g, base), Some((Some(actor), plot, 3)));
    let command = Command::Rebase {
        unit: fighter,
        base,
    };
    let order = Core::System(c6_sim::systems::SystemCommand::Air(command.clone()));
    assert!(air::validate(&r, &g, actor, &command).is_ok());
    assert!(
        air::validate(
            &r,
            &g,
            rival,
            &Command::Rebase {
                unit: foreign,
                base
            }
        )
        .is_err()
    );
    assert!(
        simulator(&r, &g)
            .player_view()
            .unwrap()
            .air_options(fighter)
            .iter()
            .any(|family| { family.choices.contains(&order) })
    );

    let tile = g.board.get(plot).unwrap().clone();
    let player = g.players.get_mut(actor).unwrap();
    player.visible.remove(&plot);
    player.known_plots.remove(&plot);
    assert!(
        !simulator(&r, &g)
            .player_view()
            .unwrap()
            .allows(&order)
            .unwrap()
    );
    assert!(air::validate(&r, &g, actor, &command).is_err());
    g.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(plot, tile);
    let mut sim = simulator(&r, &g);
    let view = sim.player_view().unwrap();
    assert!(view.allows(&order).unwrap());
    assert!(
        !view
            .air_options(fighter)
            .iter()
            .any(|family| family.choices.contains(&order))
    );
    let before = sim.game.rng.clone();
    sim.execute(actor, order).unwrap();
    assert_eq!(sim.game.rng, before);
    assert_eq!(sim.game.systems.air.aircraft[&fighter].base, base);
    assert_eq!(sim.game.units.get(fighter).unwrap().plot, plot);
    let round: Game = serde_json::from_slice(&serde_json::to_vec(&sim.game).unwrap()).unwrap();
    assert_eq!(
        air::base_info(&r, &round, base),
        Some((Some(actor), plot, 3))
    );
}

#[test]
fn stock_pillaged_airstrip_can_pair_aircraft_before_owner_sweep_and_capture() {
    let (r, mut g) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    city(&mut g, actor.0, 0);
    city(&mut g, rival.0, 4);
    let plane = unit(&mut g, actor.0, "fighter", 0);
    let carrier = unit(&mut g, actor.0, "aircraft_carrier", 2);
    let plot = PlotId(3);
    let base = Base::Airstrip(plot);
    engineer(&r, &mut g, actor.0, plot.0, EngineerWork::Airstrip);
    g.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    air::reconcile(&r, &mut g);
    let rebase = Command::Rebase { unit: plane, base };
    let order =
        c6_sim::engine::Command::System(c6_sim::systems::SystemCommand::Air(rebase.clone()));
    let sim = simulator(&r, &g);
    let view = sim.player_view().unwrap();
    assert!(view.allows(&order).unwrap());
    assert!(
        !view
            .air_options(plane)
            .iter()
            .any(|family| family.choices.contains(&order))
    );
    act(&r, &mut g, rebase);
    assert_eq!(g.systems.air.aircraft[&plane].base, base);
    air::validate_state(&r, &g).unwrap();

    unit(&mut g, rival.0, "warrior", plot.0);
    air::on_player_turn(&r, &mut g, rival);
    assert_eq!(g.systems.air.aircraft[&plane].base, base);
    assert_eq!(g.systems.air.airstrip_owners[&plot], actor);
    air::on_player_turn(&r, &mut g, actor);
    assert_eq!(g.systems.air.aircraft[&plane].base, Base::Carrier(carrier));
    assert_eq!(g.units.get(plane).unwrap().plot, PlotId(2));
    assert_eq!(air::base_info(&r, &g, base), Some((Some(rival), plot, 3)));
    assert!(g.board.get(plot).unwrap().owner.is_none());
    air::validate_state(&r, &g).unwrap();
}

#[test]
fn stock_airstrip_rebase_occupation_uses_the_improvement_ordinal_plot() {
    let (r, mut g) = fixture();
    let actor = PlayerId(0);
    city(&mut g, actor.0, 0);
    let unit_id = unit(&mut g, actor.0, "fighter", 0);
    let plot = PlotId(3);
    engineer(&r, &mut g, actor.0, plot.0, EngineerWork::Airstrip);
    air::reconcile(&r, &mut g);
    let command = Command::Rebase {
        unit: unit_id,
        base: Base::Airstrip(plot),
    };
    let order =
        c6_sim::engine::Command::System(c6_sim::systems::SystemCommand::Air(command.clone()));
    let ordinal_plot = PlotId(13);
    unit(&mut g, 1, "warrior", ordinal_plot.0);
    let check = |game: &Game, allowed| {
        assert_eq!(air::validate(&r, game, actor, &command).is_ok(), allowed);
        let sim = simulator(&r, game);
        let view = sim.player_view().unwrap();
        assert_eq!(view.allows(&order).unwrap(), allowed);
        assert_eq!(
            view.air_options(unit_id)
                .iter()
                .any(|family| family.choices.contains(&order)),
            allowed
        );
    };
    check(&g, true);
    let tile = g.board.get_mut(ordinal_plot).unwrap();
    tile.owner = Some(actor);
    tile.improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    check(&g, false);
    g.board.get_mut(ordinal_plot).unwrap().owner = Some(PlayerId(1));
    check(&g, true);
}

#[test]
fn neutral_and_owned_construction_foreign_rejection_and_fort_defense() {
    let (r, mut g) = fixture();
    let before = g.rng.clone();
    let worker = engineer(&r, &mut g, 0, 1, EngineerWork::Fort);
    assert_eq!(g.board.get(PlotId(1)).unwrap().owner, None);
    assert_eq!(g.units.get(worker).unwrap().charges, 2);
    let defender = unit(&mut g, 1, "warrior", 1);
    assert_eq!(tactics::fort_defense_bonus(&g, PlotId(1)), 4);
    assert_eq!(tactics::fortification_bonus(&r, &g, defender), 0);
    g.board.get_mut(PlotId(2)).unwrap().owner = Some(PlayerId(0));
    engineer(&r, &mut g, 0, 2, EngineerWork::Airstrip);
    assert_eq!(
        air::base_info(&r, &g, Base::Airstrip(PlotId(2))).unwrap(),
        (Some(PlayerId(0)), PlotId(2), 3)
    );
    let id = unit(&mut g, 0, "military_engineer", 3);
    g.board.get_mut(PlotId(3)).unwrap().owner = Some(PlayerId(1));
    for work in [
        EngineerWork::Fort,
        EngineerWork::Airstrip,
        EngineerWork::MissileSilo,
    ] {
        assert!(
            tactics::validate(
                &r,
                &g,
                PlayerId(0),
                &tactics::Command::Engineer { unit: id, work }
            )
            .is_err()
        );
    }
    assert_eq!(before, g.rng);
}
#[test]
fn neutral_rebase_strike_capacity_and_snapshot() {
    let (r, mut g) = fixture();
    engineer(&r, &mut g, 0, 3, EngineerWork::Airstrip);
    city(&mut g, 0, 0);
    let plane = unit(&mut g, 0, "bomber", 0);
    let enemy = unit(&mut g, 1, "warrior", 5);
    air::reconcile(&r, &mut g);
    act(
        &r,
        &mut g,
        Command::Rebase {
            unit: plane,
            base: Base::Airstrip(PlotId(3)),
        },
    );
    assert_eq!(g.board.get(PlotId(3)).unwrap().owner, None);
    g.units.get_mut(plane).unwrap().movement = c6_sim::MovementPoints::from_whole(10);
    act(
        &r,
        &mut g,
        Command::Strike {
            unit: plane,
            target: Target::Unit(enemy),
        },
    );
    assert!(g.units.get(enemy).is_none_or(|u| u.hp < 100));
    unit(&mut g, 0, "fighter", 3);
    unit(&mut g, 0, "fighter", 3);
    air::reconcile(&r, &mut g);
    assert!(!air::can_deploy(&r, &g, PlayerId(0), PlotId(3)));
    air::validate_state(&r, &g).unwrap();
    let round: Game = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(&round.systems.air).unwrap(),
        serde_json::to_value(&g.systems.air).unwrap()
    );
    air::validate_state(&r, &round).unwrap();
}
#[test]
fn airstrip_capacity_is_reserved_for_the_builder_even_at_peace() {
    let (r, mut g) = fixture();
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = false;
    engineer(&r, &mut g, 0, 3, EngineerWork::Airstrip);
    let a = unit(&mut g, 0, "fighter", 3);
    let b = unit(&mut g, 1, "fighter", 3);
    unit(&mut g, 0, "fighter", 3);
    let excess = unit(&mut g, 1, "fighter", 3);
    air::reconcile(&r, &mut g);
    assert!(g.units.contains(a));
    assert!(!g.units.contains(b));
    assert!(!g.units.contains(excess));
    assert!(!air::can_deploy(&r, &g, PlayerId(1), PlotId(3)));
    air::validate_state(&r, &g).unwrap();
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    assert!(air::base_access(
        &r,
        &g,
        PlayerId(0),
        Base::Airstrip(PlotId(3))
    ));
    assert!(!air::base_access(
        &r,
        &g,
        PlayerId(1),
        Base::Airstrip(PlotId(3))
    ));
    air::reconcile(&r, &mut g);
    air::validate_state(&r, &g).unwrap();
}

#[test]
fn construction_deployment_does_not_treat_neutral_airstrip_as_recruitment_infrastructure() {
    let (r, mut g) = fixture();
    let actor = PlayerId(0);
    let center = PlotId(0);
    let strip = g.board.neighbors(center)[0];
    let home = city(&mut g, actor.0, center.0);
    engineer(&r, &mut g, actor.0, strip.0, EngineerWork::Airstrip);
    let fighter = unit(&mut g, actor.0, "fighter", center.0);
    air::reconcile(&r, &mut g);
    assert_eq!(g.systems.air.aircraft[&fighter].base, Base::City(home));
    let blocker = unit(&mut g, 1, "warrior", strip.0);
    let player = g.players.get_mut(actor).unwrap();
    player.technologies.insert("advanced_flight".into());
    player.resources.insert("aluminum".into(), 100);
    player.gold.set_cents(10_000);

    let assert_no_recruitment = |game: &Game| {
        let sim = simulator(&r, game);
        let view = sim.player_view().unwrap();
        let production = Production::Unit("fighter".into());
        assert_eq!(
            view.assess_construction(
                home,
                &production,
                ConstructionMethod::Purchase(Currency::Gold)
            )
            .unwrap_err(),
            "aircraft training requires an operational Aerodrome in this city"
        );
        assert_eq!(
            c6_sim::query::deployment_plot(&r, game, home, "fighter"),
            None
        );
    };
    assert!(!air::can_deploy(&r, &g, actor, strip));
    assert_no_recruitment(&g);

    g.units.get_mut(blocker).unwrap().plot = g.board.ids().last().unwrap();
    assert!(air::can_deploy(&r, &g, actor, strip));
    assert_no_recruitment(&g);

    act(
        &r,
        &mut g,
        Command::Rebase {
            unit: fighter,
            base: Base::Airstrip(strip),
        },
    );
    assert!(air::can_deploy(&r, &g, actor, center));
    assert_no_recruitment(&g);
}

#[test]
fn hostile_surface_occupation_closes_airstrip_access_without_rebasing_existing_aircraft() {
    let (r, mut g) = fixture();
    city(&mut g, 0, 0);
    engineer(&r, &mut g, 0, 3, EngineerWork::Airstrip);
    let a = unit(&mut g, 0, "fighter", 3);
    unit(&mut g, 1, "military_engineer", 3);
    air::reconcile(&r, &mut g);
    assert!(g.units.contains(a));
    unit(&mut g, 1, "warrior", 3);
    assert!(!air::base_access(
        &r,
        &g,
        PlayerId(0),
        Base::Airstrip(PlotId(3))
    ));
    air::reconcile(&r, &mut g);
    assert_eq!(g.systems.air.aircraft[&a].base, Base::Airstrip(PlotId(3)));
    air::validate_state(&r, &g).unwrap();
}
#[test]
fn annexation_pillage_removal_and_repair_preserve_access_and_rng() {
    for cause in 0..3 {
        let (r, mut g) = fixture();
        city(&mut g, 0, 0);
        engineer(&r, &mut g, 0, 3, EngineerWork::Airstrip);
        let a = unit(&mut g, 0, "fighter", 3);
        air::reconcile(&r, &mut g);
        let before = g.rng.clone();
        match cause {
            0 => g.board.get_mut(PlotId(3)).unwrap().owner = Some(PlayerId(1)),
            1 => {
                g.board
                    .get_mut(PlotId(3))
                    .unwrap()
                    .improvement
                    .as_mut()
                    .unwrap()
                    .pillaged = true;
            }
            _ => g.board.get_mut(PlotId(3)).unwrap().improvement = None,
        }
        air::reconcile(&r, &mut g);
        assert_eq!(g.systems.air.aircraft[&a].base, Base::Airstrip(PlotId(3)));
        assert_eq!(
            air::base_access(&r, &g, PlayerId(0), Base::Airstrip(PlotId(3))),
            cause == 0
        );
        air::validate_state(&r, &g).unwrap();
        assert_eq!(before, g.rng);
    }
    let (r, mut g) = fixture();
    engineer(&r, &mut g, 0, 3, EngineerWork::Airstrip);
    let raider = unit(&mut g, 1, "warrior", 3);
    let cmd = tactics::Command::Pillage {
        unit: raider,
        target: PillageTarget::Improvement,
    };
    tactics::validate(&r, &g, PlayerId(1), &cmd).unwrap();
    tactics::apply(&r, &mut g, PlayerId(1), cmd);
    let worker = unit(&mut g, 0, "military_engineer", 3);
    let cmd = tactics::Command::Repair {
        unit: worker,
        target: PillageTarget::Improvement,
    };
    tactics::validate(&r, &g, PlayerId(0), &cmd).unwrap();
    tactics::apply(&r, &mut g, PlayerId(0), cmd);
    assert!(
        !g.board
            .get(PlotId(3))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
}
#[test]
fn offered_neutral_construction_and_rebase_are_admitted_and_pure() {
    let (r, mut g) = fixture();
    let worker = unit(&mut g, 0, "military_engineer", 3);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .extend(["flight".into(), "siege_tactics".into()]);
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let before = serde_json::to_vec(&sim.game).unwrap();
    let offered = sim.player_view().unwrap().tactical_options(worker);
    for work in [EngineerWork::Fort, EngineerWork::Airstrip] {
        let cmd = tactics::Command::Engineer { unit: worker, work };
        let order = c6_sim::Command::System(c6_sim::systems::SystemCommand::Tactics(cmd.clone()));
        assert!(offered.iter().any(|family| family.choices.contains(&order)));
        tactics::validate(&sim.rules, &sim.game, PlayerId(0), &cmd).unwrap();
    }
    assert_eq!(before, serde_json::to_vec(&sim.game).unwrap());

    engineer(&sim.rules, &mut sim.game, 0, 3, EngineerWork::Airstrip);
    city(&mut sim.game, 0, 0);
    let plane = unit(&mut sim.game, 0, "fighter", 0);
    air::reconcile(&sim.rules, &mut sim.game);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let before = serde_json::to_vec(&sim.game).unwrap();
    let cmd = Command::Rebase {
        unit: plane,
        base: Base::Airstrip(PlotId(3)),
    };
    let order = c6_sim::Command::System(c6_sim::systems::SystemCommand::Air(cmd.clone()));
    assert!(
        sim.player_view()
            .unwrap()
            .air_options(plane)
            .iter()
            .any(|family| family.choices.contains(&order))
    );
    air::validate(&sim.rules, &sim.game, PlayerId(0), &cmd).unwrap();
    assert_eq!(before, serde_json::to_vec(&sim.game).unwrap());
}

#[test]
fn airstrip_construction_respects_shared_worker_site_protection() {
    use c6_sim::action_space::ActionFamily;

    let (mut r, mut g) = fixture();
    // Typed engineering needs local site facts independently of ordinary repair.
    let worker_def = r.units.get_mut("military_engineer").unwrap();
    worker_def.worker.repair = false;
    worker_def.worker.clear_features.clear();

    let actor = PlayerId(0);
    let city = city(&mut g, actor.0, 0);
    let plot = PlotId(3);
    let worker = unit(&mut g, actor.0, "military_engineer", plot.0);
    let tile = g.board.get(plot).unwrap().clone();
    let player = g.players.get_mut(actor).unwrap();
    player.technologies.insert("flight".into());
    player.known_plots.insert(plot, tile);
    let command = tactics::Command::Engineer {
        unit: worker,
        work: EngineerWork::Airstrip,
    };
    let check = |g: &Game, allowed: bool| {
        let before = serde_json::to_value(g).unwrap();
        let sim = simulator(&r, g);
        assert_eq!(
            sim.player_view()
                .unwrap()
                .tactical_options(worker)
                .iter()
                .any(|f| matches!(&f.choices, ActionFamily::Tactics(v) if v.contains(&command))),
            allowed
        );
        assert_eq!(tactics::validate(&r, g, actor, &command).is_ok(), allowed);
        assert_eq!(before, serde_json::to_value(g).unwrap());
    };

    check(&g, true);
    g.systems.air.fallout.insert(plot, g.turn + 1);
    check(&g, false);
    g.systems.air.fallout.remove(&plot);
    g.world.wonder_sites.insert(
        plot,
        WonderSite {
            city,
            kind: WonderKind::Pyramids,
            layout: WonderLayout::default(),
            status: c6_sim::production::ConstructionStatus::Placed,
            admitted_feature: None,
        },
    );
    check(&g, false);
    g.world.wonder_sites.remove(&plot);
    check(&g, true);
    tactics::apply(&r, &mut g, actor, command);
    assert_eq!(
        air::base_info(&r, &g, Base::Airstrip(plot)),
        Some((Some(actor), plot, 3))
    );
}

#[test]
fn bath_assistance_uses_canonical_family_progress_cost_and_last_charge() {
    use c6_sim::{
        Simulator,
        action_space::{ActionFamily, Availability},
        engine::Command as Core,
        systems::SystemCommand,
    };
    use std::sync::Arc;

    let (r, mut g) = fixture();
    let actor = PlayerId(0);
    let c = city(&mut g, 0, 0);
    g.players.get_mut(PlayerId(0)).unwrap().civilization = "rome".into();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("engineering".into());
    for plot in [0, 1] {
        g.board.get_mut(PlotId(plot)).unwrap().owner = Some(PlayerId(0));
    }
    g.cities
        .get_mut(c)
        .unwrap()
        .territory
        .extend([PlotId(0), PlotId(1)]);
    assert!(g.board.set_river(PlotId(1), PlotId(2), true));
    let item = Production::District {
        kind: DistrictKind::Bath,
        plot: PlotId(1),
        layout: Default::default(),
    };
    c6_sim::production::select(&r, &mut g, c, item.clone()).unwrap();
    let cost = c6_sim::query::production_cost_in_city(&r, &g, c, &item).unwrap();
    let worker = unit(&mut g, 0, "military_engineer", 1);
    g.units.get_mut(worker).unwrap().charges = 2;
    let cmd = tactics::Command::Engineer {
        unit: worker,
        work: EngineerWork::Contribute { city: c },
    };
    let site = g.board.get(PlotId(1)).unwrap().clone();
    g.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(PlotId(1), site);
    let observed_contribution =
        |sim: &Simulator| {
            sim.player_view().unwrap().tactical_options(worker)
            .into_iter()
            .find(|f| matches!(&f.choices, ActionFamily::Tactics(orders) if orders.contains(&cmd)))
            .map(|f| f.availability)
        };
    assert!(matches!(
        observed_contribution(&simulator(&r, &g)),
        Some(Availability::Conditional { .. })
    ));
    tactics::validate(&r, &g, actor, &cmd).unwrap();
    let before = g.rng.clone();
    assert_eq!(
        tactics::apply(&r, &mut g, actor, cmd.clone()),
        ["tactical action completed"]
    );
    assert_eq!(c6_sim::production::progress(&g, c), cost / 5);
    assert_eq!(g.units.get(worker).unwrap().charges, 1);
    g.units.get_mut(worker).unwrap().movement = c6_sim::MovementPoints::from_whole(10);
    let core = Core::System(SystemCommand::Tactics(cmd.clone()));
    let mut funded = Simulator {
        rules: Arc::new(r.clone()),
        game: g.clone(),
    };
    c6_sim::production::add(&r, &mut funded.game, c, cost - cost / 5).unwrap();
    assert_eq!(observed_contribution(&funded), None);
    let mut remembered = simulator(&r, &funded.game);
    remembered
        .game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&PlotId(1));
    assert!(
        remembered
            .player_view()
            .unwrap()
            .known_plot(PlotId(1))
            .is_some()
    );
    assert!(matches!(
        observed_contribution(&remembered),
        Some(Availability::Conditional { .. })
    ));
    funded.game.systems.environment.speed_percent = c6_sim::setup::GameSpeed::Epic.percent();
    let higher_cost = c6_sim::query::production_cost_in_city(&r, &funded.game, c, &item).unwrap();
    assert_eq!(higher_cost, cost);
    assert_eq!(observed_contribution(&funded), None);
    assert!(tactics::validate(&r, &funded.game, actor, &cmd).is_err());
    let unchanged = serde_json::to_vec(&funded.game).unwrap();
    assert!(funded.execute(actor, core.clone()).is_err());
    assert_eq!(serde_json::to_vec(&funded.game).unwrap(), unchanged);

    c6_sim::production::add(&r, &mut g, c, cost - cost / 5 - 1).unwrap();
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    assert_eq!(
        sim.execute(actor, core)
            .unwrap()
            .events
            .first()
            .map(String::as_str),
        Some("tactical action completed")
    );
    assert!(!sim.game.units.contains(worker));
    assert!(sim.game.cities.get(c).unwrap().production.is_none());
    let d = sim.game.board.get(PlotId(1)).unwrap().district.unwrap();
    assert!(c6_sim::production::district_completed(
        sim.game.districts.get(d).unwrap()
    ));
    assert_eq!(sim.game.rng, before);
}

#[test]
fn hostile_scout_blocks_neutral_strip_friendly_scout_does_not() {
    let (r, mut g) = fixture();
    engineer(&r, &mut g, 0, 3, EngineerWork::Airstrip);
    unit(&mut g, 0, "scout", 3);
    assert!(air::base_access(
        &r,
        &g,
        PlayerId(0),
        Base::Airstrip(PlotId(3))
    ));
    unit(&mut g, 1, "scout", 3);
    assert!(!air::base_access(
        &r,
        &g,
        PlayerId(0),
        Base::Airstrip(PlotId(3))
    ));
    assert!(!air::base_access(
        &r,
        &g,
        PlayerId(1),
        Base::Airstrip(PlotId(3))
    ));
}

#[test]
fn engine_commands_neutral_strip_observation_and_snapshot_roundtrip() {
    use c6_sim::{
        action_space::ActionFamily,
        engine::{Command as Core, Simulator},
        systems::SystemCommand,
    };
    use std::sync::Arc;
    let r = Arc::new(stock_ruleset());
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = g.active_player;
    let plot = g
        .board
        .ids()
        .find(|&p| g.board.get(p).unwrap().owner.is_none())
        .unwrap();
    *g.board.get_mut(plot).unwrap() = Plot::default();
    let worker = unit(&mut g, actor.0, "military_engineer", plot.0);
    g.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("flight".into());
    g.players.get_mut(actor).unwrap().visible.insert(plot);
    let mut sim = Simulator {
        rules: r.clone(),
        game: g,
    };
    let cmd = tactics::Command::Engineer {
        unit: worker,
        work: EngineerWork::Airstrip,
    };
    let tile = sim.game.board.get(plot).unwrap().clone();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(plot, tile);
    assert!(
        sim.player_view()
            .unwrap()
            .tactical_options(worker)
            .iter()
            .any(|f| matches!(&f.choices,ActionFamily::Tactics(v) if v.contains(&cmd)))
    );
    sim.execute(actor, Core::System(SystemCommand::Tactics(cmd)))
        .unwrap();
    let plane = unit(&mut sim.game, actor.0, "fighter", plot.0);
    air::reconcile(&r, &mut sim.game);
    let json = sim.snapshot_json().unwrap();
    let round = Simulator::from_snapshot_json(r, &json).unwrap();
    assert_eq!(
        round.game.systems.air.aircraft[&plane].base,
        Base::Airstrip(plot)
    );
    assert_eq!(round.game.board.get(plot).unwrap().owner, None);
    sim.game
        .board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    sim.game.units.get_mut(worker).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    sim.execute(actor, Core::RepairTile { builder: worker })
        .unwrap();
    assert!(
        !sim.game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    sim.game.units.get_mut(worker).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    sim.execute(actor, Core::RemoveImprovement { builder: worker })
        .unwrap();
    assert!(sim.game.board.get(plot).unwrap().improvement.is_none());
    assert_eq!(sim.game.units.get(plane).unwrap().plot, plot);
    assert_eq!(
        sim.game.systems.air.aircraft[&plane].base,
        Base::Airstrip(plot)
    );
    air::validate_state(&sim.rules, &sim.game).unwrap();
}

#[test]
fn remembered_airstrip_permissions_hide_occupants_and_require_current_sight_for_options() {
    use c6_sim::action_space::ActionFamily;
    let (r, mut g) = fixture();
    let strip = PlotId(5);
    let worker = engineer(&r, &mut g, 0, strip.0, EngineerWork::Airstrip);
    g.units.remove(worker);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .retain(|id| *id != worker);
    city(&mut g, 0, 0);
    let plane = unit(&mut g, 0, "fighter", 0);
    air::reconcile(&r, &mut g);
    let tile = g.board.get(strip).unwrap().clone();
    let player = g.players.get_mut(PlayerId(0)).unwrap();
    player.known_plots.insert(strip, tile);
    player.visible.remove(&strip);
    let cmd = Command::Rebase {
        unit: plane,
        base: Base::Airstrip(strip),
    };
    let clear = simulator(&r, &g);
    let view = clear.player_view().unwrap();
    assert!(!view.is_visible(strip));
    assert!(view.known_plot(strip).is_some());
    let offered = view.air_options(plane);
    assert!(
        !offered
            .iter()
            .any(|f| matches!(&f.choices, ActionFamily::Air(v) if v.contains(&cmd)))
    );
    let mut visible = simulator(&r, &g);
    visible
        .game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .insert(strip);
    assert!(visible.player_view().unwrap().air_options(plane).iter().any(
        |family| matches!(&family.choices, ActionFamily::Air(choices) if choices.contains(&cmd))
    ));
    air::validate(&r, &visible.game, PlayerId(0), &cmd).unwrap();
    let blocker = unit(&mut g, 1, "warrior", strip.0);
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let blocked = simulator(&r, &g);
    let hidden = blocked.player_view().unwrap();
    assert!(!hidden.is_visible(strip));
    assert_eq!(view.known_plot(strip), hidden.known_plot(strip));
    assert!(
        hidden
            .entity_knowledge()
            .unwrap()
            .units
            .current(blocker)
            .is_none()
    );
    assert!(
        !hidden
            .air_options(plane)
            .iter()
            .any(|f| matches!(&f.choices,ActionFamily::Air(v) if v.contains(&cmd)))
    );
    assert!(air::validate(&r, &g, PlayerId(0), &cmd).is_ok());
    // An airstrip absent from player memory is never advertised or admitted.
    g.board.get_mut(PlotId(6)).unwrap().improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.visible.remove(&PlotId(6));
    p.known_plots.remove(&PlotId(6));
    let guessed = Command::Rebase {
        unit: plane,
        base: Base::Airstrip(PlotId(6)),
    };
    let sim = simulator(&r, &g);
    let view = sim.player_view().unwrap();
    assert!(view.known_plot(PlotId(6)).is_none());
    assert!(
        !view
            .air_options(plane)
            .iter()
            .any(|f| matches!(&f.choices, ActionFamily::Air(v) if v.contains(&guessed)))
    );
    let error = air::validate(&r, &g, PlayerId(0), &guessed).unwrap_err();
    g.board.get_mut(PlotId(6)).unwrap().improvement = None;
    assert_eq!(air::validate(&r, &g, PlayerId(0), &guessed), Err(error));
}

#[test]
fn current_permission_excludes_hidden_capacity_and_stale_destroyed_bases() {
    use c6_sim::action_space::ActionFamily;
    for destroyed in [false, true] {
        let (r, mut g) = fixture();
        let worker = engineer(&r, &mut g, 0, 3, EngineerWork::Airstrip);
        g.units.remove(worker);
        g.players
            .get_mut(PlayerId(0))
            .unwrap()
            .units
            .retain(|id| *id != worker);
        city(&mut g, 0, 0);
        let plane = unit(&mut g, 0, "fighter", 0);
        let tile = g.board.get(PlotId(3)).unwrap().clone();
        g.players
            .get_mut(PlayerId(0))
            .unwrap()
            .known_plots
            .insert(PlotId(3), tile);
        g.players
            .get_mut(PlayerId(0))
            .unwrap()
            .visible
            .remove(&PlotId(3));
        g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = false;
        if destroyed {
            g.board.get_mut(PlotId(3)).unwrap().improvement = None;
        } else {
            for _ in 0..3 {
                unit(&mut g, 1, "fighter", 3);
            }
        }
        air::reconcile(&r, &mut g);
        let before = g.rng.clone();
        let sim = simulator(&r, &g);
        let invalid = Command::Rebase {
            unit: plane,
            base: Base::Airstrip(PlotId(3)),
        };
        assert_eq!(
            air::validate(&r, &g, PlayerId(0), &invalid).is_err(),
            destroyed
        );
        for family in sim.player_view().unwrap().air_options(plane) {
            if let ActionFamily::Air(commands) = family.choices {
                for command in commands
                    .into_iter()
                    .filter(|c| matches!(c, Command::Rebase { .. }))
                {
                    assert_ne!(command, invalid);
                    air::validate(&r, &g, PlayerId(0), &command).unwrap();
                }
            }
        }
        assert_eq!(before, g.rng);
    }
}

#[test]
fn exhausted_aircraft_orders_ignore_large_neutral_memory() {
    use c6_sim::action_space::ActionFamily;

    let (r, mut g) = fixture();
    g.board = c6_sim::hex::Board::new(200, 100, true, Plot::default());
    city(&mut g, 0, 0);
    let fighter = unit(&mut g, 0, "fighter", 0);
    air::reconcile(&r, &mut g);
    g.systems.air.aircraft.get_mut(&fighter).unwrap().patrol = Some(PlotId(1));
    let aircraft = g.units.get_mut(fighter).unwrap();
    aircraft.plot = PlotId(1);
    aircraft.movement = c6_sim::MovementPoints::ZERO;
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = false;
    for _ in 0..100 {
        unit(&mut g, 1, "warrior", 2);
    }
    let mut sim = simulator(&r, &g);
    let expected = serde_json::to_value(sim.player_view().unwrap().air_options(fighter)).unwrap();
    // This remembered terrain is outside current sight and cannot create an order.
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .known_plots
        .extend((10_000..20_000).map(|id| (PlotId(id), Plot::default())));
    let before = serde_json::to_value(&sim.game).unwrap();
    let view = sim.player_view().unwrap();
    assert!(!view.is_visible(PlotId(10_000)));
    assert!(view.known_plot(PlotId(10_000)).is_some());
    let options = view.air_options(fighter);
    assert_eq!(serde_json::to_value(&options).unwrap(), expected);
    assert!(
        !options
            .iter()
            .any(|f| matches!(&f.choices, ActionFamily::Air(commands)
        if commands.contains(&Command::ReturnToBase { unit: fighter })))
    );
    assert!(
        !options
            .iter()
            .any(|f| matches!(&f.choices, ActionFamily::Air(commands)
        if commands.iter().any(|command| matches!(command, Command::Rebase { .. }))))
    );
    assert_eq!(serde_json::to_value(&sim.game).unwrap(), before);
}
