use c6_sim::model::DistrictKind;
use c6_sim::{
    MovementPoints,
    action_space::{ActionFamily, Availability},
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
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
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
fn district(g: &mut Game, plot: u32, kind: DistrictKind, buildings: &[&str]) -> DistrictId {
    let city = g.players.get(PlayerId(1)).unwrap().cities[0];
    let mut d = District {
        city,
        plot: PlotId(plot),
        kind,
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
fn choices(r: &Ruleset, g: &Game, unit: UnitId) -> Vec<Command> {
    let sim = Simulator {
        rules: r.clone().into(),
        game: g.clone(),
    };
    sim.player_view()
        .unwrap()
        .air_options(unit)
        .into_iter()
        .filter(|family| !matches!(family.availability, Availability::Unconfirmed { .. }))
        .filter_map(|family| match family.choices {
            ActionFamily::Air(orders) => Some(orders),
            _ => None,
        })
        .flatten()
        .filter(|command| matches!(command, Command::Pillage { .. }))
        .collect()
}
fn advertised(r: &Ruleset, g: &Game, command: &Command) -> bool {
    let Command::Pillage { unit, .. } = *command else {
        panic!("expected an Air Pillage order");
    };
    choices(r, g, unit).contains(command)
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
    let gold = g.players.get(PlayerId(0)).unwrap().gold.cents();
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
    assert_eq!(
        sim.game.players.get(PlayerId(0)).unwrap().gold.cents(),
        gold
    );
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
fn concealed_land_guard_does_not_change_discovery_or_admission_but_aborts_committed_order() {
    let (r, mut g, bomber) = fixture();
    let cmd = command(bomber, BombingTarget::Improvement(PlotId(4)));
    let before = choices(&r, &g, bomber);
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
    assert_eq!(choices(&r, &g, bomber), before);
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
    assert!(choices(&r, &g, bomber).is_empty());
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
    assert_eq!(choices(&r, &protected, bomber), choices(&r, &g, bomber));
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
fn culture_bomb_retains_aircraft_paired_to_the_former_airstrip_owner() {
    use c6_sim::civilization::complete::culture_bomb;

    let (rules, mut game, _) = fixture();
    let actor = PlayerId(0);
    let former_owner = PlayerId(1);
    let [trigger, strip, patrol] = [PlotId(2), PlotId(3), PlotId(5)];
    let recipient = game.players.get(actor).unwrap().cities[0];
    let donor = game.players.get(former_owner).unwrap().cities[0];
    game.board.get_mut(trigger).unwrap().owner = Some(actor);
    game.cities
        .get_mut(recipient)
        .unwrap()
        .territory
        .insert(trigger);
    improvement(&mut game, strip.0, "airstrip");
    game.cities.get_mut(donor).unwrap().territory.insert(strip);

    let resident = unit(&mut game, former_owner.0, "fighter", strip.0);
    let deployed = unit(&mut game, former_owner.0, "fighter", strip.0);
    air::reconcile(&rules, &mut game);
    game.units.get_mut(deployed).unwrap().plot = patrol;
    game.systems.air.aircraft.get_mut(&deployed).unwrap().patrol = Some(patrol);
    game.units.get_mut(resident).unwrap().standing_order = StandingOrder::Hold;
    game.units.get_mut(deployed).unwrap().activity = UnitActivity::Attacked;

    culture_bomb(&rules, &mut game, actor, trigger, true);
    assert_eq!(game.improvement_owner(strip), Some(actor));
    assert!(air::reconcile(&rules, &mut game).is_empty());
    air::validate_state(&rules, &game).unwrap();
    let mut game: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
    air::on_player_turn(&rules, &mut game, former_owner);
    for (id, station, operation) in [(resident, strip, None), (deployed, patrol, Some(patrol))] {
        assert_eq!(game.units.get(id).unwrap().plot, station);
        assert_eq!(
            game.systems.air.aircraft[&id],
            air::Aircraft {
                base: Base::Airstrip(strip),
                patrol: operation,
            }
        );
    }
    assert_eq!(
        game.units.get(resident).unwrap().standing_order,
        StandingOrder::Hold
    );
    assert_eq!(
        game.units.get(deployed).unwrap().activity,
        UnitActivity::Attacked
    );
    assert!(
        air::validate(
            &rules,
            &game,
            former_owner,
            &Command::ReturnToBase { unit: deployed }
        )
        .is_err()
    );

    let replacements: [_; 3] =
        std::array::from_fn(|_| unit(&mut game, actor.0, "fighter", strip.0));
    assert!(air::reconcile(&rules, &mut game).is_empty());
    for replacement in replacements {
        assert_eq!(
            game.systems.air.aircraft[&replacement].base,
            Base::Airstrip(strip)
        );
    }
    air::validate_state(&rules, &game).unwrap();

    let worker = unit(&mut game, actor.0, "military_engineer", strip.0);
    game.units.get_mut(worker).unwrap().charges = 1;
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.execute(
        actor,
        engine::Command::RemoveImprovement { builder: worker },
    )
    .unwrap();
    assert!(sim.game.board.get(strip).unwrap().improvement.is_none());
    assert!(
        replacements
            .into_iter()
            .all(|id| sim.game.units.contains(id))
    );
    assert!(sim.game.units.contains(resident));
    assert!(sim.game.units.contains(deployed));
    air::validate_state(&sim.rules, &sim.game).unwrap();
}

#[test]
fn stock_strategic_bombing_checks_mission_damage_before_kill_healing() {
    let (mut rules, mut game, bomber) = fixture();
    let lethal_rules = rules.clone();
    let mut lethal_game = game.clone();
    let player = game.players.get_mut(PlayerId(0)).unwrap();
    player.civilization = "scythia".into();
    player.leader = "tomyris".into();
    rules.units.get_mut("bomber").unwrap().melee = 100;
    rules.units.get_mut("fighter").unwrap().melee = 85;
    let fighter = unit(&mut game, 1, "fighter", 8);
    air::reconcile(&rules, &mut game);
    let interceptor = game.units.get_mut(fighter).unwrap();
    interceptor.hp = 1;
    interceptor.plot = PlotId(5);
    game.systems.air.aircraft.get_mut(&fighter).unwrap().patrol = Some(PlotId(5));
    game.units.get_mut(bomber).unwrap().hp = 60;
    let plot = PlotId(4);
    let events = air::apply(
        &rules,
        &mut game,
        PlayerId(0),
        command(bomber, BombingTarget::Improvement(plot)),
    );
    assert!(!game.units.contains(fighter));
    assert!(game.units.get(bomber).unwrap().hp >= 50);
    assert!(
        events
            .iter()
            .any(|event| event.contains("Strategic bombing failed"))
    );

    let interceptor = unit(&mut lethal_game, 1, "fighter", 8);
    air::reconcile(&lethal_rules, &mut lethal_game);
    lethal_game.units.get_mut(interceptor).unwrap().plot = PlotId(5);
    lethal_game
        .systems
        .air
        .aircraft
        .get_mut(&interceptor)
        .unwrap()
        .patrol = Some(PlotId(5));
    unit(&mut lethal_game, 1, "anti_air_gun", 5);
    lethal_game.units.get_mut(bomber).unwrap().hp = 1;
    lethal_game
        .units
        .get_mut(bomber)
        .unwrap()
        .promotions
        .insert("superfortress".into());
    let target = PlotId(4);
    let mut lethal_expected = lethal_game.rng.clone();
    for _ in 0..3 {
        lethal_expected.gameplay.below(12).unwrap();
    }
    let lethal_events = air::apply(
        &lethal_rules,
        &mut lethal_game,
        PlayerId(0),
        command(bomber, BombingTarget::Improvement(target)),
    );
    assert_eq!(lethal_game.rng, lethal_expected);
    assert!(!lethal_game.units.contains(bomber));
    assert!(lethal_game.units.get(interceptor).unwrap().hp < 100);
    assert!(
        !lethal_game
            .board
            .get(target)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert!(
        lethal_events
            .iter()
            .any(|event| event.contains("Strategic bombing failed"))
    );
}

#[test]
fn aerodrome_building_capacity_loss_keeps_existing_aircraft_paired() {
    let (r, mut g, bomber) = fixture();
    let aerodrome = district(&mut g, 4, DistrictKind::Aerodrome, &["hangar", "airport"]);
    let base = Base::Aerodrome(aerodrome);
    let aircraft: [_; 4] = std::array::from_fn(|_| unit(&mut g, 1, "fighter", 4));
    air::reconcile(&r, &mut g);
    sync(&mut g);
    assert!(
        aircraft
            .iter()
            .all(|id| g.systems.air.aircraft[id].base == base)
    );

    for (building, remaining) in [("airport", 3), ("hangar", 2)] {
        let pillage = command(
            bomber,
            BombingTarget::Building {
                district: aerodrome,
                building: building.into(),
            },
        );
        air::validate(&r, &g, PlayerId(0), &pillage).unwrap();
        air::apply(&r, &mut g, PlayerId(0), pillage);
        assert!(
            g.districts
                .get(aerodrome)
                .unwrap()
                .buildings
                .is_pillaged(building)
        );
        assert_eq!(air::base_info(&r, &g, base).unwrap().2, remaining);
        assert!(
            aircraft
                .iter()
                .all(|id| g.systems.air.aircraft[id].base == base)
        );
        assert_eq!(
            g.units.get(aircraft[3]).unwrap().movement,
            MovementPoints::from_whole(10)
        );
        air::validate_state(&r, &g).unwrap();
        refresh_bomber(&mut g, bomber);
    }
    air::on_player_turn(&r, &mut g, PlayerId(1));
    assert!(
        aircraft
            .iter()
            .all(|id| g.systems.air.aircraft[id].base == base)
    );
}

#[test]
fn buildings_honor_construction_state_and_share_religious_damage_callback_without_credit() {
    let (r, mut g, bomber) = fixture();
    let site = district(&mut g, 5, DistrictKind::HolySite, &["shrine", "temple"]);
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
    let before = g.players.get(PlayerId(0)).unwrap().faith.hundredths();
    g.districts.get_mut(site).unwrap().construction =
        c6_sim::production::ConstructionStatus::Placed;
    assert!(!advertised(&r, &g, &cmd));
    assert!(air::validate(&r, &g, PlayerId(0), &cmd).is_err());
    g.districts.get_mut(site).unwrap().construction =
        c6_sim::production::ConstructionStatus::Complete;
    assert!(advertised(&r, &g, &cmd));
    air::apply(&r, &mut g, PlayerId(0), cmd);
    assert!(!g.systems.religion.surviving_dar_e_mehr.contains(&city));
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().faith.hundredths(),
        before
    );
}
