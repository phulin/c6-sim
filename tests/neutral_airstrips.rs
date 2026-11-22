#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
use c6_sim::{
    air::{self, Base, Command, Target},
    content::stock_ruleset,
    ids::*,
    model::*,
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
    for (_, player) in g.players.iter_mut() { player.known_cliff_edges.clear(); }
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
fn neutral_and_owned_construction_foreign_rejection_and_fort_defense() {
    let (r, mut g) = fixture();
    let before = g.rng.clone();
    let worker = engineer(&r, &mut g, 0, 1, EngineerWork::Fort);
    assert_eq!(g.board.get(PlotId(1)).unwrap().owner, None);
    assert_eq!(g.units.get(worker).unwrap().charges, 2);
    let defender = unit(&mut g, 1, "warrior", 1);
    assert_eq!(tactics::fort_defense_bonus(&g, PlotId(1)), 4);
    assert_eq!(tactics::fortification_bonus(&r, &g, defender), 6);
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
fn peaceful_shared_capacity_and_hostile_access() {
    let (r, mut g) = fixture();
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = false;
    engineer(&r, &mut g, 0, 3, EngineerWork::Airstrip);
    let a = unit(&mut g, 0, "fighter", 3);
    let b = unit(&mut g, 1, "fighter", 3);
    unit(&mut g, 0, "fighter", 3);
    let excess = unit(&mut g, 1, "fighter", 3);
    air::reconcile(&r, &mut g);
    assert!(g.units.contains(a) && g.units.contains(b));
    assert!(!g.units.contains(excess));
    assert!(!air::can_deploy(&r, &g, PlayerId(1), PlotId(3)));
    air::validate_state(&r, &g).unwrap();
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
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

    let assert_no_recruitment = |game: &Game| {
        let observation = c6_sim::visibility::observe_with_rules(&r, game, actor).unwrap();
        let facts = observation.construction.unwrap();
        assert!(facts.cities[&home].air_deployment_plots.is_empty());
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
fn hostile_surface_occupation_evacuates_but_support_does_not_block() {
    let (r, mut g) = fixture();
    let home = city(&mut g, 0, 0);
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
    assert_eq!(g.systems.air.aircraft[&a].base, Base::City(home));
    air::validate_state(&r, &g).unwrap();
}
#[test]
fn annexation_pillage_removal_and_repair_preserve_access_and_rng() {
    for cause in 0..3 {
        let (r, mut g) = fixture();
        let home = city(&mut g, 0, 0);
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
        assert_eq!(g.systems.air.aircraft[&a].base, Base::City(home));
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
    let before = serde_json::to_vec(&g).unwrap();
    let offered = tactics::legal_commands(&r, &g, PlayerId(0));
    for work in [EngineerWork::Fort, EngineerWork::Airstrip] {
        let cmd = tactics::Command::Engineer { unit: worker, work };
        assert!(offered.contains(&cmd));
        tactics::validate(&r, &g, PlayerId(0), &cmd).unwrap();
    }
    assert_eq!(before, serde_json::to_vec(&g).unwrap());
    engineer(&r, &mut g, 0, 3, EngineerWork::Airstrip);
    city(&mut g, 0, 0);
    let plane = unit(&mut g, 0, "fighter", 0);
    air::reconcile(&r, &mut g);
    let before = serde_json::to_vec(&g).unwrap();
    let cmd = Command::Rebase {
        unit: plane,
        base: Base::Airstrip(PlotId(3)),
    };
    assert!(air::legal_commands(&r, &g, PlayerId(0)).contains(&cmd));
    air::validate(&r, &g, PlayerId(0), &cmd).unwrap();
    assert_eq!(before, serde_json::to_vec(&g).unwrap());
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
        let o = c6_sim::visibility::observe_with_rules(&r, g, actor).unwrap();
        assert_eq!(
            tactics::action_options(&r, &o)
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
            kind: "pyramids".into(),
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
        Some((None, plot, 3))
    );
}

#[test]
fn bath_assistance_uses_canonical_family_progress_cost_and_last_charge() {
    use c6_sim::{
        Simulator,
        action_space::{ActionFamily, Availability},
        engine::Command as Core,
        systems::SystemCommand,
        visibility::{Observation, observe_with_rules},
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
        kind: "bath".into(),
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
    let observed_contribution = |o: &Observation| {
        tactics::action_options(&r, o)
            .into_iter()
            .find(|f| matches!(&f.choices, ActionFamily::Tactics(orders) if orders.contains(&cmd)))
            .map(|f| f.availability)
    };
    assert!(matches!(
        observed_contribution(&observe_with_rules(&r, &g, actor).unwrap()),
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
    let wire = serde_json::to_vec(&observe_with_rules(&r, &funded.game, actor).unwrap()).unwrap();
    let mut observed: Observation = serde_json::from_slice(&wire).unwrap();
    assert_eq!(observed.game_speed_percent, None);
    assert_eq!(observed_contribution(&observed), None);
    observed.visible.remove(&PlotId(1));
    assert!(matches!(
        observed_contribution(&observed),
        Some(Availability::Conditional { .. })
    ));
    funded.game.systems.environment.speed_percent = c6_sim::setup::GameSpeed::Epic.percent();
    assert!(matches!(
        observed_contribution(&observe_with_rules(&r, &funded.game, actor).unwrap()),
        Some(Availability::Conditional { .. })
    ));
    let higher_cost = c6_sim::query::production_cost_in_city(&r, &funded.game, c, &item).unwrap();
    c6_sim::production::add(&r, &mut funded.game, c, higher_cost - cost).unwrap();
    assert_eq!(
        observed_contribution(&observe_with_rules(&r, &funded.game, actor).unwrap()),
        None
    );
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
    let o = c6_sim::visibility::observe_with_rules(&r, &sim.game, actor).unwrap();
    assert!(
        tactics::action_options(&r, &o)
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
    assert!(!sim.game.units.contains(plane));
}

#[test]
fn remembered_neutral_rebase_permissions_hide_occupants_and_admit_offered_commands() {
    use c6_sim::action_space::{ActionFamily, Availability};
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
    air::reconcile(&r, &mut g);
    let tile = g.board.get(PlotId(3)).unwrap().clone();
    let player = g.players.get_mut(PlayerId(0)).unwrap();
    player.known_plots.insert(PlotId(3), tile);
    player.visible.remove(&PlotId(3));
    let cmd = Command::Rebase {
        unit: plane,
        base: Base::Airstrip(PlotId(3)),
    };
    let o = c6_sim::visibility::observe_with_rules(&r, &g, PlayerId(0)).unwrap();
    let offered = air::action_options(&r, &o);
    assert!(offered.iter().any(
        |f| matches!(&f.choices,ActionFamily::Air(v) if v.contains(&cmd))
            && matches!(f.availability, Availability::Known)
    ));
    air::validate(&r, &g, PlayerId(0), &cmd).unwrap();
    unit(&mut g, 1, "warrior", 3);
    let hidden = c6_sim::visibility::observe_with_rules(&r, &g, PlayerId(0)).unwrap();
    assert_eq!(
        serde_json::to_value(&o.known_tiles).unwrap(),
        serde_json::to_value(&hidden.known_tiles).unwrap()
    );
    assert_eq!(
        serde_json::to_value(&o.units).unwrap(),
        serde_json::to_value(&hidden.units).unwrap()
    );
    assert!(
        !air::action_options(&r, &hidden)
            .iter()
            .any(|f| matches!(&f.choices,ActionFamily::Air(v) if v.contains(&cmd)))
    );
    assert!(air::validate(&r, &g, PlayerId(0), &cmd).is_err());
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
    let o = c6_sim::visibility::observe_with_rules(&r, &g, PlayerId(0)).unwrap();
    assert!(
        !air::action_options(&r, &o)
            .iter()
            .any(|f| matches!(&f.choices, ActionFamily::Air(v) if v.contains(&guessed)))
    );
    assert!(!air::legal_commands(&r, &g, PlayerId(0)).contains(&guessed));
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
        let o = c6_sim::visibility::observe_with_rules(&r, &g, PlayerId(0)).unwrap();
        let invalid = Command::Rebase {
            unit: plane,
            base: Base::Airstrip(PlotId(3)),
        };
        assert!(air::validate(&r, &g, PlayerId(0), &invalid).is_err());
        for family in air::action_options(&r, &o) {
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
fn exhausted_aircraft_return_order_survives_large_neutral_memory_without_rebase_domain() {
    use c6_sim::action_space::ActionFamily;

    let (r, mut g) = fixture();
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
    let mut view = c6_sim::visibility::observe_with_rules(&r, &g, PlayerId(0)).unwrap();
    view.domains.air_rebase = None;
    view.width = 200;
    view.height = 100;
    let expected = serde_json::to_value(air::action_options(&r, &view)).unwrap();
    // Large remembered terrain is irrelevant to an exhausted fighter's return
    // order. No movement-ready fighter needs remembered bases for Patrol.
    view.known_tiles
        .extend((10_000..20_000).map(|id| (PlotId(id), Plot::default())));
    let before = serde_json::to_value(&view).unwrap();
    let rng = g.rng.clone();
    let options = air::action_options(&r, &view);
    assert_eq!(serde_json::to_value(&options).unwrap(), expected);
    assert!(
        options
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
    assert!(view.domains.air_rebase.is_none());
    assert_eq!(serde_json::to_value(&view).unwrap(), before);
    assert_eq!(g.rng, rng);
}
