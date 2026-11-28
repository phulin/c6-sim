use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
#[path = "support/owner_activation.rs"]
mod owner_activation;
use c6_sim::{
    content::stock_ruleset,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    tactics::{self, Command, PillageTarget},
};
fn fixture() -> (Ruleset, Game) {
    fixture_with_speed(GameSpeed::Standard)
}

fn fixture_with_speed(game_speed: GameSpeed) -> (Ruleset, Game) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            game_speed,
            ..Default::default()
        },
    )
    .unwrap();
    g.units = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut g.board.plots {
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        p.hills = false;
        p.owner = None;
        p.city = None;
        p.district = None;
        p.improvement = None;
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
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        charges: 3,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn act(r: &Ruleset, g: &mut Game, c: Command) {
    assert!(tactics::validate(r, g, PlayerId(0), &c).is_ok(), "{c:?}");
    tactics::apply(r, g, PlayerId(0), c);
}

fn repair(unit: UnitId, target: PillageTarget) -> c6_sim::Command {
    c6_sim::Command::System(c6_sim::systems::SystemCommand::Tactics(Command::Repair {
        unit,
        target,
    }))
}

#[test]
fn improvement_repair_checks_charges_territory_drought_and_coastal_flooding() {
    use c6_sim::{MovementPoints, engine::Simulator};

    let (mut rules, mut game) = fixture();
    rules.units.get_mut("builder").unwrap().worker.repair = false;
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let city_state = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    let plot = PlotId(0);
    let worker = unit(&mut game, 0, "builder", plot.0);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let tactical = repair(worker, PillageTarget::Improvement);
    let alias = c6_sim::Command::RepairTile { builder: worker };
    let home = (Some(actor), 0);
    let neutral = (None, 0);
    let city_state_minor_envoys = (Some(city_state), 2);
    let city_state_suzerain = (Some(city_state), 3);
    let cases = [
        ("builder", 1, 1, home, "farm", false, false, true),
        (
            "military_engineer",
            0,
            1,
            neutral,
            "farm",
            false,
            false,
            false,
        ),
        ("legion", 1, 0, neutral, "farm", false, false, false),
        ("legion", 1, 1, neutral, "farm", false, false, true),
        ("toa", 1, 1, (Some(rival), 0), "farm", false, false, false),
        (
            "toa",
            1,
            1,
            city_state_minor_envoys,
            "farm",
            false,
            false,
            false,
        ),
        ("toa", 1, 1, city_state_suzerain, "farm", true, false, true),
        ("builder", 1, 1, home, "farm", true, false, false),
        ("builder", 1, 1, neutral, "farm", true, false, false),
        ("builder", 1, 1, neutral, "mine", true, false, true),
        (
            "builder",
            1,
            1,
            city_state_suzerain,
            "farm",
            false,
            true,
            false,
        ),
        ("builder", 1, 1, home, "farm", false, true, false),
        ("nau", 1, 1, neutral, "fishing_boats", false, false, true),
        (
            "builder",
            1,
            1,
            neutral,
            "fishing_boats",
            false,
            false,
            true,
        ),
        ("great_prophet", 1, 1, neutral, "farm", false, false, false),
        ("missionary", 1, 1, neutral, "farm", false, false, false),
        ("archaeologist", 1, 1, neutral, "farm", false, false, false),
        ("naturalist", 1, 1, neutral, "farm", false, false, false),
        ("mountie", 1, 1, neutral, "farm", false, false, false),
    ];
    for case @ (kind, charges, quarters, (owner, envoys), improvement, drought, flooded, allowed) in
        cases
    {
        let game = &mut sim.game;
        game.players
            .get_mut(actor)
            .unwrap()
            .envoys
            .insert(city_state, envoys);
        let worker = game.units.get_mut(worker).unwrap();
        worker.kind = kind.into();
        worker.charges = charges;
        worker.movement = MovementPoints::from_quarters(quarters);
        worker.embarked = kind == "builder" && improvement == "fishing_boats";
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = if improvement == "fishing_boats" {
            Terrain::Coast
        } else {
            Terrain::Grassland
        };
        tile.owner = owner;
        tile.improvement = Some(Improvement {
            kind: improvement.into(),
            pillaged: true,
        });
        let hazard = game.systems.environment.hazards.entry(plot).or_default();
        hazard.drought_until = if drought { game.turn + 1 } else { 0 };
        hazard.flooded = flooded;
        hazard.fallout_until = game.turn + 1;
        c6_sim::visibility::refresh_visibility(&sim.rules, game);

        let view = sim.player_view().unwrap();
        for command in [&tactical, &alias] {
            assert_eq!(sim.validate(actor, command).is_ok(), allowed, "{case:?}");
            assert_eq!(view.allows(command).unwrap(), allowed, "{case:?}");
        }
    }
}

#[test]
fn repair_road_and_improvement_are_independent_and_cost_no_charge() {
    use c6_sim::{MovementPoints, RouteTier, engine::Simulator};

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let plot = PlotId(0);
    let worker = unit(&mut game, 0, "military_engineer", plot.0);
    game.units.get_mut(worker).unwrap().charges = 1;
    let tile = game.board.get_mut(plot).unwrap();
    tile.road = RouteTier::Railroad;
    tile.route_pillaged = true;
    tile.improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: true,
    });
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let improvement = repair(worker, PillageTarget::Improvement);
    let road = repair(worker, PillageTarget::Route);
    let options = sim.player_view().unwrap().tactical_options(worker);
    for command in [&improvement, &road] {
        assert!(
            options
                .iter()
                .any(|family| family.choices.contains(command))
        );
    }

    sim.execute(actor, c6_sim::Command::RepairTile { builder: worker })
        .unwrap();
    let tile = sim.game.board.get_mut(plot).unwrap();
    assert!(!tile.improvement.as_ref().unwrap().pillaged);
    assert!(tile.route_is_pillaged());
    tile.improvement.as_mut().unwrap().pillaged = true;
    tile.owner = Some(PlayerId(1));
    sim.game
        .systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .flooded = true;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!sim.player_view().unwrap().allows(&road).unwrap());
    assert!(sim.validate(actor, &road).is_err());

    let unit = sim.game.units.get_mut(worker).unwrap();
    unit.movement = MovementPoints::from_quarters(1);
    unit.charges = 0;
    assert!(!sim.player_view().unwrap().allows(&road).unwrap());
    assert!(sim.validate(actor, &road).is_err());
    let unit = sim.game.units.get_mut(worker).unwrap();
    unit.charges = 1;
    unit.kind = "great_prophet".into();
    assert!(!sim.player_view().unwrap().allows(&road).unwrap());
    assert!(sim.validate(actor, &road).is_err());
    sim.game.units.get_mut(worker).unwrap().kind = "military_engineer".into();

    assert!(sim.player_view().unwrap().allows(&road).unwrap());
    sim.execute(actor, road).unwrap();
    let tile = sim.game.board.get(plot).unwrap();
    assert_eq!(tile.operational_route(), RouteTier::Railroad);
    assert!(tile.improvement.as_ref().unwrap().pillaged);
    let unit = sim.game.units.get(worker).unwrap();
    assert_eq!(unit.movement, MovementPoints::ZERO);
    assert_eq!(unit.charges, 1);
}

#[test]
fn repair_finishes_linked_movement_even_when_the_improvement_setter_refuses() {
    use c6_sim::MovementPoints;

    let (rules, mut game) = fixture();
    let plot = PlotId(0);
    let worker = unit(&mut game, 0, "military_engineer", plot.0);
    let escort = unit(&mut game, 0, "warrior", plot.0);
    act(
        &rules,
        &mut game,
        Command::LinkEscort {
            military: escort,
            civilian: worker,
        },
    );
    let tile = game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Mountain;
    tile.improvement = Some(Improvement {
        kind: "mountain_tunnel".into(),
        pillaged: true,
    });

    act(
        &rules,
        &mut game,
        Command::Repair {
            unit: worker,
            target: PillageTarget::Improvement,
        },
    );
    assert!(
        game.board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    for member in [worker, escort] {
        let unit = game.units.get(member).unwrap();
        assert_eq!(unit.movement, MovementPoints::ZERO);
        assert_eq!(unit.activity, UnitActivity::Idle);
        assert_eq!(unit.charges, 3);
    }
}

#[test]
fn pillage_rewards_cost_and_repair_preserve_rng() {
    let (r, mut g) = fixture();
    let u = unit(&mut g, 0, "warrior", 0);
    let tile = g.board.get_mut(PlotId(0)).unwrap();
    tile.owner = Some(PlayerId(1));
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    let before = g.rng.clone();
    let gold = g.players.get(PlayerId(0)).unwrap().gold.cents();
    act(
        &r,
        &mut g,
        Command::Pillage {
            unit: u,
            target: PillageTarget::Improvement,
        },
    );
    assert!(
        g.board
            .get(PlotId(0))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert_eq!(
        g.units.get(u).unwrap().movement,
        c6_sim::MovementPoints::from_whole(1)
    );
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().gold.cents(),
        gold + 5000
    );
    assert_eq!(g.rng, before);
    assert!(
        tactics::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Pillage {
                unit: u,
                target: PillageTarget::Improvement
            }
        )
        .is_err()
    );
    g.board.get_mut(PlotId(0)).unwrap().owner = Some(PlayerId(0));
    let b = unit(&mut g, 0, "builder", 0);
    act(
        &r,
        &mut g,
        Command::Repair {
            unit: b,
            target: PillageTarget::Improvement,
        },
    );
    assert!(
        !g.board
            .get(PlotId(0))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert_eq!(g.units.get(b).unwrap().charges, 3);
    assert_eq!(g.rng, before);
}
#[test]
fn buildings_pillaged_before_district_and_persist_repair() {
    use c6_sim::{Simulator, engine::Command as EngineCommand, systems::SystemCommand};
    let (r, mut g) = fixture();
    g.world.victory_conditions = VictoryConditions::from_enabled(
        VictoryKind::ALL
            .into_iter()
            .filter(|&kind| kind != VictoryKind::Domination),
    );
    let u = unit(&mut g, 0, "warrior", 0);
    let owner = PlayerId(1);
    let actor = PlayerId(0);
    let center = PlotId(5);
    let campus = PlotId(0);
    let c = g.cities.insert(City {
        owner,
        founder: owner,
        plot: center,
        population: 1,
        amenities_bonus: 1,
        loyalty: 100,
        hp: 200,
        territory: [center, campus].into(),
        naval_access: Some(false),
        ..Default::default()
    });
    let city_center = g.districts.insert(District {
        city: c,
        plot: center,
        kind: DistrictKind::CityCenter,
        ..Default::default()
    });
    let d = g.districts.insert(District {
        city: c,
        plot: campus,
        kind: DistrictKind::Campus,
        buildings: ["library".into()].into(),
        construction_cost: 5400,
        ..Default::default()
    });
    g.cities.get_mut(c).unwrap().districts = vec![city_center, d];
    g.players.get_mut(owner).unwrap().cities.push(c);
    let tile = g.board.get_mut(center).unwrap();
    tile.owner = Some(owner);
    tile.district = Some(city_center);
    tile.city = Some(c);
    let tile = g.board.get_mut(campus).unwrap();
    tile.owner = Some(owner);
    tile.district = Some(d);
    let pillage = |target| {
        EngineCommand::System(SystemCommand::Tactics(Command::Pillage { unit: u, target }))
    };
    let mut sim = Simulator {
        rules: std::sync::Arc::new(r),
        game: g,
    };
    let rules = sim.rules.clone();
    let before = sim.game.rng.clone();
    let science = c6_sim::query::city_yields(&rules, &sim.game, c).science;
    let specialist_science = c6_sim::city_economy::specialist_yields(&rules, &sim.game, c).science;
    assert_eq!(specialist_science, 200);
    assert_eq!(
        c6_sim::city_economy::specialist_slots(&rules, &sim.game, d),
        1
    );
    assert!(
        sim.validate(actor, &pillage(PillageTarget::District))
            .is_err()
    );
    sim.execute(actor, pillage(PillageTarget::Building("library".into())))
        .unwrap();
    let inventory = &sim.game.districts.get(d).unwrap().buildings;
    assert!(inventory.is_installed("library"));
    assert!(inventory.is_pillaged("library"));
    assert_eq!(
        c6_sim::city_economy::specialist_slots(&rules, &sim.game, d),
        0
    );
    assert_eq!(
        c6_sim::city_economy::specialist_yields(&rules, &sim.game, c).science,
        0
    );
    assert_eq!(
        c6_sim::query::city_yields(&rules, &sim.game, c).science,
        science - rules.buildings["library"].yields.science - specialist_science
    );

    sim.game.units.get_mut(u).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
    let pillage_district = pillage(PillageTarget::District);
    sim.execute(actor, pillage_district.clone()).unwrap();
    restored.execute(actor, pillage_district).unwrap();
    assert_eq!(
        restored.snapshot_json().unwrap(),
        sim.snapshot_json().unwrap()
    );
    assert_eq!(sim.game.rng, before);
    let mut g = sim.game;
    assert!(g.districts.get(d).unwrap().pillaged);
    c6_sim::engine::transfer_city(&rules, &mut g, c, actor).unwrap();
    g.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("writing".into());
    assert!(!c6_sim::engine::grant_building(&rules, &mut g, c, "library").unwrap());
    let b = unit(&mut g, 0, "builder", 0);
    for target in [
        PillageTarget::District,
        PillageTarget::Building("library".into()),
    ] {
        assert!(
            tactics::validate(
                &rules,
                &g,
                PlayerId(0),
                &Command::Repair { unit: b, target }
            )
            .is_err()
        );
    }
    let mut sim = Simulator { rules, game: g };
    for target in [
        tactics::RepairTarget::District(d),
        tactics::RepairTarget::Building {
            district: d,
            building: "library".into(),
        },
    ] {
        let city = sim.game.cities.get_mut(c).unwrap();
        city.production = None;
        city.production_bank = Default::default();
        loop {
            use c6_sim::{engine::Obligation, research::ResearchKind};

            let view = sim.player_view().unwrap();
            let choice = [
                (ResearchKind::Technology, Obligation::Research),
                (ResearchKind::Civic, Obligation::Civic),
            ]
            .into_iter()
            .filter(|(_, need)| view.obligations().contains(need))
            .flat_map(|(kind, _)| view.research_options(kind))
            .find(|command| {
                matches!(
                    command,
                    c6_sim::engine::Command::ChooseResearch { .. }
                        | c6_sim::engine::Command::ChooseCivic { .. }
                )
            });
            let Some(choice) = choice else { break };
            sim.execute(actor, choice).unwrap();
        }
        let production = Production::Repair(target.clone());
        sim.execute(
            actor,
            c6_sim::engine::Command::SetProduction {
                city: c,
                production,
            },
        )
        .unwrap();
        let cost = tactics::repair_cost(&sim.rules, &sim.game, c, &target).unwrap();
        c6_sim::production::add(&sim.rules, &mut sim.game, c, cost).unwrap();
        owner_activation::next_activation(&mut sim, actor);
    }
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let g = sim.game;
    assert!(g.districts.get(d).unwrap().building_operational("library"));
}
#[test]
fn captured_settler_preserves_kind_and_clears_camp_on_entry() {
    let (r, mut g) = fixture();
    let warrior = unit(&mut g, 0, "warrior", 0);
    let to = g.board.neighbors(PlotId(0))[0];
    let settler = unit(&mut g, 1, "settler", to.0);
    g.world.camps.insert(to, c6_sim::npc::Camp::default());
    let before = g.rng.clone();
    act(
        &r,
        &mut g,
        Command::CaptureCivilian {
            unit: warrior,
            target: settler,
        },
    );
    assert!(!g.units.contains(settler));
    assert!(g.units.iter().any(|(_, unit)| {
        unit.owner == PlayerId(0) && unit.kind == "settler" && unit.plot == to
    }));
    assert!(!g.players.get(PlayerId(1)).unwrap().units.contains(&settler));
    assert!(!g.world.camps.contains_key(&to));
    assert_eq!(g.rng, before);
}
#[test]
fn formation_unlock_preserves_actor_escort_and_unlinks_consumed_escort() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 0, "warrior", 0);
    let to = g.board.neighbors(PlotId(0))[0];
    let b = unit(&mut g, 0, "warrior", to.0);
    let cmd = Command::FormFormation { unit: a, other: b };
    assert!(tactics::validate(&r, &g, PlayerId(0), &cmd).is_err());
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .insert("nationalism".into());
    let c = unit(&mut g, 0, "builder", 0);
    let d = unit(&mut g, 0, "builder", to.0);
    for (military, civilian) in [(a, c), (b, d)] {
        act(&r, &mut g, Command::LinkEscort { military, civilian });
    }
    let destination = g
        .board
        .neighbors(PlotId(0))
        .into_iter()
        .find(|&plot| c6_sim::query::can_enter(&r, &g, c, plot))
        .expect("fixture has an open adjacent plot for the Builder");
    let route = StandingOrder::MoveTo {
        destination: PlotId(0),
        allow_attack: false,
    };
    let d_state = g.units.get_mut(d).unwrap();
    d_state.standing_order = route;
    let partner_moves = d_state.movement;
    g.units.get_mut(b).unwrap().movement = c6_sim::MovementPoints::ZERO;
    let reversed = Command::FormFormation { unit: b, other: a };
    assert!(tactics::validate(&r, &g, PlayerId(0), &reversed).is_err());
    assert!(tactics::validate(&r, &g, PlayerId(0), &cmd).is_ok());
    assert_eq!(
        tactics::apply(&r, &mut g, PlayerId(0), cmd),
        ["tactical action completed"]
    );
    assert!(!g.units.contains(b));
    assert_eq!(g.units.get(a).unwrap().plot, PlotId(0));
    assert_eq!(
        g.units.get(a).unwrap().movement,
        c6_sim::MovementPoints::ZERO
    );
    assert_eq!(tactics::escort(&g, a), Some(c));
    assert_eq!(tactics::escort(&g, c), Some(a));
    assert_eq!(tactics::escort(&g, d), None);
    assert_eq!(g.units.get(d).unwrap().standing_order, route);
    assert_eq!(g.units.get(d).unwrap().movement, partner_moves);
    assert!(!g.units.get(c).unwrap().movement.is_empty());
    let move_companion = c6_sim::Command::MoveUnit {
        unit: c,
        to: destination,
    };
    let mut sim = c6_sim::Simulator {
        rules: r.clone().into(),
        game: g.clone(),
    };
    configuration_fixture::repair(&mut sim, PlayerId(0));
    assert!(sim.validate(PlayerId(0), &move_companion).is_err());
    act(&r, &mut sim.game, Command::UnlinkEscort { unit: c });
    sim.validate(PlayerId(0), &move_companion).unwrap();
    assert_eq!(
        tactics::combat_bonus(&r, &g, a, None, true, tactics::AttackMethod::Melee),
        10
    );
    g.units.remove(a);
    tactics::cleanup(&mut g);
    assert_eq!(tactics::escort(&g, c), None);
    assert!(!g.systems.tactics.units.contains_key(&a));
}
#[test]
fn formation_grants_promotions_once_in_definition_order() {
    let (r, mut g) = fixture_with_speed(GameSpeed::Quick);
    let actor = PlayerId(0);
    let survivor = unit(&mut g, actor.0, "warrior", 0);
    let adjacent = g.board.neighbors(PlotId(0))[0];
    let consumed = unit(&mut g, actor.0, "warrior", adjacent.0);
    g.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("nationalism".into());
    let source = g.units.get_mut(consumed).unwrap();
    source.experience = 200;
    source
        .promotions
        .extend(["tortoise", "amphibious", "commando", "volley", "unknown"].map(String::from));
    g.systems.tactics.promotion_levels.insert(consumed, 3);
    tactics::grant_free_promotion(&r, &mut g, consumed, 2).unwrap();

    act(
        &r,
        &mut g,
        Command::FormFormation {
            unit: survivor,
            other: consumed,
        },
    );

    let merged = g.units.get_mut(survivor).unwrap();
    assert_eq!(
        merged.promotions,
        ["tortoise", "amphibious"].map(String::from).into()
    );
    assert_eq!(merged.experience, 150);
    assert_eq!(tactics::promotion_level(&g, survivor), 3);
    assert_eq!(tactics::free_promotion_count(&g, survivor), 0);
    tactics::validate_state(&r, &g).unwrap();
    g.systems.tactics.promotion_levels.insert(survivor, 8);
    assert!(tactics::validate_state(&r, &g).is_err());
    g.systems.tactics.promotion_levels.insert(survivor, 3);

    let promote = Command::Promote {
        unit: survivor,
        promotion: "commando".into(),
    };
    let merged = g.units.get_mut(survivor).unwrap();
    merged.movement = c6_sim::MovementPoints::ONE;
    merged.experience -= 1;
    assert!(tactics::validate(&r, &g, actor, &promote).is_err());
    g.units.get_mut(survivor).unwrap().experience += 1;
    act(&r, &mut g, promote);
    assert_eq!(tactics::promotion_level(&g, survivor), 4);
    tactics::validate_state(&r, &g).unwrap();
}
#[test]
fn formation_keeps_the_larger_build_or_park_charge_count() {
    for (kind, actor_charges, target_charges) in [("legion", 0, 1), ("mountie", 2, 1)] {
        let (r, mut g) = fixture();
        let a = unit(&mut g, 0, kind, 0);
        let to = g.board.neighbors(PlotId(0))[0];
        let b = unit(&mut g, 0, kind, to.0);
        g.units.get_mut(a).unwrap().charges = actor_charges;
        g.units.get_mut(b).unwrap().charges = target_charges;
        g.players
            .get_mut(PlayerId(0))
            .unwrap()
            .civics
            .insert("nationalism".into());

        act(&r, &mut g, Command::FormFormation { unit: a, other: b });

        assert_eq!(
            g.units.get(a).unwrap().charges,
            actor_charges.max(target_charges)
        );
    }
}
#[test]
fn class_promotions_are_explicit_and_conditional() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 0, "warrior", 0);
    let b = unit(&mut g, 1, "warrior", 1);
    g.units.get_mut(a).unwrap().experience = 15;
    act(
        &r,
        &mut g,
        Command::Promote {
            unit: a,
            promotion: "tortoise".into(),
        },
    );
    assert_eq!(
        tactics::combat_bonus(&r, &g, a, Some(b), false, tactics::AttackMethod::Ranged),
        10
    );
    assert_eq!(
        tactics::combat_bonus(&r, &g, a, Some(b), true, tactics::AttackMethod::Melee),
        0
    );
    g.units.get_mut(a).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    g.units.get_mut(a).unwrap().experience = 50;
    assert!(
        tactics::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Promote {
                unit: a,
                promotion: "volley".into()
            }
        )
        .is_err()
    );
}

#[test]
fn stock_promotion_requires_movement_and_no_queued_order() {
    use UnitActivity::{Active, Attacked, Idle};
    use c6_sim::{
        MovementPoints, Simulator, engine::Command as EngineCommand, systems::SystemCommand,
    };

    let actor = PlayerId(0);
    let partial = MovementPoints::from_quarters(1);
    let no_order = StandingOrder::None;
    let queued_fortify = StandingOrder::Waiting {
        activity: WaitingActivity::Operation,
        operation: Some(WaitingOperation::Fortify),
    };
    let sentry = StandingOrder::Waiting {
        activity: WaitingActivity::Sentry,
        operation: None,
    };
    let route = StandingOrder::MoveTo {
        destination: PlotId(1),
        allow_attack: false,
    };
    let explore = StandingOrder::AutomateExploration;
    for (authored, movement, order, activity, allowed) in [
        (false, MovementPoints::ZERO, no_order, Idle, false),
        (false, partial, queued_fortify, Idle, false),
        (false, partial, route, Active, false),
        (false, partial, explore, Active, false),
        (false, partial, sentry, Idle, true),
        (false, partial, StandingOrder::Hold, Idle, true),
        (false, partial, StandingOrder::Sleep, Idle, true),
        (false, partial, no_order, Active, true),
        (false, partial, no_order, Attacked, true),
        (true, partial, queued_fortify, Idle, true),
        (true, partial, route, Active, true),
    ] {
        let (mut rules, mut game) = fixture();
        if authored {
            rules.id = "authored-tactics".into();
            game.ruleset_id.clone_from(&rules.id);
        }
        let veteran = unit(&mut game, actor.0, "warrior", 0);
        let state = game.units.get_mut(veteran).unwrap();
        let attacks_remaining = u32::from(activity != Attacked);
        let fortified = order == sentry;
        state.hp = 30;
        state.experience = 15;
        state.movement = movement;
        state.standing_order = order;
        state.activity = activity;
        state.attacks_remaining = attacks_remaining;
        state.fortified = fortified;
        state.fortified_turns = 2 * u8::from(fortified);
        let mut sim = Simulator {
            rules: rules.into(),
            game,
        };
        let tactical = Command::Promote {
            unit: veteran,
            promotion: "battlecry".into(),
        };
        let command = EngineCommand::System(SystemCommand::Tactics(tactical.clone()));

        let view = sim.player_view().unwrap();
        assert_eq!(view.can_promote(veteran, "battlecry"), allowed);
        assert_eq!(view.action_space().unwrap().contains(&command), allowed);
        assert_eq!(
            tactics::validate(&sim.rules, &sim.game, actor, &tactical).is_ok(),
            allowed
        );
        assert_eq!(sim.execute(actor, command).is_ok(), allowed);
        let state = sim.game.units.get(veteran).unwrap();
        assert_eq!(state.promotions.contains("battlecry"), allowed);
        assert_eq!(state.attacks_remaining, attacks_remaining);
        assert_eq!(state.experience, 15);
        assert_eq!(state.fortified, fortified);
        assert_eq!(state.fortified_turns, 2 * u8::from(fortified));
        assert_eq!(state.hp, if allowed { 80 } else { 30 });
        assert_eq!(
            state.movement,
            if allowed {
                MovementPoints::ZERO
            } else {
                movement
            }
        );
        if !authored {
            assert_eq!(state.activity, activity);
            assert_eq!(state.standing_order, order);
            assert_eq!(state.recovery_eligible, None);
        }
    }
}

#[test]
fn stock_promotion_thresholds_are_fixed_and_authored_thresholds_scale() {
    use c6_sim::{Simulator, engine::Command as EngineCommand, systems::SystemCommand};

    let actor = PlayerId(0);
    for (speed, authored, first, second) in [
        (GameSpeed::Quick, false, 15, 45),
        (GameSpeed::Marathon, false, 15, 45),
        (GameSpeed::Online, true, 7, 22),
        (GameSpeed::Quick, true, 10, 30),
        (GameSpeed::Standard, true, 15, 45),
        (GameSpeed::Epic, true, 22, 67),
        (GameSpeed::Marathon, true, 45, 135),
    ] {
        let (mut rules, mut game) = fixture_with_speed(speed);
        if authored {
            rules.id = "authored-tactics".into();
            game.ruleset_id.clone_from(&rules.id);
        }
        let veteran = unit(&mut game, actor.0, "warrior", 0);
        let mut sim = Simulator {
            rules: rules.into(),
            game,
        };
        for (level, promotion, threshold) in [(1, "battlecry", first), (2, "commando", second)] {
            let tactic = Command::Promote {
                unit: veteran,
                promotion: promotion.into(),
            };
            let command = EngineCommand::System(SystemCommand::Tactics(tactic));
            for (xp, ready) in [(threshold - 1, false), (threshold, true)] {
                let unit = sim.game.units.get_mut(veteran).unwrap();
                unit.movement = c6_sim::MovementPoints::ONE;
                unit.experience = xp;

                let view = sim.player_view().unwrap();
                let offered = view
                    .promotion_options(veteran)
                    .any(|choice| choice == promotion);
                assert_eq!(offered, ready, "{speed:?} {promotion} at {xp} XP");
                assert_eq!(view.allows(&command).unwrap(), ready);
                assert_eq!(
                    tactics::experience_gain(
                        &sim.rules,
                        &sim.game,
                        veteran,
                        tactics::Experience::CityDefense,
                    ),
                    u32::from(!ready)
                );
                assert_eq!(sim.execute(actor, command.clone()).is_ok(), ready);
            }
            assert_eq!(tactics::promotion_level(&sim.game, veteran), level);
            assert_eq!(sim.game.units.get(veteran).unwrap().experience, threshold);
            if level == 1 {
                // A formation can inherit abilities without gaining an earned level.
                sim.game
                    .units
                    .get_mut(veteran)
                    .unwrap()
                    .promotions
                    .insert("tortoise".into());
            }
        }
    }
}

#[test]
fn field_formation_admission_matches_checked_commands_and_action_masks() {
    use c6_sim::{Simulator, engine::Command as EngineCommand, systems::SystemCommand};

    let actor = PlayerId(0);
    for (kind, same_plot, authored, allowed) in [
        ("warrior", true, false, false),
        ("warrior", true, true, true),
        ("warrior", false, false, true),
        ("warrior_monk", false, false, true),
        ("galley", false, false, true),
        ("aircraft_carrier", false, false, false),
        ("aircraft_carrier", false, true, true),
        ("giant_death_robot", false, false, false),
        ("anti_air_gun", false, false, false),
        ("fighter", false, false, false),
    ] {
        let (mut rules, mut game) = fixture();
        if authored {
            rules.id = "authored-tactics".into();
            game.ruleset_id.clone_from(&rules.id);
        }
        let first_plot = PlotId(0);
        let second_plot = if same_plot {
            first_plot
        } else {
            game.board.neighbors(first_plot)[0]
        };
        let first = unit(&mut game, actor.0, kind, first_plot.0);
        let second = unit(&mut game, actor.0, kind, second_plot.0);
        let naval = rules.units[kind].domain == c6_sim::rules::Domain::Sea;
        if naval {
            game.board.get_mut(first_plot).unwrap().terrain = Terrain::Coast;
        }
        if naval || kind == "warrior" && !same_plot {
            game.board.get_mut(second_plot).unwrap().terrain = Terrain::Coast;
        }
        game.board.get_mut(second_plot).unwrap().owner = Some(PlayerId(1));
        game.diplomacy.relation_mut(actor, PlayerId(1)).at_war = false;
        game.units.get_mut(second).unwrap().embarked = kind == "warrior" && !same_plot;
        game.units.get_mut(second).unwrap().movement = c6_sim::MovementPoints::ZERO;
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("nationalism".into());
        let mut sim = Simulator {
            rules: rules.into(),
            game,
        };
        configuration_fixture::repair(&mut sim, actor);
        let tactic = Command::FormFormation {
            unit: first,
            other: second,
        };
        let command = EngineCommand::System(SystemCommand::Tactics(tactic.clone()));
        let case = format!("{kind}, same plot {same_plot}, authored {authored}");
        assert_eq!(
            tactics::validate(&sim.rules, &sim.game, actor, &tactic).is_ok(),
            allowed,
            "{case}"
        );
        let view = sim.player_view().unwrap();
        assert_eq!(view.allows(&command).unwrap(), allowed, "{case}");
        assert_eq!(
            view.action_space()
                .unwrap()
                .availability(&command)
                .is_some(),
            allowed,
            "{case}"
        );
        assert_eq!(sim.execute(actor, command).is_ok(), allowed, "{case}");
        if allowed {
            assert!(!sim.game.units.contains(second));
            let survivor = sim.game.units.get(first).unwrap();
            assert_eq!(survivor.plot, first_plot);
            assert!(!survivor.embarked);
            assert_eq!(tactics::formation(&sim.game, first), 2);
        }
    }
}

#[test]
fn city_attack_visibility_rng_and_turn_reset() {
    let (r, mut g) = fixture();
    let c = g.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(0),
        hp: 200,
        ..Default::default()
    });
    legacy_fortifications::perimeter(&mut g, c);
    g.players.get_mut(PlayerId(0)).unwrap().cities.push(c);
    let to = g.board.neighbors(PlotId(0))[0];
    let enemy = unit(&mut g, 1, "warrior", to.0);
    let cmd = Command::CityRangedAttack {
        city: c,
        target: enemy,
    };
    g.players.get_mut(PlayerId(0)).unwrap().visible.remove(&to);
    let sim = c6_sim::Simulator {
        rules: r.clone().into(),
        game: g,
    };
    let rng = sim.game.rng.clone();
    assert!(
        !sim.player_view()
            .unwrap()
            .defensive_strike_options(c6_sim::fortifications::FortifiedSiteId::City(c))
            .iter()
            .any(|choice| choice.target == enemy)
    );
    assert_eq!(rng, sim.game.rng);
    let mut g = sim.game;
    g.players.get_mut(PlayerId(0)).unwrap().visible.insert(to);
    act(&r, &mut g, cmd.clone());
    assert_ne!(rng.gameplay, g.rng.gameplay);
    assert_eq!(rng.policy, g.rng.policy);
    assert_eq!(rng.map, g.rng.map);
    assert!(g.units.get(enemy).unwrap().hp < 100);
    assert!(tactics::validate(&r, &g, PlayerId(0), &cmd).is_err());
    tactics::on_player_turn(&r, &mut g, PlayerId(0));
    assert!(tactics::validate(&r, &g, PlayerId(0), &cmd).is_ok());
}
#[test]
fn city_center_injury_reduces_ranged_damage_and_rounds_displayed_strengths() {
    use c6_sim::{Simulator, engine, rng::Rng, systems::SystemCommand};
    use std::sync::Arc;

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let origin = PlotId(0);
    let target_plot = game.board.neighbors(origin)[0];
    let city = game.cities.insert(City {
        owner: actor,
        plot: origin,
        hp: 200,
        ..Default::default()
    });
    legacy_fortifications::perimeter(&mut game, city);
    game.players.get_mut(actor).unwrap().cities.push(city);
    let tile = game.board.get_mut(origin).unwrap();
    tile.city = Some(city);
    tile.owner = Some(actor);
    let archer = unit(&mut game, actor.0, "archer", origin.0);
    tactics::on_unit_created(&rules, &mut game, archer);
    let target = unit(&mut game, 1, "warrior", target_plot.0);
    // The first draw at seed 0 yields base damage of 31.
    game.rng.gameplay = Rng::new(0);
    let rules = Arc::new(rules);
    let full_defense = tactics::city_defense_strength(&rules, &game, city);

    for (inner_hp, outer_damage, defense_penalty, strike_penalty, damage) in [
        (200, 0, 0, 0, 38),
        (200, 25, 0, 0, 38),
        (191, 0, 0, 0, 38),
        (190, 0, 0, 1, 36),
        (171, 0, 1, 1, 36),
        (170, 0, 1, 2, 35),
        (42, 0, 8, 8, 28),
    ] {
        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game: game.clone(),
        };
        let center = sim.game.cities.get_mut(city).unwrap();
        center.hp = inner_hp;
        center.outer_defense.damage = outer_damage;
        assert_eq!(
            tactics::city_defense_strength(&sim.rules, &sim.game, city),
            full_defense - defense_penalty,
            "City Center at {inner_hp} HP"
        );
        assert_eq!(
            tactics::city_ranged_strength(&sim.rules, &sim.game, city),
            25 - strike_penalty,
            "City Center at {inner_hp} HP"
        );
        sim.execute(
            actor,
            engine::Command::System(SystemCommand::Tactics(Command::CityRangedAttack {
                city,
                target,
            })),
        )
        .unwrap();
        assert_eq!(
            sim.game.units.get(target).unwrap().hp,
            100 - damage,
            "City Center at {inner_hp} HP with {outer_damage} damage to Outer Defenses"
        );
    }
}

#[test]
fn invalid_action_never_mutates() {
    let (r, mut g) = fixture();
    let before = serde_json::to_string(&g).unwrap();
    tactics::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::Pillage {
            unit: UnitId(999),
            target: PillageTarget::Improvement,
        },
    );
    assert_eq!(serde_json::to_string(&g).unwrap(), before);
}

#[test]
fn roads_stop_discount_and_repair_restores_it() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, "warrior", 0);
    let to = g.board.neighbors(PlotId(0))[0];
    for p in [PlotId(0), to] {
        let tile = g.board.get_mut(p).unwrap();
        tile.road = c6_sim::RouteTier::Ancient;
        tile.owner = Some(PlayerId(1));
        tile.hills = true;
    }
    assert_eq!(
        c6_sim::query::movement_cost(&r, &g, id, to).unwrap(),
        c6_sim::MovementPoints::from_whole(1)
    );
    act(
        &r,
        &mut g,
        Command::Pillage {
            unit: id,
            target: PillageTarget::Route,
        },
    );
    assert_eq!(
        c6_sim::query::movement_cost(&r, &g, id, to).unwrap(),
        c6_sim::MovementPoints::from_whole(2)
    );
    let builder = unit(&mut g, 0, "builder", 0);
    g.board.get_mut(PlotId(0)).unwrap().owner = Some(PlayerId(0));
    act(
        &r,
        &mut g,
        Command::Repair {
            unit: builder,
            target: PillageTarget::Route,
        },
    );
    assert_eq!(
        c6_sim::query::movement_cost(&r, &g, id, to).unwrap(),
        c6_sim::MovementPoints::from_whole(1)
    );
}
#[test]
fn snapshot_validation_rejects_invalid_escorts_and_formations() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 0, "warrior", 0);
    let b = unit(&mut g, 0, "builder", 0);
    act(
        &r,
        &mut g,
        Command::LinkEscort {
            military: a,
            civilian: b,
        },
    );
    assert!(tactics::validate_state(&r, &g).is_ok());
    g.systems.tactics.units.get_mut(&b).unwrap().escort = None;
    assert!(tactics::validate_state(&r, &g).is_err());
    tactics::cleanup(&mut g);
    g.systems.tactics.units.get_mut(&a).unwrap().escort = None;
    g.systems.tactics.units.get_mut(&b).unwrap().formation = 2;
    assert!(tactics::validate_state(&r, &g).is_err());
}
#[test]
fn army_merges_three_and_uses_seventeen_strength() {
    for single_acts in [false, true] {
        let (r, mut g) = fixture();
        let a = unit(&mut g, 0, "warrior", 0);
        let to = g.board.neighbors(PlotId(0))[0];
        let b = unit(&mut g, 0, "warrior", to.0);
        let next = g.board.neighbors(PlotId(0))[1];
        let c = unit(&mut g, 0, "warrior", next.0);
        g.players
            .get_mut(PlayerId(0))
            .unwrap()
            .civics
            .extend(["nationalism".into(), "mobilization".into()]);
        act(&r, &mut g, Command::FormFormation { unit: a, other: b });
        let (unit, other, plot) = if single_acts {
            (c, a, next)
        } else {
            (a, c, PlotId(0))
        };
        g.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::ONE;
        g.units.get_mut(other).unwrap().movement = c6_sim::MovementPoints::ZERO;
        act(&r, &mut g, Command::FormFormation { unit, other });
        assert_eq!(tactics::formation(&g, unit), 3);
        assert_eq!(g.units.get(unit).unwrap().plot, plot);
        assert_eq!(
            tactics::combat_bonus(&r, &g, unit, None, true, tactics::AttackMethod::Melee),
            17
        );
        assert_eq!(g.units.len(), 1);
    }
}
#[test]
fn barbarian_camp_occupant_does_not_clear_own_camp() {
    let (r, mut g) = fixture();
    g.players.get_mut(PlayerId(1)).unwrap().kind = PlayerKind::Barbarian;
    let u = unit(&mut g, 1, "warrior", 0);
    g.world
        .camps
        .insert(PlotId(0), c6_sim::npc::Camp::default());
    let before = g.rng.clone();
    tactics::on_unit_enter(&r, &mut g, u);
    assert!(g.world.camps.contains_key(&PlotId(0)));
    assert_eq!(before, g.rng);
}

#[path = "support/government.rs"]
mod government_fixture;
#[test]
fn anarchy_pillage_credits_gold_and_preserves_damage_and_action_cost() {
    let (r, mut g) = fixture();
    let actor = PlayerId(0);
    let u = unit(&mut g, 0, "warrior", 0);
    let tile = g.board.get_mut(PlotId(0)).unwrap();
    tile.owner = Some(PlayerId(1));
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    government_fixture::enter(&r, &mut g, actor);
    let gold = g.players.get(actor).unwrap().gold.cents();
    let movement = g.units.get(u).unwrap().movement;
    let rng = g.rng.clone();
    act(
        &r,
        &mut g,
        Command::Pillage {
            unit: u,
            target: PillageTarget::Improvement,
        },
    );
    let reward = tactics::scaled_pillage_amount(&r, &g, actor, 50);
    assert_eq!(g.players.get(actor).unwrap().gold.cents(), gold + reward);
    assert!(
        g.board
            .get(PlotId(0))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert!(g.units.get(u).unwrap().movement < movement);
    assert_eq!(g.rng, rng);
}
