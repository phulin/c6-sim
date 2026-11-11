use c6_sim::{
    MovementPoints,
    air::{self, Base, BombingTarget, Command},
    content::stock_ruleset,
    engine::{self, Simulator},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};

fn fixture() -> (Ruleset, Game, UnitId) {
    let r = stock_ruleset();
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
        p.cities.clear();
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
        p.met.extend([PlayerId(0), PlayerId(1)]);
    }
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() { player.known_cliff_edges.clear(); }
    for plot in &mut g.board.plots {
        *plot = Plot::default();
    }
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    city(&mut g, 0, 0);
    city(&mut g, 1, 8);
    let bomber = unit(&mut g, 0, "bomber", 0);
    air::reconcile(&r, &mut g);
    improvement(&mut g, 4, "mine");
    sync(&mut g);
    (r, g, bomber)
}
fn sync(g: &mut Game) {
    let plots: Vec<_> = g
        .board
        .ids()
        .map(|id| (id, g.board.get(id).unwrap().clone()))
        .collect();
    for (_, player) in g.players.iter_mut() {
        player.known_plots.extend(plots.clone());
    }
}
fn city(g: &mut Game, owner: u32, plot: u32) -> CityId {
    let id = g.cities.insert(City {
        owner: PlayerId(owner),
        founder: PlayerId(owner),
        plot: PlotId(plot),
        hp: 200,
        population: 4,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().cities.push(id);
    let tile = g.board.get_mut(PlotId(plot)).unwrap();
    tile.city = Some(id);
    tile.owner = Some(PlayerId(owner));
    id
}
fn unit(g: &mut Game, owner: u32, kind: &str, plot: u32) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot: PlotId(plot),
        hp: 100,
        movement: MovementPoints::from_whole(10),
        attacks_remaining: 1,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn improvement(g: &mut Game, plot: u32, kind: &str) {
    let tile = g.board.get_mut(PlotId(plot)).unwrap();
    tile.owner = Some(PlayerId(1));
    tile.improvement = Some(Improvement {
        kind: kind.into(),
        pillaged: false,
    });
}
fn district(g: &mut Game, plot: u32, kind: &str, buildings: &[&str]) -> DistrictId {
    let city = g.players.get(PlayerId(1)).unwrap().cities[0];
    let mut d = District {
        city,
        plot: PlotId(plot),
        kind: kind.into(),
        ..Default::default()
    };
    for building in buildings {
        d.buildings.install((*building).into());
    }
    let id = g.districts.insert(d);
    g.cities.get_mut(city).unwrap().districts.push(id);
    let tile = g.board.get_mut(PlotId(plot)).unwrap();
    tile.owner = Some(PlayerId(1));
    tile.district = Some(id);
    id
}
fn command(unit: UnitId, target: BombingTarget) -> Command {
    Command::Pillage { unit, target }
}
fn engine_command(command: Command) -> engine::Command {
    engine::Command::System(c6_sim::systems::SystemCommand::Air(command))
}
fn choices(r: &Ruleset, g: &Game) -> Vec<Command> {
    air::legal_commands(r, g, PlayerId(0))
        .into_iter()
        .filter(|c| matches!(c, Command::Pillage { .. }))
        .collect()
}
fn advertised(r: &Ruleset, g: &Game, command: &Command) -> bool {
    let o = c6_sim::visibility::observe_with_rules(r, g, PlayerId(0)).unwrap();
    c6_sim::action_space::from_observation(r, &o).contains(&engine_command(command.clone()))
}
fn refresh_bomber(g: &mut Game, id: UnitId) {
    let u = g.units.get_mut(id).unwrap();
    u.movement = MovementPoints::from_whole(10);
    u.attacks_remaining = 1;
    sync(g);
}

#[test]
fn improvement_engine_execution_costs_one_attack_no_loot_healing_or_rng() {
    let (r, mut g, bomber) = fixture();
    let command = command(bomber, BombingTarget::Improvement(PlotId(4)));
    g.units.get_mut(bomber).unwrap().hp = 50;
    g.units.get_mut(bomber).unwrap().attacks_remaining = 2;
    let before = g.rng.clone();
    let gold = g.players.get(PlayerId(0)).unwrap().gold;
    assert!(advertised(&r, &g, &command));
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(PlayerId(0), engine_command(command)).unwrap();
    assert!(
        sim.game
            .board
            .get(PlotId(4))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    let u = sim.game.units.get(bomber).unwrap();
    assert_eq!(
        (u.hp, u.attacks_remaining, u.movement),
        (50, 1, MovementPoints::ZERO)
    );
    assert_eq!(sim.game.players.get(PlayerId(0)).unwrap().gold, gold);
    assert_eq!(sim.game.units.get(bomber).unwrap().experience, 0);
    assert_eq!(sim.game.rng, before);
    air::validate_state(&sim.rules, &sim.game).unwrap();
    let encoded = serde_json::to_string(&sim.game).unwrap();
    let decoded: Game = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.rng, sim.game.rng);
    assert!(
        decoded
            .board
            .get(PlotId(4))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
}

#[test]
fn district_building_choices_are_complete_and_follow_dependency_order() {
    let (r, mut g, bomber) = fixture();
    let district = district(
        &mut g,
        5,
        "campus",
        &["library", "university", "research_lab"],
    );
    sync(&mut g);
    let building = |name: &str| {
        command(
            bomber,
            BombingTarget::Building {
                district,
                building: name.into(),
            },
        )
    };
    let bare = command(bomber, BombingTarget::District(district));
    for name in ["research_lab", "university", "library"] {
        let wanted = building(name);
        let before = g.rng.clone();
        assert!(advertised(&r, &g, &wanted));
        assert!(choices(&r, &g).contains(&wanted));
        assert!(!choices(&r, &g).contains(&bare));
        air::validate(&r, &g, PlayerId(0), &wanted).unwrap();
        assert_eq!(g.rng, before);
        air::apply(&r, &mut g, PlayerId(0), wanted);
        assert!(
            g.districts
                .get(district)
                .unwrap()
                .buildings
                .is_pillaged(name)
        );
        assert!(!g.districts.get(district).unwrap().pillaged);
        refresh_bomber(&mut g, bomber);
    }
    assert!(advertised(&r, &g, &bare));
    air::apply(&r, &mut g, PlayerId(0), bare);
    assert!(g.districts.get(district).unwrap().pillaged);
    refresh_bomber(&mut g, bomber);
    assert!(!choices(&r, &g).iter().any(|c| matches!(c, Command::Pillage { target: BombingTarget::District(id), .. } if *id == district)));
}

#[test]
fn damaged_health_threshold_and_superfortress_exception() {
    for (hp, promotion, success) in [(49, false, false), (50, false, true), (1, true, true)] {
        let (r, mut g, bomber) = fixture();
        let u = g.units.get_mut(bomber).unwrap();
        u.hp = hp;
        if promotion {
            u.promotions.insert("superfortress".into());
        }
        let cmd = command(bomber, BombingTarget::Improvement(PlotId(4)));
        air::validate(&r, &g, PlayerId(0), &cmd).unwrap();
        let rng = g.rng.clone();
        air::apply(&r, &mut g, PlayerId(0), cmd);
        assert_eq!(
            g.board
                .get(PlotId(4))
                .unwrap()
                .improvement
                .as_ref()
                .unwrap()
                .pillaged,
            success
        );
        assert_eq!(g.units.get(bomber).unwrap().attacks_remaining, 0);
        assert_eq!(g.rng, rng);
    }
}

#[test]
fn concealed_land_guard_does_not_change_discovery_or_admission_but_aborts_committed_order() {
    let (r, mut g, bomber) = fixture();
    let cmd = command(bomber, BombingTarget::Improvement(PlotId(4)));
    let before = choices(&r, &g);
    let guard = unit(&mut g, 1, "ranger", 4);
    g.units
        .get_mut(guard)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    assert!(!c6_sim::visibility::unit_visible(
        &r,
        &g,
        PlayerId(0),
        guard
    ));
    assert_eq!(choices(&r, &g), before);
    assert!(advertised(&r, &g, &cmd));
    air::validate(&r, &g, PlayerId(0), &cmd).unwrap();
    let rng = g.rng.clone();
    air::apply(&r, &mut g, PlayerId(0), cmd);
    assert!(
        !g.board
            .get(PlotId(4))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert_eq!(g.units.get(bomber).unwrap().attacks_remaining, 0);
    assert_eq!(g.rng, rng);
}

#[test]
fn visible_civilian_guards_and_fighters_cannot_bomb_and_unknown_targets_are_rejected() {
    let (r, mut g, bomber) = fixture();
    let cmd = command(bomber, BombingTarget::Improvement(PlotId(4)));
    unit(&mut g, 1, "builder", 4);
    assert!(!advertised(&r, &g, &cmd));
    assert!(air::validate(&r, &g, PlayerId(0), &cmd).is_err());
    g.units.get_mut(bomber).unwrap().kind = "fighter".into();
    assert!(choices(&r, &g).is_empty());
    g.units.get_mut(bomber).unwrap().kind = "bomber".into();
    assert!(
        air::validate(
            &r,
            &g,
            PlayerId(0),
            &command(bomber, BombingTarget::Improvement(PlotId(u32::MAX)))
        )
        .is_err()
    );
}

#[test]
fn hidden_aa_reuses_interception_rng_and_blocks_below_half_health() {
    let (r, g, bomber) = fixture();
    let cmd = command(bomber, BombingTarget::Improvement(PlotId(4)));
    let mut protected = g.clone();
    let guard = unit(&mut protected, 1, "mobile_sam", 5);
    protected
        .units
        .get_mut(guard)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    assert!(!c6_sim::visibility::unit_visible(
        &r,
        &protected,
        PlayerId(0),
        guard
    ));
    assert_eq!(choices(&r, &protected), choices(&r, &g));
    assert!(advertised(&r, &protected, &cmd));
    protected.units.get_mut(bomber).unwrap().hp = 50;
    let rng = protected.rng.clone();
    let events = air::apply(&r, &mut protected, PlayerId(0), cmd);
    assert!(events.iter().any(|e| e.contains("below half health")));
    assert_ne!(protected.rng, rng);
    assert!(
        !protected
            .board
            .get(PlotId(4))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    if let Some(u) = protected.units.get(bomber) {
        assert!(u.hp < 50);
        assert_eq!(u.attacks_remaining, 0);
    }
}

#[test]
fn bombing_pillaged_airstrip_evacuates_to_nearest_slot_and_destroys_only_overflow() {
    let (r, mut g, bomber) = fixture();
    improvement(&mut g, 4, "airstrip");
    let first = unit(&mut g, 1, "bomber", 4);
    let second = unit(&mut g, 1, "bomber", 4);
    air::reconcile(&r, &mut g);
    sync(&mut g);
    assert_eq!(
        g.systems.air.aircraft[&first].base,
        Base::Airstrip(PlotId(4))
    );
    let city = g.players.get(PlayerId(1)).unwrap().cities[0];
    air::apply(
        &r,
        &mut g,
        PlayerId(0),
        command(bomber, BombingTarget::Improvement(PlotId(4))),
    );
    assert_eq!(g.systems.air.aircraft[&first].base, Base::City(city));
    assert_eq!(g.units.get(first).unwrap().plot, PlotId(8));
    assert!(g.units.get(first).unwrap().movement.is_empty());
    assert!(!g.units.contains(second));
    air::validate_state(&r, &g).unwrap();
}

#[test]
fn fighter_and_ground_aa_each_resolve_then_threshold_is_checked() {
    let (mut r, mut g, bomber) = fixture();
    let fighter = unit(&mut g, 1, "fighter", 8);
    air::reconcile(&r, &mut g);
    g.units.get_mut(fighter).unwrap().plot = PlotId(5);
    g.systems.air.aircraft.get_mut(&fighter).unwrap().patrol = Some(PlotId(5));
    unit(&mut g, 1, "anti_air_gun", 5);
    // Keep the aircraft alive through both encounters without depending on a roll.
    r.units.get_mut("bomber").unwrap().melee = 130;
    r.units.get_mut("fighter").unwrap().melee = 120;
    g.units.get_mut(bomber).unwrap().hp = 100;
    let cmd = command(bomber, BombingTarget::Improvement(PlotId(4)));
    let before = g.rng.clone();
    assert!(advertised(&r, &g, &cmd));
    let mut replay = g.clone();
    let events = air::apply(&r, &mut g, PlayerId(0), cmd.clone());
    let replay_events = air::apply(&r, &mut replay, PlayerId(0), cmd);
    assert_ne!(g.rng, before);
    assert_eq!(g.rng, replay.rng);
    assert_eq!(events, replay_events);
    assert_eq!(
        serde_json::to_value(&g).unwrap(),
        serde_json::to_value(&replay).unwrap()
    );
    let mut expected_rng = before;
    for _ in 0..3 {
        expected_rng.gameplay.below(13).unwrap();
    }
    assert_eq!(g.rng, expected_rng);
    assert!(g.units.get(bomber).unwrap().hp >= 50);
    assert!(
        g.board
            .get(PlotId(4))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert!(g.units.get(fighter).unwrap().hp < 100);
}

#[test]
fn aerodrome_building_capacity_loss_evacuates_only_excess_aircraft() {
    let (r, mut g, bomber) = fixture();
    let aerodrome = district(&mut g, 4, "aerodrome", &["hangar", "airport"]);
    let mut aircraft = Vec::new();
    for _ in 0..8 {
        aircraft.push(unit(&mut g, 1, "bomber", 4));
    }
    air::reconcile(&r, &mut g);
    sync(&mut g);
    assert!(
        aircraft
            .iter()
            .all(|id| g.systems.air.aircraft[id].base == Base::Aerodrome(aerodrome))
    );
    air::apply(
        &r,
        &mut g,
        PlayerId(0),
        command(
            bomber,
            BombingTarget::Building {
                district: aerodrome,
                building: "airport".into(),
            },
        ),
    );
    assert!(
        g.districts
            .get(aerodrome)
            .unwrap()
            .buildings
            .is_pillaged("airport")
    );
    assert_eq!(
        aircraft
            .iter()
            .filter(|id| g
                .systems
                .air
                .aircraft
                .get(id)
                .is_some_and(|a| a.base == Base::Aerodrome(aerodrome)))
            .count(),
        6
    );
    assert!(g.units.contains(aircraft[6]));
    assert!(!g.units.contains(aircraft[7]));
    air::validate_state(&r, &g).unwrap();
}

#[test]
fn buildings_honor_construction_state_and_share_religious_damage_callback_without_credit() {
    let (r, mut g, bomber) = fixture();
    let site = district(&mut g, 5, "holy_site", &["shrine", "temple"]);
    let city = g.districts.get(site).unwrap().city;
    g.systems.religion.surviving_dar_e_mehr.insert(city);
    sync(&mut g);
    let cmd = command(
        bomber,
        BombingTarget::Building {
            district: site,
            building: "temple".into(),
        },
    );
    let before = g.players.get(PlayerId(0)).unwrap().faith;
    g.districts.get_mut(site).unwrap().construction =
        c6_sim::production::ConstructionStatus::Placed;
    assert!(!advertised(&r, &g, &cmd));
    assert!(air::validate(&r, &g, PlayerId(0), &cmd).is_err());
    g.districts.get_mut(site).unwrap().construction =
        c6_sim::production::ConstructionStatus::Complete;
    assert!(advertised(&r, &g, &cmd));
    air::apply(&r, &mut g, PlayerId(0), cmd);
    assert!(!g.systems.religion.surviving_dar_e_mehr.contains(&city));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().faith, before);
}
