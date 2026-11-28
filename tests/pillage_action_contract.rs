use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::research::membership::CivicId;
use c6_sim::research::{ResearchKey, membership::TechnologyId};
use c6_sim::{
    MovementPoints, RouteTier,
    action_space::{ActionFamily, Availability},
    air::{self, Aircraft, Base},
    content::stock_ruleset,
    culture::{Person, PersonLocation, move_person_step},
    engine::{Command as EngineCommand, Error, Simulator},
    ids::*,
    model::*,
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

fn add_unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind,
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
    buildings: &[BuildingKind],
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
        buildings: buildings.iter().copied().collect(),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(ENEMY);
    tile.district = Some(id);
    id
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
    let unit = add_unit(&mut sim.game, ACTOR, UnitKind::HeavyChariot, ORIGIN);
    let tile = sim.game.board.get_mut(ORIGIN).unwrap();
    tile.road = RouteTier::Ancient;
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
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
fn direct_pillage_marks_a_defensible_district_without_damaging_its_buildings() {
    let mut sim = fixture();
    let unit = add_unit(&mut sim.game, ACTOR, UnitKind::Warrior, ORIGIN);
    let district = add_district(
        &mut sim.game,
        ORIGIN,
        DistrictKind::Oppidum,
        &[BuildingKind::Workshop],
    );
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
        PillageTarget::Building(BuildingKind::Workshop),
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
    assert!(district.buildings.is_unpillaged(BuildingKind::Workshop));
    assert_eq!(district.fortification, Some(fortification));
}

#[test]
fn pillage_credits_balances_and_research_progress_during_anarchy() {
    use c6_sim::{
        government::GovernmentPhase,
        research::{self, ResearchKind},
    };

    let mut sim = fixture();
    let science = ResearchKind::Technology;
    let goal = &ResearchKey::Technology(TechnologyId::Pottery);
    research::select(&sim.rules, &mut sim.game, ACTOR, science, *goal).unwrap();
    let cost = research::full_cost(&sim.rules, &sim.game, science, goal).unwrap();
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.civic_research.selected = None;
    player.research.investments.insert(*goal, cost - 1000);
    player.government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 1,
    };
    player.policies.clear();
    let gold = player.gold.cents();
    let faith = player.faith.hundredths();
    let plots: Vec<_> = sim.game.board.ids().take(4).collect();
    for (plot, kind) in [
        (plots[0], ImprovementKind::Mine),
        (plots[1], ImprovementKind::Pasture),
    ] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.owner = Some(ENEMY);
        tile.improvement = Some(Improvement {
            kind,
            pillaged: false,
        });
    }
    add_district(
        &mut sim.game,
        plots[2],
        DistrictKind::DiplomaticQuarter,
        &[BuildingKind::Consulate],
    );
    add_district(
        &mut sim.game,
        plots[3],
        DistrictKind::Campus,
        &[BuildingKind::Library],
    );
    let targets = [
        PillageTarget::Improvement,
        PillageTarget::Improvement,
        PillageTarget::Building(BuildingKind::Consulate),
        PillageTarget::Building(BuildingKind::Library),
    ];
    for (plot, target) in plots.into_iter().zip(targets) {
        let unit = add_unit(&mut sim.game, ACTOR, UnitKind::Warrior, plot);
        refresh_visibility(&sim.rules, &mut sim.game);
        sim.execute(ACTOR, tactical(Command::Pillage { unit, target }))
            .unwrap();
    }
    let player = sim.game.players.get(ACTOR).unwrap();
    assert_eq!(player.gold.cents(), gold + 5000);
    assert_eq!(player.faith.hundredths(), faith + 2500);
    assert_eq!(player.civic_research.overflow, 2500);
    assert!(player.technologies.contains(&TechnologyId::Pottery));
    assert_eq!(player.research.overflow, 1500);
}

#[test]
fn tile_pillage_progress_uses_the_pillagers_more_advanced_research_tree() {
    let mut sim = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    let tech_keys: Vec<_> = rules
        .technologies
        .keys()
        .take(6)
        .filter_map(|key| key.technology())
        .collect();
    let civic_keys: Vec<_> = rules
        .civics
        .keys()
        .filter(|key| **key != ResearchKey::Civic(CivicId::MilitaryTraining))
        .take(6)
        .cloned()
        .chain(std::iter::once(ResearchKey::Civic(
            CivicId::MilitaryTraining,
        )))
        .collect();
    rules
        .technologies
        .retain(|key, _| key.technology().is_some_and(|id| tech_keys.contains(&id)));
    rules.civics.retain(|key, _| civic_keys.contains(key));
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.technologies = tech_keys[..1].iter().copied().collect();
    player.civics = civic_keys[..1]
        .iter()
        .filter_map(|key| key.civic())
        .collect();
    let enemy = sim.game.players.get_mut(ENEMY).unwrap();
    enemy.technologies = tech_keys.iter().copied().collect();
    enemy.civics = civic_keys.iter().filter_map(|key| key.civic()).collect();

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
        .insert(civic_keys[1].civic().unwrap());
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
    player.civics = [CivicId::MilitaryTraining].into();
    player.policies = [PolicyKind::Raid].into();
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
fn based_aircraft_cannot_directly_pillage_its_neutral_airstrip() {
    let mut sim = fixture();
    let unit = add_unit(&mut sim.game, ACTOR, UnitKind::Fighter, ORIGIN);
    add_unit(&mut sim.game, ACTOR, UnitKind::Builder, ORIGIN);
    sim.game.board.get_mut(ORIGIN).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Airstrip,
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
fn stock_coastal_raid_keeps_hidden_targets_out_of_player_options() {
    let mut sim = fixture();
    let plot = sim.game.board.neighbors(ORIGIN)[0];
    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
    let ship = add_unit(&mut sim.game, ACTOR, UnitKind::Privateer, ORIGIN);
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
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

fn add_raid_person(
    game: &mut Game,
    owner: PlayerId,
    definition: &str,
    location: PersonLocation,
) -> u32 {
    let id = game.systems.culture.people.len() as u32;
    game.systems.culture.people.push(Person {
        definition: c6_sim::culture::PersonDefId::from_key(definition).unwrap(),
        owner,
        charges: 2,
        location,
        activations: 0,
        charge_grants: Default::default(),
    });
    id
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
    let ship = add_unit(&mut sim.game, ACTOR, UnitKind::BarbaryCorsair, ORIGIN);
    let initial_location = PersonLocation::OnMap {
        plot: away,
        movement: MovementPoints::ONE,
        embarked: false,
    };
    let person = add_raid_person(&mut sim.game, ENEMY, "boudica", initial_location);
    move_person_step(&sim.rules, &mut sim.game, person, plot, MovementPoints::ONE);
    let builder = add_unit(&mut sim.game, ENEMY, UnitKind::Builder, plot);
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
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
