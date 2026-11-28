use c6_sim::model::DistrictKind;
use c6_sim::{
    MovementPoints,
    action_space::{ActionFamily, Availability},
    air::{self, Base, BombingTarget, Command},
    content::stock_ruleset,
    culture,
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
fn stock_air_attack_pillages_an_exposed_improvement_with_no_damage_roll() {
    let (rules, mut game, bomber) = fixture();
    let actor = PlayerId(0);
    let plot = PlotId(4);
    let strike = Command::Strike {
        unit: bomber,
        target: air::Target::Plot(plot),
    };
    game.units.get_mut(bomber).unwrap().hp = 49;
    assert!(air::validate(&rules, &game, actor, &strike).is_err());
    game.units
        .get_mut(bomber)
        .unwrap()
        .promotions
        .insert("superfortress".into());
    let rng = game.rng.clone();
    let gold = game.players.get(actor).unwrap().gold.cents();
    let mover = game.units.get_mut(bomber).unwrap();
    mover.attacks_remaining = 2;
    let movement = mover.movement;
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let strike = engine_command(strike);
    let view = sim.player_view().unwrap();
    assert!(view.allows(&strike).unwrap());
    assert!(
        view.air_options(bomber)
            .iter()
            .any(|family| family.choices.contains(&strike))
    );
    sim.execute(actor, strike).unwrap();
    let tile = sim.game.board.get(plot).unwrap();
    assert!(tile.improvement.as_ref().unwrap().pillaged);
    assert_eq!(sim.game.rng, rng);
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), gold);
    let bomber = sim.game.units.get(bomber).unwrap();
    assert_eq!(bomber.attacks_remaining, 1);
    assert_eq!(bomber.movement, movement);
}

#[test]
fn stock_air_attack_pillages_the_highest_cost_building_before_its_district() {
    let (rules, mut game, bomber) = fixture();
    let actor = PlayerId(0);
    let plot = PlotId(3);
    let campus = district(
        &mut game,
        plot.0,
        DistrictKind::Campus,
        &["library", "university", "research_lab"],
    );
    let strike = Command::Strike {
        unit: bomber,
        target: air::Target::Plot(plot),
    };
    let mut damaged = game.clone();
    damaged.districts.get_mut(campus).unwrap().pillaged = true;
    air::apply(&rules, &mut damaged, actor, strike.clone());
    assert!(
        !damaged
            .districts
            .get(campus)
            .unwrap()
            .buildings
            .is_unpillaged("research_lab")
    );
    for building in ["research_lab", "university", "library"] {
        refresh_bomber(&mut game, bomber);
        air::validate(&rules, &game, actor, &strike).unwrap();
        air::apply(&rules, &mut game, actor, strike.clone());
        let district = game.districts.get(campus).unwrap();
        assert!(!district.buildings.is_unpillaged(building));
        assert!(!district.pillaged);
    }
    refresh_bomber(&mut game, bomber);
    air::apply(&rules, &mut game, actor, strike);
    assert!(game.districts.get(campus).unwrap().pillaged);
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
fn district_building_choices_are_complete_and_follow_dependency_order() {
    let (r, mut g, bomber) = fixture();
    let district = district(
        &mut g,
        5,
        DistrictKind::Campus,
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
        assert!(!choices(&r, &g, bomber).contains(&bare));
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
    assert!(!choices(&r, &g, bomber).iter().any(|c| matches!(c, Command::Pillage { target: BombingTarget::District(id), .. } if *id == district)));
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
fn bombing_pillaged_airstrip_defers_evacuation_and_uses_city_order() {
    let (r, mut g, bomber) = fixture();
    improvement(&mut g, 4, "airstrip");
    let first = unit(&mut g, 1, "bomber", 4);
    let second = unit(&mut g, 1, "bomber", 4);
    let third = unit(&mut g, 1, "bomber", 4);
    air::reconcile(&r, &mut g);
    sync(&mut g);
    assert_eq!(
        g.systems.air.aircraft[&first].base,
        Base::Airstrip(PlotId(4))
    );
    let city = g.players.get(PlayerId(1)).unwrap().cities[0];
    let nearer = self::city(&mut g, 1, 5);
    air::apply(
        &r,
        &mut g,
        PlayerId(0),
        command(bomber, BombingTarget::Improvement(PlotId(4))),
    );
    assert_eq!(
        g.systems.air.aircraft[&first].base,
        Base::Airstrip(PlotId(4))
    );
    air::validate_state(&r, &g).unwrap();
    air::on_player_turn(&r, &mut g, PlayerId(1));
    assert_eq!(g.systems.air.aircraft[&first].base, Base::City(city));
    assert_eq!(g.units.get(first).unwrap().plot, PlotId(8));
    assert!(g.units.get(first).unwrap().movement.is_empty());
    assert_eq!(g.systems.air.aircraft[&second].base, Base::City(nearer));
    assert!(!g.units.contains(third));
    air::validate_state(&r, &g).unwrap();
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
fn negotiated_city_transfer_evacuates_only_aircraft_based_in_transferred_infrastructure() {
    use c6_sim::diplomacy::{self, Command as Deal, Terms};

    let (mut r, mut g, recipient_bomber) = fixture();
    g.systems.npc.villages.clear();
    let (recipient, former_owner) = (PlayerId(0), PlayerId(1));
    g.diplomacy.relation_mut(recipient, former_owner).at_war = false;
    r.units.get_mut("fighter").unwrap().movement = 3;
    r.units.get_mut("bomber").unwrap().movement = 5;
    let transferred = g.players.get(former_owner).unwrap().cities[0];
    let aerodrome = district(&mut g, 6, DistrictKind::Aerodrome, &[]);
    let airstrip = Base::Airstrip(PlotId(10));
    let fallback = Base::Airstrip(PlotId(12));
    improvement(&mut g, 10, "airstrip");
    improvement(&mut g, 12, "airstrip");
    g.cities
        .get_mut(transferred)
        .unwrap()
        .territory
        .extend([PlotId(6), PlotId(8), PlotId(10)]);

    city(&mut g, 1, 13);
    let refuge = city(&mut g, 1, 17);
    city(&mut g, 1, 29);
    unit(&mut g, 1, "fighter", 13);
    let residents = [
        unit(&mut g, 1, "fighter", 12),
        unit(&mut g, 1, "fighter", 12),
    ];
    let evacuated_bomber = unit(&mut g, 1, "bomber", 10);
    let second_bomber = unit(&mut g, 1, "bomber", 10);
    let patrolling_fighter = unit(&mut g, 1, "fighter", 6);
    // Share the plot in the fixture so that only the recorded base distinguishes them.
    let carrier = unit(&mut g, 0, "aircraft_carrier", 10);
    let carrier_plane = unit(&mut g, 0, "fighter", 10);
    air::reconcile(&r, &mut g);
    g.units.get_mut(patrolling_fighter).unwrap().plot = PlotId(4);
    g.systems
        .air
        .aircraft
        .get_mut(&patrolling_fighter)
        .unwrap()
        .patrol = Some(PlotId(4));
    air::validate_state(&r, &g).unwrap();
    assert_eq!(
        g.systems.air.aircraft[&carrier_plane].base,
        Base::Carrier(carrier)
    );
    assert_eq!(g.systems.air.aircraft[&evacuated_bomber].base, airstrip);

    // The fallback Airstrip is the only candidate in range of the Aerodrome.
    // Its remaining slot goes to a bomber from the departing Airstrip first.
    assert_eq!(g.board.distance(PlotId(6), PlotId(12)), Some(6));
    for plot in [PlotId(13), PlotId(17), PlotId(29)] {
        assert!(g.board.distance(PlotId(6), plot).unwrap() > 6);
    }
    assert!(air::can_deploy(&r, &g, former_owner, PlotId(29)));
    assert!(g.board.distance(PlotId(10), PlotId(29)).unwrap() > 10);

    diplomacy::apply_checked(
        &r,
        &mut g,
        former_owner,
        Deal::Propose {
            target: recipient,
            give: Terms {
                cities: vec![transferred],
                ..Default::default()
            },
            receive: Terms::default(),
            duration: 30,
        },
    )
    .unwrap();
    let mut rng = g.rng.clone();
    // The City Center is on the map edge, so four adjacent claims leave two draws.
    for _ in 0..2 {
        rng.gameplay.next_u64();
    }
    diplomacy::apply_checked(
        &r,
        &mut g,
        recipient,
        Deal::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();

    assert_eq!(g.cities.get(transferred).unwrap().owner, recipient);
    assert_eq!(g.rng, rng);
    assert_eq!(
        g.systems.air.aircraft[&second_bomber],
        air::Aircraft {
            base: fallback,
            patrol: None,
        }
    );
    let bomber = g.units.get(second_bomber).unwrap();
    assert_eq!((bomber.owner, bomber.plot), (former_owner, PlotId(12)));
    assert_eq!(bomber.movement, MovementPoints::ZERO);
    assert_eq!(
        g.systems.air.aircraft[&evacuated_bomber].base,
        Base::City(refuge)
    );
    assert!(!g.units.contains(patrolling_fighter));
    assert!(
        !g.players
            .get(former_owner)
            .unwrap()
            .units
            .contains(&patrolling_fighter)
    );
    assert!(!g.systems.air.aircraft.contains_key(&patrolling_fighter));
    for plane in residents {
        assert_eq!(g.systems.air.aircraft[&plane].base, fallback);
        assert!(!g.units.get(plane).unwrap().movement.is_empty());
    }
    assert_eq!(
        g.systems.air.aircraft[&carrier_plane].base,
        Base::Carrier(carrier)
    );
    assert!(!g.units.get(carrier_plane).unwrap().movement.is_empty());
    for base in [Base::Aerodrome(aerodrome), airstrip] {
        assert!(!air::base_access(&r, &g, former_owner, base));
        assert!(air::base_access(&r, &g, recipient, base));
    }
    for base in [Base::Aerodrome(aerodrome), Base::Carrier(carrier)] {
        air::validate(
            &r,
            &g,
            recipient,
            &Command::Rebase {
                unit: recipient_bomber,
                base,
            },
        )
        .unwrap();
    }
    assert!(
        air::validate(
            &r,
            &g,
            recipient,
            &Command::Rebase {
                unit: recipient_bomber,
                base: airstrip,
            }
        )
        .is_err()
    );
    air::validate_state(&r, &g).unwrap();
}

#[test]
fn city_transfer_evacuates_parked_and_deployed_airstrip_children_after_improvement_removal() {
    let (mut r, mut g, recipient_bomber) = fixture();
    g.systems.npc.villages.clear();
    g.board.clear_rivers();
    g.systems.geography = Default::default();
    g.systems.environment = Default::default();
    let (recipient, former_owner) = (PlayerId(0), PlayerId(1));
    let transferred = g.players.get(former_owner).unwrap().cities[0];
    let origin = PlotId(10);
    let refuge = PlotId(14);
    let occupied = PlotId(13);
    let patrol = PlotId(9);
    let fallback = Base::Airstrip(refuge);
    // The former owner retains a city beyond the Fighters' rebase range.
    let retained_center = PlotId(16);
    let retained = city(&mut g, former_owner.0, retained_center.0);
    g.cities.get_mut(retained).unwrap().territory.insert(refuge);
    r.units.get_mut("fighter").unwrap().movement = 2;
    g.cities
        .get_mut(transferred)
        .unwrap()
        .territory
        .extend([PlotId(8), origin, occupied]);
    for (id, city) in g.cities.iter_mut() {
        city.territory.insert(city.plot);
        let center = g.districts.insert(District {
            city: id,
            kind: DistrictKind::CityCenter,
            plot: city.plot,
            ..Default::default()
        });
        city.districts.push(center);
        g.board.get_mut(city.plot).unwrap().district = Some(center);
    }
    improvement(&mut g, origin.0, "airstrip");
    improvement(&mut g, refuge.0, "airstrip");
    improvement(&mut g, occupied.0, "mine");
    unit(&mut g, former_owner.0, "fighter", refuge.0);
    let parked = unit(&mut g, former_owner.0, "fighter", origin.0);
    let deployed = unit(&mut g, former_owner.0, "fighter", origin.0);
    let lost = unit(&mut g, former_owner.0, "fighter", origin.0);
    air::reconcile(&r, &mut g);
    for aircraft in [parked, deployed, lost] {
        assert_eq!(
            g.systems.air.aircraft[&aircraft].base,
            Base::Airstrip(origin)
        );
    }
    g.units.get_mut(deployed).unwrap().plot = patrol;
    g.systems.air.aircraft.get_mut(&deployed).unwrap().patrol = Some(patrol);
    unit(&mut g, recipient.0, "tank", occupied.0);
    sync(&mut g);
    assert_eq!(g.board.distance(origin, refuge), Some(4));
    assert_eq!(g.board.distance(patrol, refuge), Some(5));
    assert_eq!(g.board.distance(origin, retained_center), Some(6));

    // While the old owner still has an improvement on this occupied plot,
    // stock Airstrip occupation prevents pairing any Airstrip destination.
    assert!(
        air::validate(
            &r,
            &g,
            former_owner,
            &Command::Rebase {
                unit: parked,
                base: fallback,
            }
        )
        .is_err()
    );
    engine::transfer_city(&r, &mut g, transferred, recipient).unwrap();

    for aircraft in [parked, deployed] {
        let unit = g.units.get(aircraft).unwrap();
        assert_eq!(unit.plot, refuge);
        assert_eq!(unit.owner, former_owner);
        assert_eq!(unit.movement, MovementPoints::ZERO);
        assert_eq!(
            g.systems.air.aircraft[&aircraft],
            air::Aircraft {
                base: fallback,
                patrol: None,
            }
        );
    }
    assert!(!g.units.contains(lost));
    assert!(!g.systems.air.aircraft.contains_key(&lost));
    assert_eq!(g.improvement_owner(origin), Some(recipient));

    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(
        recipient,
        engine_command(Command::Rebase {
            unit: recipient_bomber,
            base: Base::Airstrip(origin),
        }),
    )
    .unwrap();
    let loaded =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(loaded.game.improvement_owner(origin), Some(recipient));
    for (aircraft, base) in [
        (recipient_bomber, Base::Airstrip(origin)),
        (parked, fallback),
        (deployed, fallback),
    ] {
        assert_eq!(loaded.game.systems.air.aircraft[&aircraft].base, base);
    }
    assert!(!loaded.game.units.contains(lost));
}

#[test]
fn military_city_capture_evacuates_an_aerodrome_patrol_outside_defensive_sites() {
    let (r, mut g, _) = fixture();
    let captured = g.players.get(PlayerId(1)).unwrap().cities[0];
    let refuge = city(&mut g, 1, 12);
    let aerodrome = district(&mut g, 6, DistrictKind::Aerodrome, &[]);
    g.cities
        .get_mut(captured)
        .unwrap()
        .territory
        .extend([PlotId(6), PlotId(8)]);
    g.cities.get_mut(captured).unwrap().hp = 1;
    let bomber = unit(&mut g, 1, "bomber", 8);
    let fighter = unit(&mut g, 1, "fighter", 6);
    let attacker = unit(&mut g, 0, "tank", 7);
    air::reconcile(&r, &mut g);
    assert_eq!(g.systems.air.aircraft[&bomber].base, Base::City(captured));
    assert_eq!(
        g.systems.air.aircraft[&fighter].base,
        Base::Aerodrome(aerodrome)
    );
    let patrol = PlotId(5);
    g.units.get_mut(fighter).unwrap().plot = patrol;
    g.systems.air.aircraft.get_mut(&fighter).unwrap().patrol = Some(patrol);
    sync(&mut g);
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(
        PlayerId(0),
        engine::Command::Attack {
            mode: engine::AttackMode::Melee,
            attacker,
            target: engine::AttackTarget::City(captured),
        },
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(captured).unwrap().owner, PlayerId(0));
    assert!(!sim.game.units.contains(bomber));
    assert_eq!(
        sim.game.systems.air.aircraft[&fighter],
        air::Aircraft {
            base: Base::City(refuge),
            patrol: None,
        }
    );
    assert_eq!(sim.game.units.get(fighter).unwrap().plot, PlotId(12));
    air::validate_state(&sim.rules, &sim.game).unwrap();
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
        expected_rng.gameplay.below(12).unwrap();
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
fn stock_strategic_bombing_still_rolls_both_reactions_after_lethal_interception() {
    let (r, mut g, bomber) = fixture();
    let fighter = unit(&mut g, 1, "fighter", 8);
    air::reconcile(&r, &mut g);
    g.units.get_mut(fighter).unwrap().plot = PlotId(5);
    g.systems.air.aircraft.get_mut(&fighter).unwrap().patrol = Some(PlotId(5));
    unit(&mut g, 1, "anti_air_gun", 5);
    g.units.get_mut(bomber).unwrap().hp = 1;
    g.units
        .get_mut(bomber)
        .unwrap()
        .promotions
        .insert("superfortress".into());
    let plot = PlotId(4);
    let cmd = command(bomber, BombingTarget::Improvement(plot));
    let mut expected = g.rng.clone();
    for _ in 0..3 {
        expected.gameplay.below(12).unwrap();
    }
    let events = air::apply(&r, &mut g, PlayerId(0), cmd);
    assert_eq!(g.rng, expected);
    assert!(!g.units.contains(bomber));
    assert!(g.units.get(fighter).unwrap().hp < 100);
    assert!(
        !g.board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert!(
        events
            .iter()
            .any(|event| event.contains("Strategic bombing failed"))
    );
}

#[test]
fn stock_strategic_bombing_checks_mission_damage_before_kill_healing() {
    let (mut rules, mut game, bomber) = fixture();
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
}

#[test]
fn gathering_storm_aerodrome_capacity_controls_rebase_permissions() {
    let (r, mut g, _) = fixture();
    let actor = PlayerId(1);
    let plot = PlotId(4);
    let aerodrome = district(&mut g, plot.0, DistrictKind::Aerodrome, &[]);
    let base = Base::Aerodrome(aerodrome);
    assert_eq!(air::base_info(&r, &g, base), Some((Some(actor), plot, 2)));

    let buildings = &mut g.districts.get_mut(aerodrome).unwrap().buildings;
    buildings.install("hangar".into());
    buildings.install("airport".into());
    for (hangar_pillaged, airport_pillaged, slots) in [
        (true, true, 2),
        (false, true, 3),
        (true, false, 3),
        (false, false, 4),
    ] {
        let buildings = &mut g.districts.get_mut(aerodrome).unwrap().buildings;
        buildings.set_pillaged("hangar", hangar_pillaged);
        buildings.set_pillaged("airport", airport_pillaged);
        assert_eq!(
            air::base_info(&r, &g, base),
            Some((Some(actor), plot, slots))
        );
    }

    for _ in 0..4 {
        unit(&mut g, 1, "fighter", plot.0);
    }
    let inbound = unit(&mut g, 1, "fighter", 8);
    air::reconcile(&r, &mut g);
    air::validate_state(&r, &g).unwrap();
    sync(&mut g);
    let rebase = Command::Rebase {
        unit: inbound,
        base,
    };
    let assert_rebase_permission = |g: &Game, allowed| {
        let mut sim = Simulator {
            rules: r.clone().into(),
            game: g.clone(),
        };
        sim.game.active_player = actor;
        let orders = sim.player_view().unwrap().air_options(inbound);
        assert_eq!(
            orders.iter().any(|family| {
                !matches!(family.availability, Availability::Unconfirmed { .. })
                    && matches!(&family.choices, ActionFamily::Air(orders) if orders.contains(&rebase))
            }),
            allowed
        );
        assert_eq!(air::validate(&r, g, actor, &rebase).is_ok(), allowed);
    };
    assert_rebase_permission(&g, false);

    let person = g.systems.culture.people.len() as u32;
    g.systems.culture.people.push(culture::Person {
        definition: "marina_raskova".into(),
        owner: actor,
        charges: 1,
        location: culture::PersonLocation::OnMap {
            plot,
            embarked: false,
            movement: MovementPoints::from_whole(4),
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    let retire = culture::Command::Activate {
        person,
        target: culture::Target::District(aerodrome),
    };
    culture::validate(&r, &g, actor, &retire).unwrap();
    culture::apply(&r, &mut g, actor, retire);
    assert_eq!(air::base_info(&r, &g, base), Some((Some(actor), plot, 5)));
    assert_rebase_permission(&g, true);
    air::apply(&r, &mut g, actor, rebase);
    assert_eq!(g.systems.air.aircraft[&inbound].base, base);
    air::validate_state(&r, &g).unwrap();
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
