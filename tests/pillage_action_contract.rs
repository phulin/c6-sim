use c6_sim::{
    MovementPoints,
    action_space::{ActionFamily, Availability},
    content::stock_ruleset,
    engine::{Command as EngineCommand, Simulator},
    ids::*,
    model::*,
    production::ConstructionStatus,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::{self, Command, PillageTarget},
    visibility::{Observation, observe_with_rules, refresh_visibility},
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);
const ENEMY: PlayerId = PlayerId(1);
const ORIGIN: PlotId = PlotId(0);

fn fixture() -> Simulator {
    let rules = Arc::new(stock_ruleset());
    let mut game = new_game(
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
    game.units = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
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

fn add_district(game: &mut Game, plot: PlotId, kind: &str, buildings: &[&str]) -> DistrictId {
    let city = game.cities.insert(City {
        owner: ENEMY,
        plot: PlotId(game.board.width * 10),
        ..Default::default()
    });
    game.players.get_mut(ENEMY).unwrap().cities.push(city);
    let id = game.districts.insert(District {
        city,
        plot,
        kind: kind.into(),
        buildings: buildings.iter().map(|key| (*key).to_owned()).collect(),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(ENEMY);
    tile.district = Some(id);
    id
}

fn district_choices(sim: &Simulator, observation: &Observation) -> Vec<Command> {
    let mut result = Vec::new();
    for family in tactics::action_options(&sim.rules, observation) {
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

fn observe(sim: &Simulator) -> Observation {
    observe_with_rules(&sim.rules, &sim.game, ACTOR).unwrap()
}

fn tactical(cmd: Command) -> EngineCommand {
    EngineCommand::System(SystemCommand::Tactics(cmd))
}

#[test]
fn empty_government_plaza_offers_direct_district_pillage() {
    let mut sim = fixture();
    let unit = add_unit(&mut sim.game, ACTOR, "slinger", ORIGIN);
    let district = add_district(&mut sim.game, ORIGIN, "government_plaza", &[]);
    refresh_visibility(&sim.rules, &mut sim.game);

    let absent = Command::Pillage {
        unit,
        target: PillageTarget::Building("queens_bibliotheque".into()),
    };
    let present = Command::Pillage {
        unit,
        target: PillageTarget::District,
    };
    let observation = observe(&sim);
    assert!(observation.known_players[&ENEMY].at_war);
    assert_eq!(
        district_choices(&sim, &observation),
        std::slice::from_ref(&present)
    );
    assert!(sim.validate(ACTOR, &tactical(absent)).is_err());

    let before = sim.game.rng.clone();
    let gold = sim.game.players.get(ACTOR).unwrap().gold;
    sim.execute(ACTOR, tactical(present)).unwrap();
    assert!(sim.game.districts.get(district).unwrap().pillaged);
    assert_eq!(sim.game.players.get(ACTOR).unwrap().gold, gold + 5000);
    assert_eq!(sim.game.rng, before);
}

#[test]
fn coastal_raids_use_actual_prerequisites_and_visible_guards() {
    let mut sim = fixture();
    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
    let plot = sim.game.board.neighbors(ORIGIN)[0];
    let unit = add_unit(&mut sim.game, ACTOR, "privateer", ORIGIN);
    let district = add_district(&mut sim.game, plot, "campus", &["library", "university"]);
    refresh_visibility(&sim.rules, &mut sim.game);

    let raid = |target| Command::CoastalRaid { unit, plot, target };
    let university = raid(PillageTarget::Building("university".into()));
    let library = raid(PillageTarget::Building("library".into()));
    let absent = raid(PillageTarget::Building("research_lab".into()));
    let bare = raid(PillageTarget::District);
    assert_eq!(
        district_choices(&sim, &observe(&sim)),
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
    let observed = observe(&guarded);
    assert!(observed.units.iter().any(|(id, _)| *id == guard));
    assert!(district_choices(&guarded, &observed).is_empty());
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
    assert!(district_choices(&unfinished, &observe(&unfinished)).is_empty());
    assert!(
        unfinished
            .validate(ACTOR, &tactical(university.clone()))
            .is_err()
    );

    let before = sim.game.rng.clone();
    sim.execute(ACTOR, tactical(university)).unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().plot, ORIGIN);
    assert_eq!(sim.game.rng, before);
    assert_eq!(district_choices(&sim, &observe(&sim)), [library]);
}

#[test]
fn foreign_building_changes_outside_the_raid_footprint_are_indistinguishable() {
    let mut sim = fixture();
    sim.game.board.get_mut(ORIGIN).unwrap().terrain = Terrain::Coast;
    add_unit(&mut sim.game, ACTOR, "privateer", ORIGIN);
    let at_distance = |n| {
        sim.game
            .board
            .ids()
            .find(|&p| sim.game.board.distance(ORIGIN, p) == Some(n))
            .unwrap()
    };
    let distant_visible = at_distance(2);
    let hidden = at_distance(6);
    let visible_district = add_district(&mut sim.game, distant_visible, "campus", &["library"]);
    let hidden_district = add_district(&mut sim.game, hidden, "campus", &["library"]);
    refresh_visibility(&sim.rules, &mut sim.game);
    let first = observe(&sim);
    assert!(first.visible.contains(&distant_visible));
    assert!(!first.visible.contains(&hidden));
    assert!(
        first
            .domains
            .tactics
            .as_ref()
            .unwrap()
            .local_pillage_buildings
            .is_empty()
    );

    for id in [visible_district, hidden_district] {
        sim.game
            .districts
            .get_mut(id)
            .unwrap()
            .buildings
            .extend(["university".to_owned()]);
    }
    let second = observe(&sim);
    assert_eq!(
        serde_json::to_value(&first).unwrap(),
        serde_json::to_value(&second).unwrap()
    );
    assert_eq!(
        district_choices(&sim, &first),
        district_choices(&sim, &second)
    );
}
