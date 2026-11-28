use c6_sim::model::DistrictKind;
use c6_sim::{
    MovementPoints, RouteTier,
    action_space::{ActionFamily, Availability},
    air::{self, Aircraft, Base},
    civilization::{ContentKind, UniqueContent, UniqueDistrict},
    content::stock_ruleset,
    culture::{Person, PersonLocation, move_person_step},
    engine::{Command as EngineCommand, Error, Simulator},
    ids::*,
    model::*,
    player_view::PlayerView,
    production::ConstructionStatus,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::{self, Command, PillageTarget},
    visibility::refresh_visibility,
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);
const ENEMY: PlayerId = PlayerId(1);
const ORIGIN: PlotId = PlotId(0);

fn fixture() -> Simulator {
    fixture_with_players(2)
}

fn fixture_with_players(major_players: u32) -> Simulator {
    let rules = Arc::new(stock_ruleset());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for tile in &mut game.board.plots {
        *tile = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    game.diplomacy.relation_mut(ACTOR, ENEMY).at_war = true;
    Simulator { rules, game }
}

fn add_unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(4),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn add_district(
    game: &mut Game,
    plot: PlotId,
    kind: DistrictKind,
    buildings: &[&str],
) -> DistrictId {
    let city = game.cities.insert(City {
        owner: ENEMY,
        plot: PlotId(game.board.width * 10),
        ..Default::default()
    });
    game.players.get_mut(ENEMY).unwrap().cities.push(city);
    let id = game.districts.insert(District {
        city,
        plot,
        kind,
        buildings: buildings.iter().map(|key| (*key).to_owned()).collect(),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(ENEMY);
    tile.district = Some(id);
    id
}

fn district_choices(view: &PlayerView<'_>, unit: UnitId) -> Vec<Command> {
    let mut result = Vec::new();
    for family in view.tactical_options(unit) {
        if let ActionFamily::Tactics(commands) = family.choices {
            for cmd in commands {
                if matches!(
                    cmd,
                    Command::Pillage {
                        target: PillageTarget::District | PillageTarget::Building(_),
                        ..
                    } | Command::CoastalRaid {
                        target: PillageTarget::District | PillageTarget::Building(_),
                        ..
                    }
                ) {
                    assert!(matches!(family.availability, Availability::Known));
                    result.push(cmd);
                }
            }
        }
    }
    result
}

fn tactical(cmd: Command) -> EngineCommand {
    EngineCommand::System(SystemCommand::Tactics(cmd))
}

fn assert_direct_admission(sim: &Simulator, unit: UnitId, target: PillageTarget, expected: bool) {
    let command = Command::Pillage { unit, target };
    let view = sim.player_view().unwrap();
    let offered = view.tactical_options(unit).into_iter().find_map(|family| {
        matches!(&family.choices, ActionFamily::Tactics(commands) if commands.contains(&command))
            .then_some(family.availability)
    });
    assert_eq!(
        offered,
        expected.then_some(Availability::Known),
        "{command:?}"
    );
    let engine_command = tactical(command);
    assert_eq!(view.allows(&engine_command).unwrap(), expected);
    assert_eq!(sim.validate(ACTOR, &engine_command).is_ok(), expected);
}

#[test]
fn direct_pillage_uses_the_current_individual_movement_allowance() {
    let mut sim = fixture();
    let unit = add_unit(&mut sim.game, ACTOR, "heavy_chariot", ORIGIN);
    let tile = sim.game.board.get_mut(ORIGIN).unwrap();
    tile.road = RouteTier::Ancient;
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    for (hills, quarters, expected) in [
        (false, 0, false),
        (false, 8, false),
        (false, 11, false),
        (false, 12, true),
        (true, 7, false),
        (true, 8, true),
    ] {
        sim.game.board.get_mut(ORIGIN).unwrap().hills = hills;
        let chariot = sim.game.units.get_mut(unit).unwrap();
        chariot.movement = MovementPoints::from_quarters(quarters);
        chariot.movement_start = Some(MovementPoints::from_whole(if hills { 3 } else { 2 }));
        refresh_visibility(&sim.rules, &mut sim.game);
        for target in [PillageTarget::Route, PillageTarget::Improvement] {
            assert_direct_admission(&sim, unit, target, expected);
        }
    }
    sim.execute(
        ACTOR,
        tactical(Command::Pillage {
            unit,
            target: PillageTarget::Route,
        }),
    )
    .unwrap();
    assert_eq!(
        sim.game.units.get(unit).unwrap().movement,
        MovementPoints::ZERO
    );
}

#[test]
fn direct_pillage_applies_reduced_costs_and_embarked_combat_permission() {
    let mut sim = fixture();
    let horseman = add_unit(&mut sim.game, ACTOR, "horseman", ORIGIN);
    sim.game
        .units
        .get_mut(horseman)
        .unwrap()
        .promotions
        .insert("depredation".into());
    let raider = add_unit(&mut sim.game, ACTOR, "malon_raider", ORIGIN);
    let robot = add_unit(&mut sim.game, ACTOR, "giant_death_robot", ORIGIN);
    let tile = sim.game.board.get_mut(ORIGIN).unwrap();
    tile.road = RouteTier::Ancient;
    tile.terrain = Terrain::Coast;
    let target = PillageTarget::Route;
    for unit in [horseman, raider] {
        for (quarters, expected) in [(3, false), (5, true)] {
            sim.game.units.get_mut(unit).unwrap().movement =
                MovementPoints::from_quarters(quarters);
            refresh_visibility(&sim.rules, &mut sim.game);
            assert_direct_admission(&sim, unit, target.clone(), expected);
        }
    }
    for (unit, expected) in [(horseman, false), (robot, true)] {
        sim.game.units.get_mut(unit).unwrap().embarked = true;
        sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(4);
        refresh_visibility(&sim.rules, &mut sim.game);
        assert_direct_admission(&sim, unit, target.clone(), expected);
    }
    sim.execute(
        ACTOR,
        tactical(Command::Pillage {
            unit: raider,
            target,
        }),
    )
    .unwrap();
    assert_eq!(
        sim.game.units.get(raider).unwrap().movement,
        MovementPoints::from_quarters(1)
    );
}

#[test]
fn direct_pillage_requires_neutral_or_wartime_ownership_and_ignores_guards() {
    let mut sim = fixture();
    let unit = add_unit(&mut sim.game, ACTOR, "warrior", ORIGIN);
    add_unit(&mut sim.game, ENEMY, "warrior", ORIGIN);
    Arc::make_mut(&mut sim.rules).improvements.insert(
        "test_improvement".into(),
        c6_sim::rules::ImprovementDef {
            can_pillage: false,
            ..Default::default()
        },
    );
    let tile = sim.game.board.get_mut(ORIGIN).unwrap();
    tile.road = RouteTier::Ancient;
    tile.improvement = Some(Improvement {
        kind: "test_improvement".into(),
        pillaged: false,
    });
    for (owner, at_war, expected) in [
        (Some(ACTOR), true, false),
        (Some(ENEMY), false, false),
        (Some(ENEMY), true, true),
        (None, true, true),
    ] {
        sim.game.diplomacy.relation_mut(ACTOR, ENEMY).at_war = at_war;
        sim.game.board.get_mut(ORIGIN).unwrap().owner = owner;
        refresh_visibility(&sim.rules, &mut sim.game);
        assert_direct_admission(&sim, unit, PillageTarget::Route, expected);
        assert_direct_admission(&sim, unit, PillageTarget::Improvement, expected);
    }
    let tile = sim.game.board.get_mut(ORIGIN).unwrap();
    tile.terrain = Terrain::Mountain;
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_direct_admission(&sim, unit, PillageTarget::Route, true);
    assert_direct_admission(&sim, unit, PillageTarget::Improvement, false);

    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Grassland;
    let gold = sim.game.players.get(ACTOR).unwrap().gold.cents();
    sim.execute(
        ACTOR,
        tactical(Command::Pillage {
            unit,
            target: PillageTarget::Improvement,
        }),
    )
    .unwrap();
    let tile = sim.game.board.get(ORIGIN).unwrap();
    assert!(tile.improvement.as_ref().unwrap().pillaged);
    assert_eq!(tile.operational_route(), RouteTier::Ancient);
    assert_eq!(sim.game.players.get(ACTOR).unwrap().gold.cents(), gold);
}

#[test]
fn direct_pillage_prioritizes_improvements_then_greatest_building_cost() {
    let mut sim = fixture();
    let unit = add_unit(&mut sim.game, ACTOR, "warrior", ORIGIN);
    let district = add_district(
        &mut sim.game,
        ORIGIN,
        DistrictKind::IndustrialZone,
        &["workshop", "factory", "coal_power_plant"],
    );
    let tile = sim.game.board.get_mut(ORIGIN).unwrap();
    tile.road = RouteTier::Ancient;
    tile.improvement = Some(Improvement {
        kind: "fort".into(),
        pillaged: false,
    });
    let targets = [
        PillageTarget::Improvement,
        PillageTarget::Building("factory".into()),
        PillageTarget::Building("coal_power_plant".into()),
        PillageTarget::Building("workshop".into()),
        PillageTarget::District,
    ];
    for (index, target) in targets.iter().enumerate() {
        sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(2);
        refresh_visibility(&sim.rules, &mut sim.game);
        for (candidate, other) in targets.iter().enumerate() {
            assert_direct_admission(&sim, unit, other.clone(), index == candidate);
        }
        assert_direct_admission(&sim, unit, PillageTarget::Route, false);
        sim.execute(
            ACTOR,
            tactical(Command::Pillage {
                unit,
                target: target.clone(),
            }),
        )
        .unwrap();
    }
    let district = sim.game.districts.get(district).unwrap();
    assert!(district.pillaged);
    assert_eq!(district.buildings.pillaged().count(), 3);
}

#[test]
fn direct_pillage_marks_a_defensible_district_without_damaging_its_buildings() {
    let mut sim = fixture();
    let unit = add_unit(&mut sim.game, ACTOR, "warrior", ORIGIN);
    let district = add_district(&mut sim.game, ORIGIN, DistrictKind::Oppidum, &["workshop"]);
    let state = sim.game.districts.get_mut(district).unwrap();
    state.construction = ConstructionStatus::Placed;
    let fortification = c6_sim::fortifications::DistrictFortification::default();
    state.fortification = Some(fortification.clone());
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_direct_admission(&sim, unit, PillageTarget::District, false);
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Complete;
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_direct_admission(
        &sim,
        unit,
        PillageTarget::Building("workshop".into()),
        false,
    );
    assert_direct_admission(&sim, unit, PillageTarget::District, true);
    sim.execute(
        ACTOR,
        tactical(Command::Pillage {
            unit,
            target: PillageTarget::District,
        }),
    )
    .unwrap();
    let district = sim.game.districts.get(district).unwrap();
    assert!(district.pillaged);
    assert!(district.buildings.is_unpillaged("workshop"));
    assert_eq!(district.fortification, Some(fortification));
}

#[test]
fn direct_encampment_pillage_keeps_intact_barracks_economy() {
    use c6_sim::{city_economy, culture::Class, query};

    let rules = Arc::new(stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    for (_, player) in sim.game.players.iter_mut() {
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    sim.execute(ACTOR, EngineCommand::EndTurn).unwrap();
    let founding = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .unwrap();
    sim.execute(
        ENEMY,
        EngineCommand::FoundCity {
            settler: founding.settler,
            name: founding.suggested_name,
        },
    )
    .unwrap();
    let city = sim.game.players.get(ENEMY).unwrap().cities[0];
    let site = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.district.is_none()
                && matches!(tile.terrain, Terrain::Grassland | Terrain::Plains)
                && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    let fortification = c6_sim::fortifications::DistrictFortification::default();
    let encampment = sim.game.districts.insert(District {
        city,
        plot: site,
        kind: DistrictKind::Encampment,
        buildings: ["barracks".into()].into(),
        fortification: Some(fortification.clone()),
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(encampment);
    sim.game.board.get_mut(site).unwrap().district = Some(encampment);
    sim.execute(
        ENEMY,
        EngineCommand::SetProduction {
            city,
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();

    let economy = |sim: &Simulator| {
        let rules = &sim.rules;
        let game = &sim.game;
        (
            query::city_yields(rules, game, city).production,
            query::housing(rules, game, city),
            c6_sim::culture::city_great_people_points(rules, game, city)[&Class::General],
            city_economy::specialist_slots(rules, game, encampment),
        )
    };
    let income = |sim: &mut Simulator| {
        let old_actor = sim.game.active_player;
        sim.game.active_player = ENEMY;
        let net = sim
            .player_view()
            .unwrap()
            .diplomatic_terms_budget()
            .net_income;
        sim.game.active_player = old_actor;
        net
    };
    let whole = economy(&sim);
    let whole_income = income(&mut sim);
    assert_eq!(whole.2, 200);
    assert_eq!(whole.3, 1);

    sim.execute(ENEMY, EngineCommand::EndTurn).unwrap();
    let free_cities = sim
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    sim.execute(free_cities, EngineCommand::EndTurn).unwrap();
    sim.game.diplomacy.relation_mut(ACTOR, ENEMY).at_war = true;
    let pillager = add_unit(&mut sim.game, ACTOR, "warrior", site);
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        ACTOR,
        tactical(Command::Pillage {
            unit: pillager,
            target: PillageTarget::District,
        }),
    )
    .unwrap();
    let saved = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &saved).unwrap();
    let district = sim.game.districts.get(encampment).unwrap();
    assert!(district.pillaged);
    assert_eq!(
        district.buildings.status("barracks"),
        Some(BuildingStatus::Intact)
    );
    assert_eq!(district.fortification, Some(fortification));
    let intact = economy(&sim);
    let intact_income = income(&mut sim);
    assert_eq!(intact, (whole.0, whole.1, 100, 0));
    assert_eq!(intact_income - whole_income, 100);
    assert_eq!(
        tactics::training_experience_percent(&sim.rules, &sim.game, city, "warrior"),
        25
    );
    assert_eq!(
        c6_sim::ordinary_content::resource_stockpile_capacity(&sim.rules, &sim.game, ENEMY),
        60
    );

    let mut damaged = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &saved).unwrap();
    let district = damaged.game.districts.get_mut(encampment).unwrap();
    district.buildings.set_pillaged("barracks", true);
    let barracks_pillaged = economy(&damaged);
    assert_eq!(barracks_pillaged, (intact.0 - 100, intact.1 - 1, 0, 0));
    assert_eq!(income(&mut damaged) - intact_income, 100);
    assert_eq!(
        tactics::training_experience_percent(&damaged.rules, &damaged.game, city, "warrior"),
        0
    );
    assert_eq!(
        c6_sim::ordinary_content::resource_stockpile_capacity(&damaged.rules, &damaged.game, ENEMY),
        50
    );

    let gold_before = sim.game.players.get(ENEMY).unwrap().gold.cents();
    for (state, status) in [
        (&mut sim, BuildingStatus::Intact),
        (&mut damaged, BuildingStatus::Pillaged),
    ] {
        state.execute(ACTOR, EngineCommand::EndTurn).unwrap();
        let view = state.player_view().unwrap();
        let district = view.owned_district(encampment).unwrap();
        assert!(district.pillaged);
        assert_eq!(district.buildings.status("barracks"), Some(status));
    }
    assert_eq!(
        sim.game.players.get(ENEMY).unwrap().gold.cents() - gold_before,
        intact_income as i32
    );
    assert_eq!(
        damaged.game.players.get(ENEMY).unwrap().gold.cents()
            - sim.game.players.get(ENEMY).unwrap().gold.cents(),
        100
    );
}

#[test]
fn direct_pillage_breaks_worship_building_cost_ties_in_definition_order() {
    let mut sim = fixture();
    let unit = add_unit(&mut sim.game, ACTOR, "warrior", ORIGIN);
    let district = add_district(
        &mut sim.game,
        ORIGIN,
        DistrictKind::HolySite,
        &["stupa", "wat"],
    );
    assert_eq!(
        sim.rules.buildings["stupa"].cost,
        sim.rules.buildings["wat"].cost
    );
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_direct_admission(&sim, unit, PillageTarget::Building("wat".into()), true);
    assert_direct_admission(&sim, unit, PillageTarget::Building("stupa".into()), false);
    let district = sim.game.districts.get(district).unwrap();
    assert!(tactics::can_pillage_building(&sim.rules, district, "wat"));
    assert!(!tactics::can_pillage_building(
        &sim.rules, district, "stupa"
    ));
}

#[test]
fn empty_government_plaza_offers_direct_district_pillage() {
    let mut sim = fixture();
    let unit = add_unit(&mut sim.game, ACTOR, "slinger", ORIGIN);
    let district = add_district(&mut sim.game, ORIGIN, DistrictKind::GovernmentPlaza, &[]);
    refresh_visibility(&sim.rules, &mut sim.game);

    let absent = Command::Pillage {
        unit,
        target: PillageTarget::Building("queens_bibliotheque".into()),
    };
    let present = Command::Pillage {
        unit,
        target: PillageTarget::District,
    };
    sim.game.players.get_mut(ACTOR).unwrap().met.insert(ENEMY);
    let view = sim.player_view().unwrap();
    assert!(view.known_player(ENEMY).unwrap().at_war);
    assert_eq!(
        district_choices(&view, unit),
        std::slice::from_ref(&present)
    );
    assert!(sim.validate(ACTOR, &tactical(absent)).is_err());

    let before = sim.game.rng.clone();
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.civic_research.selected = None;
    let (gold, culture) = (player.gold.cents(), player.civic_research.overflow);
    sim.execute(ACTOR, tactical(present)).unwrap();
    assert!(sim.game.districts.get(district).unwrap().pillaged);
    let player = sim.game.players.get(ACTOR).unwrap();
    assert_eq!(player.gold.cents(), gold);
    assert_eq!(
        player.civic_research.overflow.hundredths(),
        culture.hundredths() + 2500
    );
    assert_eq!(sim.game.rng, before);
}

#[test]
fn pillage_credits_balances_and_research_progress_during_anarchy() {
    use c6_sim::{
        government::GovernmentPhase,
        research::{self, ResearchKind},
    };

    let mut sim = fixture();
    let science = ResearchKind::Technology;
    let goal = "pottery";
    research::select(&sim.rules, &mut sim.game, ACTOR, science, goal.into()).unwrap();
    let cost = research::full_cost(&sim.rules, &sim.game, science, goal).unwrap();
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.civic_research.selected = None;
    player.research.investments.insert(goal.into(), cost - 1000);
    player.government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 1,
    };
    player.policies.clear();
    let gold = player.gold.cents();
    let faith = player.faith.hundredths();
    let plots: Vec<_> = sim.game.board.ids().take(4).collect();
    for (plot, kind) in [(plots[0], "mine"), (plots[1], "pasture")] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.owner = Some(ENEMY);
        tile.improvement = Some(Improvement {
            kind: kind.into(),
            pillaged: false,
        });
    }
    add_district(
        &mut sim.game,
        plots[2],
        DistrictKind::DiplomaticQuarter,
        &["consulate"],
    );
    add_district(&mut sim.game, plots[3], DistrictKind::Campus, &["library"]);
    let targets = [
        PillageTarget::Improvement,
        PillageTarget::Improvement,
        PillageTarget::Building("consulate".into()),
        PillageTarget::Building("library".into()),
    ];
    for (plot, target) in plots.into_iter().zip(targets) {
        let unit = add_unit(&mut sim.game, ACTOR, "warrior", plot);
        refresh_visibility(&sim.rules, &mut sim.game);
        sim.execute(ACTOR, tactical(Command::Pillage { unit, target }))
            .unwrap();
    }
    let player = sim.game.players.get(ACTOR).unwrap();
    assert_eq!(player.gold.cents(), gold + 5000);
    assert_eq!(player.faith.hundredths(), faith + 2500);
    assert_eq!(player.civic_research.overflow, 2500);
    assert!(player.technologies.contains(goal));
    assert_eq!(player.research.overflow, 1500);
}

#[test]
fn grand_masters_chapel_adds_fixed_faith_after_positive_pillage_rewards() {
    let mut sim = fixture();
    let chapel = add_district(
        &mut sim.game,
        PlotId(1),
        DistrictKind::GovernmentPlaza,
        &["grand_masters_chapel"],
    );
    let city = sim.game.districts.get(chapel).unwrap().city;
    sim.game.cities.get_mut(city).unwrap().owner = ACTOR;
    sim.game.board.get_mut(PlotId(1)).unwrap().owner = Some(ACTOR);
    sim.game.players.get_mut(ENEMY).unwrap().cities.clear();
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.cities.push(city);
    player.civics.insert("military_training".into());
    player.policies = ["raid".into()].into();
    sim.game.systems.environment.speed_percent = 67;

    use tactics::PillageSource as Source;
    let quote = |source| tactics::pillage_reward(&sim.rules, &sim.game, ACTOR, source).unwrap();
    let (yields, healing) = quote(Source::Improvement("farm"));
    assert_eq!((yields.faith, healing), (1500, 75));
    let (yields, _) = quote(Source::District(DistrictKind::Aqueduct));
    assert!(yields.gold > 0);
    assert_eq!(yields.faith, 3000);
    assert_eq!(
        quote(Source::District(DistrictKind::Dam)),
        (c6_sim::yields::Yields::ZERO, 0)
    );
    assert_eq!(
        quote(Source::Improvement("fort")),
        (c6_sim::yields::Yields::ZERO, 0)
    );

    let unit = add_unit(&mut sim.game, ACTOR, "warrior", ORIGIN);
    sim.game.units.get_mut(unit).unwrap().hp = 21;
    let tile = sim.game.board.get_mut(ORIGIN).unwrap();
    tile.owner = Some(ENEMY);
    tile.improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    refresh_visibility(&sim.rules, &mut sim.game);
    let faith = sim.game.players.get(ACTOR).unwrap().faith.hundredths();
    sim.execute(
        ACTOR,
        tactical(Command::Pillage {
            unit,
            target: PillageTarget::Improvement,
        }),
    )
    .unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().hp, 96);
    assert_eq!(
        sim.game.players.get(ACTOR).unwrap().faith.hundredths(),
        faith + 1500
    );

    let tile = sim.game.board.get_mut(ORIGIN).unwrap();
    tile.road = RouteTier::Railroad;
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(4);
    let player = sim.game.players.get(ACTOR).unwrap();
    let before = (
        player.gold.cents(),
        player.faith.hundredths(),
        player.research.clone(),
        player.civic_research.clone(),
    );
    sim.execute(
        ACTOR,
        tactical(Command::Pillage {
            unit,
            target: PillageTarget::Route,
        }),
    )
    .unwrap();
    assert!(sim.game.board.get(ORIGIN).unwrap().route_is_pillaged());
    let player = sim.game.players.get(ACTOR).unwrap();
    assert_eq!(
        (
            player.gold.cents(),
            player.faith.hundredths(),
            &player.research,
            &player.civic_research
        ),
        (before.0, before.1, &before.2, &before.3)
    );
    assert_eq!(sim.game.units.get(unit).unwrap().hp, 96);
    assert_eq!(
        sim.game.units.get(unit).unwrap().movement,
        MovementPoints::from_whole(1)
    );
}

#[test]
fn same_tile_route_pillage_and_repair_apply_only_the_selected_damage() {
    let mut sim = fixture();
    let raider = add_unit(&mut sim.game, ACTOR, "warrior", ORIGIN);
    sim.game.units.get_mut(raider).unwrap().movement = MovementPoints::from_whole(2);
    let tile = sim.game.board.get_mut(ORIGIN).unwrap();
    tile.owner = Some(ENEMY);
    tile.road = RouteTier::Ancient;
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: true,
    });
    refresh_visibility(&sim.rules, &mut sim.game);

    let pillage = Command::Pillage {
        unit: raider,
        target: PillageTarget::Route,
    };
    assert!(
        sim.player_view()
            .unwrap()
            .tactical_options(raider)
            .iter()
            .any(|family| matches!(
                (&family.availability, &family.choices),
                (Availability::Known, ActionFamily::Tactics(commands))
                    if commands.contains(&pillage)
            ))
    );
    let report = sim.execute(ACTOR, tactical(pillage)).unwrap();
    assert_eq!(report.events[0], "tactical action completed");
    assert_eq!(
        sim.game.units.get(raider).unwrap().movement,
        MovementPoints::ZERO
    );
    assert!(sim.game.board.get(ORIGIN).unwrap().route_is_pillaged());

    sim.game.board.get_mut(ORIGIN).unwrap().owner = Some(ACTOR);
    let builder = add_unit(&mut sim.game, ACTOR, "builder", ORIGIN);
    let repair = Command::Repair {
        unit: builder,
        target: PillageTarget::Route,
    };
    let before = serde_json::to_value(&sim.game).unwrap();
    let denied = "tactical prerequisites unmet";
    assert_eq!(
        sim.execute(ACTOR, tactical(repair.clone())).unwrap_err(),
        Error::Invalid(denied.into())
    );
    assert_eq!(
        tactics::apply(&sim.rules, &mut sim.game, ACTOR, repair.clone()),
        [denied]
    );
    assert_eq!(serde_json::to_value(&sim.game).unwrap(), before);

    let worker = sim.game.units.get_mut(builder).unwrap();
    worker.charges = 1;
    worker.standing_order = StandingOrder::Sleep;
    let report = sim.execute(ACTOR, tactical(repair)).unwrap();
    assert_eq!(report.events[0], "tactical action completed");
    let tile = sim.game.board.get(ORIGIN).unwrap();
    assert_eq!(tile.operational_route(), RouteTier::Ancient);
    assert!(tile.improvement.as_ref().unwrap().pillaged);
    let worker = sim.game.units.get(builder).unwrap();
    assert_eq!(worker.charges, 1);
    assert_eq!(worker.movement, MovementPoints::ZERO);
    assert_eq!(worker.standing_order, StandingOrder::None);
    assert_eq!(worker.activity, UnitActivity::Idle);
}

#[test]
fn direct_replacement_pillage_prefers_the_installed_award() {
    use tactics::Plunder;

    for (family_award, installed_award, expected) in [
        (None, Some(Plunder::Faith(25)), 2500),
        (Some(Plunder::Faith(10)), Some(Plunder::Faith(25)), 2500),
        (Some(Plunder::Faith(10)), None, 1000),
    ] {
        let mut sim = fixture();
        let rules = Arc::make_mut(&mut sim.rules);
        rules.improvements.insert(
            "test_base".into(),
            c6_sim::rules::ImprovementDef {
                pillage_reward: family_award,
                ..Default::default()
            },
        );
        rules.improvements.insert(
            "test_replacement".into(),
            c6_sim::rules::ImprovementDef {
                pillage_reward: installed_award,
                ..Default::default()
            },
        );
        rules.unique_content.insert(
            "test_replacement".into(),
            UniqueContent {
                constructible: true,
                kind: ContentKind::Improvement,
                civilization: None,
                leader: None,
                replaces: Some("test_base".into()),
            },
        );
        let unit = add_unit(&mut sim.game, ACTOR, "warrior", ORIGIN);
        let tile = sim.game.board.get_mut(ORIGIN).unwrap();
        tile.owner = Some(ENEMY);
        tile.improvement = Some(Improvement {
            kind: "test_replacement".into(),
            pillaged: false,
        });
        refresh_visibility(&sim.rules, &mut sim.game);

        let before = sim.game.players.get(ACTOR).unwrap().faith.hundredths();
        sim.execute(
            ACTOR,
            tactical(Command::Pillage {
                unit,
                target: PillageTarget::Improvement,
            }),
        )
        .unwrap();
        assert_eq!(
            sim.game.players.get(ACTOR).unwrap().faith.hundredths(),
            before + expected
        );
        let improvement = sim
            .game
            .board
            .get(ORIGIN)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap();
        assert_eq!(improvement.kind, "test_replacement");
        assert!(improvement.pillaged);
    }
}

#[test]
fn tile_pillage_progress_uses_the_pillagers_more_advanced_research_tree() {
    let mut sim = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    let tech_keys: Vec<_> = rules.technologies.keys().take(6).cloned().collect();
    let civic_keys: Vec<_> = rules
        .civics
        .keys()
        .filter(|key| key.as_str() != "military_training")
        .take(6)
        .cloned()
        .chain(std::iter::once("military_training".into()))
        .collect();
    rules.technologies.retain(|key, _| tech_keys.contains(key));
    rules.civics.retain(|key, _| civic_keys.contains(key));
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.technologies = tech_keys[..1].iter().cloned().collect();
    player.civics = civic_keys[..1].iter().cloned().collect();
    let enemy = sim.game.players.get_mut(ENEMY).unwrap();
    enemy.technologies = tech_keys.iter().cloned().collect();
    enemy.civics = civic_keys.iter().cloned().collect();

    // One technology out of six contributes 16% progress.
    assert_eq!(
        tactics::scaled_pillage_amount(rules, &sim.game, ACTOR, 25),
        6100
    );
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .civics
        .insert(civic_keys[1].clone());
    // Two civics out of seven contribute 28% progress.
    assert_eq!(
        tactics::scaled_pillage_amount(rules, &sim.game, ACTOR, 25),
        8800
    );
    sim.game.systems.environment.speed_percent = 67;
    assert_eq!(
        tactics::scaled_pillage_amount(rules, &sim.game, ACTOR, 25),
        5800
    );
    sim.game.systems.environment.speed_percent = 100;
    sim.game.players.get_mut(ACTOR).unwrap().technologies = tech_keys.into_iter().collect();
    assert_eq!(
        tactics::scaled_pillage_amount(rules, &sim.game, ACTOR, 25),
        25000
    );

    // At 14% progress Campus plunder grows to 56 Science. Quick drops it to 37,
    // then Raid increases it to 55.
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.technologies.clear();
    player.civics = ["military_training".into()].into();
    player.policies = ["raid".into()].into();
    sim.game.systems.environment.speed_percent = 67;
    let (yields, _) = tactics::pillage_reward(
        rules,
        &sim.game,
        ACTOR,
        tactics::PillageSource::District(DistrictKind::Campus),
    )
    .unwrap();
    assert_eq!(yields.science, 5500);
    assert!(
        tactics::pillage_reward(
            rules,
            &sim.game,
            ACTOR,
            tactics::PillageSource::District(DistrictKind::Oppidum)
        )
        .is_none()
    );
}

#[test]
fn signed_tile_reward_percentages_stack_with_legacy_effects_and_apply_to_healing() {
    use c6_sim::{
        modifier::{Operation, PillageRewardChannel, Value},
        ordinary_content::PolicyEffect,
    };

    let mut sim = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    let p = sim.game.players.get_mut(ACTOR).unwrap();
    p.technologies.clear();
    p.civics.clear();
    p.policies = ["discipline".into()].into();
    let policy = rules.policies.get_mut("discipline").unwrap();
    policy.requirements.civic = None;
    let tile_bonus = |percent| {
        PolicyEffect::PillageRewardModifier(Operation::AddPercent(Value::PillageReward {
            channel: PillageRewardChannel::TilePillage,
            percent,
        }))
    };
    let legacy: PolicyEffect =
        serde_json::from_str(r#"{"PillageYieldPercent":{"percent":25,"trade_routes":true}}"#)
            .unwrap();
    let effects = vec![
        legacy,
        tile_bonus(5),
        PolicyEffect::PillageRewardModifier(Operation::AddPercent(Value::PillageReward {
            channel: PillageRewardChannel::TradeRoutePlunder,
            percent: i32::MAX,
        })),
    ];
    policy.effects = effects.clone();
    sim.game.systems.environment.speed_percent = 67;
    assert_eq!(
        tactics::scaled_pillage_amount(rules, &sim.game, ACTOR, 100),
        8700
    );
    assert_eq!(
        tactics::scaled_pillage_amount(rules, &sim.game, ACTOR, 25),
        2000
    );

    for (bonuses, expected, expected_healing) in [
        ([i32::MAX, i32::MIN], 8600, 64),
        ([i32::MAX, i32::MAX], i32::MAX, i32::MAX),
        ([i32::MIN, i32::MIN], 0, 0),
    ] {
        let policy = rules.policies.get_mut("discipline").unwrap();
        policy.effects.clone_from(&effects);
        policy.effects.extend(bonuses.map(tile_bonus));
        assert_eq!(
            tactics::scaled_pillage_amount(rules, &sim.game, ACTOR, 100),
            expected
        );
        let (yields, healing) = tactics::pillage_reward(
            rules,
            &sim.game,
            ACTOR,
            tactics::PillageSource::Improvement("farm"),
        )
        .expect("Farm pillage reward");
        assert_eq!(yields, c6_sim::yields::Yields::ZERO);
        assert_eq!(healing, expected_healing);
    }

    rules.policies.get_mut("discipline").unwrap().effects = vec![tile_bonus(i32::MAX)];
    let unit = add_unit(&mut sim.game, ACTOR, "warrior", ORIGIN);
    let tile = sim.game.board.get_mut(ORIGIN).unwrap();
    tile.owner = Some(ENEMY);
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    sim.game.players.get_mut(ACTOR).unwrap().gold.set_cents(1);
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        ACTOR,
        tactical(Command::Pillage {
            unit,
            target: PillageTarget::Improvement,
        }),
    )
    .unwrap();
    assert_eq!(
        sim.game.players.get(ACTOR).unwrap().gold,
        c6_sim::model::Treasury::from_stock_q8(i32::MAX)
    );
}

#[test]
fn pillage_reward_modifier_requires_an_additive_reward_percentage() {
    use c6_sim::{
        modifier::{Operation, PillageRewardChannel, Value},
        ordinary_content::PolicyEffect,
        validation::validate_game,
    };

    let mut rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    assert_eq!(
        rules.policies["raid"].slot,
        c6_sim::rules::PolicySlot::Military
    );
    validate_game(&rules, &game).unwrap();

    for operation in [
        Operation::Add(Value::PillageReward {
            channel: PillageRewardChannel::TilePillage,
            percent: 50,
        }),
        Operation::AddPercent(Value::Gold(50)),
    ] {
        rules.policies.get_mut("raid").unwrap().effects =
            vec![PolicyEffect::PillageRewardModifier(operation)];
        assert_eq!(
            validate_game(&rules, &game).unwrap_err(),
            "invalid policy effect: raid"
        );
    }
}

#[test]
fn direct_and_coastal_pillage_credit_installed_passage_when_the_family_has_no_award() {
    let ally = PlayerId(2);
    let replacement = DistrictKind::Ikanda;
    let family = DistrictKind::Aerodrome;
    for coastal in [false, true] {
        let mut sim = fixture_with_players(3);
        let rules = Arc::make_mut(&mut sim.rules);
        rules.districts.insert(family, Default::default());
        rules
            .districts
            .insert(replacement, rules.districts[DistrictKind::Canal].clone());
        rules.unique_districts.insert(
            replacement,
            UniqueDistrict {
                constructible: true,
                civilization: None,
                leader: None,
                replaces: Some(family),
            },
        );
        sim.game.players.get_mut(ACTOR).unwrap().leader = "gilgamesh".into();
        sim.game.diplomacy.relation_mut(ally, ENEMY).at_war = true;
        let ally_plot = sim
            .game
            .board
            .ids()
            .find(|&plot| sim.game.board.distance(ORIGIN, plot) == Some(2))
            .unwrap();
        add_unit(&mut sim.game, ally, "warrior", ally_plot);
        let (unit, plot) = if coastal {
            sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
            (
                add_unit(&mut sim.game, ACTOR, "privateer", ORIGIN),
                sim.game.board.neighbors(ORIGIN)[0],
            )
        } else {
            (add_unit(&mut sim.game, ACTOR, "warrior", ORIGIN), ORIGIN)
        };
        let district = add_district(&mut sim.game, plot, replacement, &["library"]);
        refresh_visibility(&sim.rules, &mut sim.game);

        let pillage = |target| {
            if coastal {
                Command::CoastalRaid { unit, plot, target }
            } else {
                Command::Pillage { unit, target }
            }
        };
        let building = pillage(PillageTarget::Building("library".into()));
        let bare_district = pillage(PillageTarget::District);
        let set_passage = |sim: &mut Simulator, passage| {
            Arc::make_mut(&mut sim.rules)
                .districts
                .get_mut(replacement)
                .unwrap()
                .naval_passage = passage;
        };

        set_passage(&mut sim, false);
        let choices = district_choices(&sim.player_view().unwrap(), unit);
        let valid = sim.validate(ACTOR, &tactical(building.clone())).is_ok();
        assert_eq!(choices, std::slice::from_ref(&building));
        assert!(valid);
        set_passage(&mut sim, true);

        let before = [ACTOR, ally].map(|id| sim.game.players.get(id).unwrap().gold.cents());
        for (command, expected_gold) in [(building, 5000), (bare_district, 10000)] {
            sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(4);
            assert_eq!(
                district_choices(&sim.player_view().unwrap(), unit),
                std::slice::from_ref(&command)
            );
            sim.validate(ACTOR, &tactical(command.clone())).unwrap();
            sim.execute(ACTOR, tactical(command)).unwrap();
            for (id, before) in [ACTOR, ally].into_iter().zip(before) {
                assert_eq!(
                    sim.game.players.get(id).unwrap().gold.cents(),
                    before + expected_gold
                );
            }
        }
        let damaged = sim.game.districts.get(district).unwrap();
        assert_eq!(damaged.kind, replacement);
        assert!(damaged.pillaged);
        assert!(damaged.buildings.is_pillaged("library"));
    }
}

#[test]
fn based_aircraft_cannot_directly_pillage_its_neutral_airstrip() {
    let mut sim = fixture();
    let unit = add_unit(&mut sim.game, ACTOR, "fighter", ORIGIN);
    add_unit(&mut sim.game, ACTOR, "builder", ORIGIN);
    sim.game.board.get_mut(ORIGIN).unwrap().improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    sim.game.systems.air.aircraft.insert(
        unit,
        Aircraft {
            base: Base::Airstrip(ORIGIN),
            patrol: None,
        },
    );
    refresh_visibility(&sim.rules, &mut sim.game);
    air::validate_state(&sim.rules, &sim.game).unwrap();

    let command = Command::Pillage {
        unit,
        target: PillageTarget::Improvement,
    };
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(ORIGIN));
    assert!(view.tactical_options(unit).iter().all(|family| !matches!(
        &family.choices,
        ActionFamily::Tactics(commands) if commands.contains(&command)
    )));
    let before = serde_json::to_value(&sim.game).unwrap();
    assert_eq!(
        sim.execute(ACTOR, tactical(command)).unwrap_err(),
        Error::Invalid("tactical prerequisites unmet".into())
    );
    assert_eq!(serde_json::to_value(&sim.game).unwrap(), before);
}

#[test]
fn coastal_raids_use_actual_prerequisites_and_visible_guards() {
    let mut sim = fixture();
    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
    let plot = sim.game.board.neighbors(ORIGIN)[0];
    let unit = add_unit(&mut sim.game, ACTOR, "privateer", ORIGIN);
    let district = add_district(
        &mut sim.game,
        plot,
        DistrictKind::Campus,
        &["library", "university"],
    );
    refresh_visibility(&sim.rules, &mut sim.game);

    let raid = |target| Command::CoastalRaid { unit, plot, target };
    let university = raid(PillageTarget::Building("university".into()));
    let library = raid(PillageTarget::Building("library".into()));
    let absent = raid(PillageTarget::Building("research_lab".into()));
    let bare = raid(PillageTarget::District);
    assert_eq!(
        district_choices(&sim.player_view().unwrap(), unit),
        std::slice::from_ref(&university)
    );
    for command in [library.clone(), absent, bare] {
        assert!(sim.validate(ACTOR, &tactical(command)).is_err());
    }

    let mut guarded = Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    };
    let guard = add_unit(&mut guarded.game, ENEMY, "warrior", plot);
    guarded
        .game
        .units
        .get_mut(guard)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    refresh_visibility(&guarded.rules, &mut guarded.game);
    let view = guarded.player_view().unwrap();
    assert!(
        view.entity_knowledge()
            .unwrap()
            .units
            .current(guard)
            .is_some()
    );
    assert!(district_choices(&view, unit).is_empty());
    assert!(
        guarded
            .validate(ACTOR, &tactical(university.clone()))
            .is_err()
    );

    let mut unfinished = Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    };
    unfinished
        .game
        .districts
        .get_mut(district)
        .unwrap()
        .construction = ConstructionStatus::Placed;
    assert!(district_choices(&unfinished.player_view().unwrap(), unit).is_empty());
    assert!(
        unfinished
            .validate(ACTOR, &tactical(university.clone()))
            .is_err()
    );

    let before = sim.game.rng.clone();
    sim.execute(ACTOR, tactical(university)).unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().plot, ORIGIN);
    assert_eq!(sim.game.rng, before);
    assert!(district_choices(&sim.player_view().unwrap(), unit).is_empty());
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(4);
    assert_eq!(
        district_choices(&sim.player_view().unwrap(), unit),
        [library]
    );
}

fn assert_coastal_admission(
    sim: &Simulator,
    unit: UnitId,
    plot: PlotId,
    target: PillageTarget,
    expected: bool,
) {
    let command = tactical(Command::CoastalRaid { unit, plot, target });
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.tactical_options(unit)
            .iter()
            .any(|family| family.choices.contains(&command)),
        expected
    );
    assert_eq!(view.allows(&command).unwrap(), expected);
    assert_eq!(sim.validate(ACTOR, &command).is_ok(), expected);
}

#[test]
fn stock_coastal_raid_uses_the_current_movement_allowance_and_corsair_ability() {
    let mut sim = fixture();
    let plot = sim.game.board.neighbors(ORIGIN)[0];
    let unit = add_unit(&mut sim.game, ACTOR, "privateer", ORIGIN);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    tile.road = RouteTier::Ancient;
    refresh_visibility(&sim.rules, &mut sim.game);

    let improvement = PillageTarget::Improvement;
    assert_coastal_admission(&sim, unit, plot, improvement.clone(), false);
    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
    refresh_visibility(&sim.rules, &mut sim.game);
    for (quarters, expected) in [(0, false), (8, false), (11, false), (12, true)] {
        sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_quarters(quarters);
        assert_coastal_admission(&sim, unit, plot, improvement.clone(), expected);
    }
    assert_coastal_admission(&sim, unit, plot, PillageTarget::Route, false);
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("privateer")
        .unwrap()
        .movement = 2;
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(2);
    assert_coastal_admission(&sim, unit, plot, improvement.clone(), true);

    let command = tactical(Command::CoastalRaid {
        unit,
        plot,
        target: improvement.clone(),
    });
    let corsair = sim.game.units.get_mut(unit).unwrap();
    corsair.kind = "barbary_corsair".into();
    corsair.movement = MovementPoints::ZERO;
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_coastal_admission(&sim, unit, plot, improvement.clone(), true);
    for movement in [MovementPoints::ZERO, MovementPoints::ONE] {
        sim.game.units.get_mut(unit).unwrap().movement = movement;
        sim.game
            .board
            .get_mut(plot)
            .unwrap()
            .improvement
            .as_mut()
            .unwrap()
            .pillaged = false;
        refresh_visibility(&sim.rules, &mut sim.game);
        sim.execute(ACTOR, command.clone()).unwrap();
        let raider = sim.game.units.get(unit).unwrap();
        assert_eq!(raider.movement, movement);
        assert_eq!(raider.attacks_remaining, 1);
        assert_eq!(raider.plot, ORIGIN);
        assert!(
            sim.game
                .board
                .get(plot)
                .unwrap()
                .improvement
                .as_ref()
                .unwrap()
                .pillaged
        );
    }
}

#[test]
fn stock_coastal_raid_selects_the_first_hostile_noncombat_occupant() {
    let mut sim = fixture_with_players(3);
    let plot = sim.game.board.neighbors(ORIGIN)[0];
    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
    let ship = add_unit(&mut sim.game, ACTOR, "privateer", ORIGIN);
    let support = add_unit(&mut sim.game, ENEMY, "battering_ram", plot);
    let builder = add_unit(&mut sim.game, ENEMY, "builder", plot);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.owner = Some(PlayerId(2));
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    refresh_visibility(&sim.rules, &mut sim.game);

    assert_coastal_admission(&sim, ship, plot, PillageTarget::Civilian(builder), false);
    assert_coastal_admission(&sim, ship, plot, PillageTarget::Improvement, false);
    assert_coastal_admission(&sim, ship, plot, PillageTarget::Civilian(support), true);
    sim.execute(
        ACTOR,
        tactical(Command::CoastalRaid {
            unit: ship,
            plot,
            target: PillageTarget::Civilian(support),
        }),
    )
    .unwrap();
    assert!(!sim.game.units.contains(support));
    assert!(sim.game.units.contains(builder));
    sim.game.units.get_mut(ship).unwrap().movement = MovementPoints::from_whole(3);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_coastal_admission(&sim, ship, plot, PillageTarget::Civilian(builder), true);
    sim.execute(
        ACTOR,
        tactical(Command::CoastalRaid {
            unit: ship,
            plot,
            target: PillageTarget::Civilian(builder),
        }),
    )
    .unwrap();
    assert!(!sim.game.units.contains(builder));
    assert!(sim.game.units.get(ship).unwrap().movement.is_empty());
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
}

#[test]
fn stock_coastal_raid_keeps_hidden_targets_out_of_player_options() {
    let mut sim = fixture();
    let plot = sim.game.board.neighbors(ORIGIN)[0];
    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
    let ship = add_unit(&mut sim.game, ACTOR, "privateer", ORIGIN);
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    refresh_visibility(&sim.rules, &mut sim.game);
    let target = PillageTarget::Improvement;
    assert_coastal_admission(&sim, ship, plot, target.clone(), true);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .remove(&plot);

    let command = tactical(Command::CoastalRaid {
        unit: ship,
        plot,
        target,
    });
    let view = sim.player_view().unwrap();
    assert!(view.tactical_options(ship).is_empty());
    assert!(!view.allows(&command).unwrap());
    sim.validate(ACTOR, &command).unwrap();
}

#[test]
fn stock_coastal_raid_can_loot_a_neutral_airstrip_without_a_pillage_award() {
    let mut sim = fixture();
    Arc::make_mut(&mut sim.rules)
        .improvements
        .get_mut("airstrip")
        .unwrap()
        .can_pillage = false;
    let plot = sim.game.board.neighbors(ORIGIN)[0];
    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
    let ship = add_unit(&mut sim.game, ACTOR, "privateer", ORIGIN);
    sim.game
        .units
        .get_mut(ship)
        .unwrap()
        .promotions
        .insert("loot".into());
    sim.game.systems.environment.speed_percent = 67;
    sim.game.diplomacy.relation_mut(ACTOR, ENEMY).at_war = false;
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    let target = PillageTarget::Improvement;

    sim.game.systems.air.airstrip_owners.insert(plot, ACTOR);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_coastal_admission(&sim, ship, plot, target.clone(), false);

    sim.game.systems.air.airstrip_owners.insert(plot, ENEMY);
    sim.game.board.get_mut(plot).unwrap().owner = Some(ENEMY);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_coastal_admission(&sim, ship, plot, target.clone(), false);

    sim.game.board.get_mut(plot).unwrap().owner = None;
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_coastal_admission(&sim, ship, plot, target.clone(), true);
    let gold = sim.game.players.get(ACTOR).unwrap().gold.cents();
    sim.execute(
        ACTOR,
        tactical(Command::CoastalRaid {
            unit: ship,
            plot,
            target,
        }),
    )
    .unwrap();
    assert_eq!(
        sim.game.players.get(ACTOR).unwrap().gold.cents(),
        gold + 3300
    );
    assert!(
        sim.game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
}

#[test]
fn stock_coastal_raid_ignores_other_map_layers() {
    let mut sim = fixture();
    let plot = sim.game.board.neighbors(ORIGIN)[0];
    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
    let ship = add_unit(&mut sim.game, ACTOR, "privateer", ORIGIN);
    let trader = add_unit(&mut sim.game, ENEMY, "trader", plot);
    let spy = add_unit(&mut sim.game, ACTOR, "spy", plot);
    let missionary = add_unit(&mut sim.game, ACTOR, "missionary", plot);
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    refresh_visibility(&sim.rules, &mut sim.game);

    let improvement = PillageTarget::Improvement;
    assert_coastal_admission(&sim, ship, plot, PillageTarget::Civilian(trader), false);
    assert_coastal_admission(&sim, ship, plot, improvement.clone(), true);
    sim.execute(
        ACTOR,
        tactical(Command::CoastalRaid {
            unit: ship,
            plot,
            target: improvement,
        }),
    )
    .unwrap();
    for id in [trader, spy, missionary] {
        assert!(sim.game.units.contains(id));
    }
}

fn add_raid_person(
    game: &mut Game,
    owner: PlayerId,
    definition: &str,
    location: PersonLocation,
) -> u32 {
    let id = game.systems.culture.people.len() as u32;
    game.systems.culture.people.push(Person {
        definition: definition.into(),
        owner,
        charges: 2,
        location,
        activations: 0,
        charge_grants: Default::default(),
    });
    id
}

#[test]
fn stock_coastal_raid_checks_great_people_hostility() {
    let mut sim = fixture();
    let plot = sim.game.board.neighbors(ORIGIN)[0];
    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
    let ship = add_unit(&mut sim.game, ACTOR, "privateer", ORIGIN);
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    let person = add_raid_person(
        &mut sim.game,
        ACTOR,
        "boudica",
        PersonLocation::OnMap {
            plot,
            movement: MovementPoints::ONE,
            embarked: false,
        },
    );
    refresh_visibility(&sim.rules, &mut sim.game);
    let target = PillageTarget::GreatPerson(person);
    assert_coastal_admission(&sim, ship, plot, target.clone(), false);
    assert_coastal_admission(&sim, ship, plot, PillageTarget::Improvement, false);

    sim.game.systems.culture.people[person as usize].owner = ENEMY;
    sim.game.diplomacy.relation_mut(ACTOR, ENEMY).at_war = false;
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_coastal_admission(&sim, ship, plot, target.clone(), false);
    assert_coastal_admission(&sim, ship, plot, PillageTarget::Improvement, false);

    sim.game.diplomacy.relation_mut(ACTOR, ENEMY).at_war = true;
    let guard = add_unit(&mut sim.game, ENEMY, "warrior", plot);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_coastal_admission(&sim, ship, plot, target.clone(), false);
    sim.game.units.get_mut(guard).unwrap().hp = 0;
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_coastal_admission(&sim, ship, plot, target, true);
}

#[test]
fn stock_coastal_raid_preserves_mixed_entry_order_on_return_and_reload() {
    let mut sim = fixture();
    let plot = sim.game.board.neighbors(ORIGIN)[0];
    let away = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|&to| to != ORIGIN)
        .unwrap();
    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
    let ship = add_unit(&mut sim.game, ACTOR, "barbary_corsair", ORIGIN);
    let initial_location = PersonLocation::OnMap {
        plot: away,
        movement: MovementPoints::ONE,
        embarked: false,
    };
    let person = add_raid_person(&mut sim.game, ENEMY, "boudica", initial_location);
    move_person_step(&sim.rules, &mut sim.game, person, plot, MovementPoints::ONE);
    let builder = add_unit(&mut sim.game, ENEMY, "builder", plot);
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    refresh_visibility(&sim.rules, &mut sim.game);
    let great_person = PillageTarget::GreatPerson(person);
    let civilian = PillageTarget::Civilian(builder);
    assert_coastal_admission(&sim, ship, plot, great_person.clone(), true);
    assert_coastal_admission(&sim, ship, plot, civilian.clone(), false);

    let command = tactical(Command::CoastalRaid {
        unit: ship,
        plot,
        target: great_person.clone(),
    });
    let mut reloaded = Simulator {
        rules: sim.rules.clone(),
        game: serde_json::from_str(&serde_json::to_string(&sim.game).unwrap()).unwrap(),
    };
    assert_coastal_admission(&reloaded, ship, plot, great_person.clone(), true);
    let before =
        serde_json::to_value(&reloaded.game.systems.culture.people[person as usize]).unwrap();
    let movement = reloaded.game.units.get(ship).unwrap().movement;
    reloaded.execute(ACTOR, command.clone()).unwrap();
    assert_eq!(
        serde_json::to_value(&reloaded.game.systems.culture.people[person as usize]).unwrap(),
        before
    );
    assert_eq!(reloaded.game.units.get(ship).unwrap().movement, movement);
    assert_eq!(reloaded.game.units.get(builder).unwrap().plot, plot);
    assert!(
        !reloaded
            .game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );

    move_person_step(&sim.rules, &mut sim.game, person, away, MovementPoints::ONE);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
    assert!(sim.validate(ACTOR, &command).is_err());
    move_person_step(&sim.rules, &mut sim.game, person, plot, MovementPoints::ONE);
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.game = serde_json::from_str(&serde_json::to_string(&sim.game).unwrap()).unwrap();
    assert_coastal_admission(&sim, ship, plot, great_person, false);
    assert_coastal_admission(&sim, ship, plot, civilian, true);
}

#[test]
fn stock_coastal_raid_retreats_great_admiral_and_linked_prophet() {
    for admiral in [true, false] {
        let mut sim = fixture();
        let plot = sim.game.board.neighbors(ORIGIN)[0];
        let destination = sim
            .game
            .board
            .neighbors(plot)
            .into_iter()
            .find(|&to| sim.game.board.distance(ORIGIN, to) == Some(2))
            .unwrap();
        sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
        let ship = add_unit(&mut sim.game, ACTOR, "privateer", ORIGIN);
        let (person, expected, target) = if admiral {
            add_district(&mut sim.game, destination, DistrictKind::Harbor, &[]);
            sim.game.board.get_mut(destination).unwrap().terrain = Terrain::Coast;
            let person = add_raid_person(
                &mut sim.game,
                ENEMY,
                "themistocles",
                PersonLocation::OnMap {
                    plot,
                    movement: MovementPoints::ONE,
                    embarked: false,
                },
            );
            (
                person,
                PersonLocation::OnMap {
                    plot: destination,
                    movement: MovementPoints::ZERO,
                    embarked: false,
                },
                PillageTarget::GreatPerson(person),
            )
        } else {
            let center = add_district(&mut sim.game, destination, DistrictKind::CityCenter, &[]);
            let city = sim.game.districts.get(center).unwrap().city;
            let record = sim.game.cities.get_mut(city).unwrap();
            record.plot = destination;
            record.territory.insert(destination);
            sim.game.board.get_mut(destination).unwrap().city = Some(city);
            let prophet = add_unit(&mut sim.game, ENEMY, "great_prophet", plot);
            sim.game.units.get_mut(prophet).unwrap().charges = 1;
            let location = PersonLocation::Unit(prophet);
            let person = add_raid_person(&mut sim.game, ENEMY, "confucius", location);
            (person, location, PillageTarget::Civilian(prophet))
        };
        refresh_visibility(&sim.rules, &mut sim.game);
        assert_coastal_admission(&sim, ship, plot, target.clone(), true);
        let command = tactical(Command::CoastalRaid {
            unit: ship,
            plot,
            target,
        });
        sim.game
            .players
            .get_mut(ACTOR)
            .unwrap()
            .visible
            .remove(&plot);
        let view = sim.player_view().unwrap();
        assert!(!view.allows(&command).unwrap());
        assert!(
            !view
                .tactical_options(ship)
                .iter()
                .any(|family| family.choices.contains(&command))
        );
        sim.execute(ACTOR, command).unwrap();
        let record = &sim.game.systems.culture.people[person as usize];
        assert_eq!(record.location, expected);
        assert_eq!(record.charges, 2);
        assert_eq!(
            record.position(&sim.game),
            Some((destination, MovementPoints::ZERO))
        );
        if let PersonLocation::Unit(prophet) = expected {
            assert_eq!(sim.game.units.get(prophet).unwrap().charges, 1);
        }
        assert_eq!(
            sim.game.units.get(ship).unwrap().movement,
            MovementPoints::ZERO
        );
    }
}

#[test]
fn stock_coastal_raid_resolves_physical_retreat_before_any_other_target() {
    for (kind, raider, can_retreat) in [
        ("naturalist", "privateer", true),
        ("rock_band", "privateer", false),
        ("archaeologist", "barbary_corsair", false),
    ] {
        let mut sim = fixture();
        let plot = sim.game.board.neighbors(ORIGIN)[0];
        let destination = sim
            .game
            .board
            .neighbors(plot)
            .into_iter()
            .find(|&neighbor| sim.game.board.distance(ORIGIN, neighbor) == Some(2))
            .unwrap();
        sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
        if can_retreat {
            let center = add_district(&mut sim.game, destination, DistrictKind::CityCenter, &[]);
            let city = sim.game.districts.get(center).unwrap().city;
            let record = sim.game.cities.get_mut(city).unwrap();
            record.plot = destination;
            record.territory.insert(destination);
            sim.game.board.get_mut(destination).unwrap().city = Some(city);
        }
        let ship = add_unit(&mut sim.game, ACTOR, raider, ORIGIN);
        let ship_unit = sim.game.units.get_mut(ship).unwrap();
        let ship_movement = if raider == "barbary_corsair" {
            MovementPoints::ONE
        } else {
            ship_unit.movement
        };
        ship_unit.movement = ship_movement;
        ship_unit.promotions.insert("loot".into());
        let victim = add_unit(&mut sim.game, ENEMY, kind, plot);
        let victim_unit = sim.game.units.get_mut(victim).unwrap();
        victim_unit.hp = 73;
        victim_unit.charges = 2;
        victim_unit.attacks_remaining = 0;
        victim_unit.movement_start = Some(MovementPoints::from_whole(4));
        victim_unit.standing_order = StandingOrder::MoveTo {
            destination,
            allow_attack: false,
        };
        let victim_before = victim_unit.clone();
        let builder = add_unit(&mut sim.game, ENEMY, "builder", plot);
        sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: "mine".into(),
            pillaged: false,
        });
        refresh_visibility(&sim.rules, &mut sim.game);

        let target = PillageTarget::Civilian(victim);
        assert_coastal_admission(&sim, ship, plot, target.clone(), true);
        assert_coastal_admission(&sim, ship, plot, PillageTarget::Civilian(builder), false);
        assert_coastal_admission(&sim, ship, plot, PillageTarget::Improvement, false);
        let gold = sim.game.players.get(ACTOR).unwrap().gold;
        let enemy_units = sim.game.players.get(ENEMY).unwrap().units.clone();
        let mut session = sim.decision_session();
        assert_eq!(
            session
                .player_view()
                .unwrap()
                .entity_knowledge()
                .unwrap()
                .units
                .current(victim)
                .unwrap()
                .plot,
            plot
        );
        session
            .execute(
                ACTOR,
                tactical(Command::CoastalRaid {
                    unit: ship,
                    plot,
                    target,
                }),
            )
            .unwrap();

        let game = session.game();
        let ship = game.units.get(ship).unwrap();
        assert_eq!(ship.plot, ORIGIN);
        assert_eq!(ship.attacks_remaining, 1);
        assert_eq!(
            ship.movement,
            if raider == "barbary_corsair" {
                ship_movement
            } else {
                MovementPoints::ZERO
            }
        );
        assert_eq!(game.players.get(ACTOR).unwrap().gold, gold);
        assert_eq!(game.players.get(ENEMY).unwrap().units, enemy_units);
        assert_eq!(game.units.get(builder).unwrap().plot, plot);
        assert!(
            !game
                .board
                .get(plot)
                .unwrap()
                .improvement
                .as_ref()
                .unwrap()
                .pillaged
        );
        let mut expected = victim_before;
        if can_retreat {
            expected.plot = destination;
            expected.movement = MovementPoints::ZERO;
            expected.standing_order = StandingOrder::None;
            expected.activity = UnitActivity::Active;
            expected.recovery_eligible = Some(false);
        }
        assert_eq!(
            serde_json::to_value(game.units.get(victim).unwrap()).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        let view = session.player_view().unwrap();
        let knowledge = view.entity_knowledge().unwrap();
        assert_eq!(knowledge.units.current(victim).unwrap().plot, expected.plot);
        assert_eq!(
            knowledge.current_units_at(plot).any(|(id, _)| id == victim),
            !can_retreat
        );
    }
}

#[test]
fn foreign_building_changes_outside_the_raid_footprint_are_indistinguishable() {
    let mut sim = fixture();
    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
    let unit = add_unit(&mut sim.game, ACTOR, "privateer", ORIGIN);
    let at_distance = |n| {
        sim.game
            .board
            .ids()
            .find(|&p| sim.game.board.distance(ORIGIN, p) == Some(n))
            .unwrap()
    };
    let distant_visible = at_distance(2);
    let hidden = at_distance(6);
    let visible_district = add_district(
        &mut sim.game,
        distant_visible,
        DistrictKind::Campus,
        &["library"],
    );
    let hidden_district = add_district(&mut sim.game, hidden, DistrictKind::Campus, &["library"]);
    refresh_visibility(&sim.rules, &mut sim.game);
    let disclosed = |sim: &Simulator| {
        let view = sim.player_view().unwrap();
        assert!(view.is_visible(distant_visible));
        assert!(!view.is_visible(hidden));
        let districts = &view.entity_knowledge().unwrap().districts;
        assert!(districts.last_seen(hidden_district).is_none());
        let public = districts.current(visible_district).unwrap();
        assert_eq!(public.plot, distant_visible);
        let public = serde_json::to_value(public).unwrap();
        assert!(public.get("buildings").is_none());
        assert!(district_choices(&view, unit).is_empty());
        (
            public,
            serde_json::to_value(view.tactical_options(unit)).unwrap(),
        )
    };
    let before = disclosed(&sim);

    for id in [visible_district, hidden_district] {
        sim.game
            .districts
            .get_mut(id)
            .unwrap()
            .buildings
            .extend(["university".to_owned()]);
    }
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(before, disclosed(&sim));
}
