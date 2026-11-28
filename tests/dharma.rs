use c6_sim::model::DistrictKind;
use c6_sim::{
    Command, Simulator,
    civilization::{self, Ability, traits::Trait},
    content::stock_ruleset,
    culture,
    engine::Currency,
    ids::*,
    model::*,
    player_view::ConstructionMethod,
    religion::{self, Command as ReligionCommand},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
};

const INDIA: PlayerId = PlayerId(0);
const OTHER: PlayerId = PlayerId(1);
const TRAIT_OWNER: &str = "test_dharma";

fn district(game: &mut Game, city: CityId, plot: PlotId, kind: DistrictKind, buildings: &[&str]) {
    let id = game.districts.insert(District {
        city,
        plot,
        kind,
        buildings: buildings.iter().map(|&key| key.into()).collect(),
        ..Default::default()
    });
    let city = game.cities.get_mut(city).unwrap();
    city.districts.push(id);
    city.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.district = Some(id);
    tile.owner = Some(city.owner);
}

fn fixture() -> (Ruleset, Game, CityId, CityId) {
    let mut rules = stock_ruleset();
    // A different civilization key exercises dispatch through installed traits.
    rules
        .civilizations
        .insert(TRAIT_OWNER.into(), rules.civilizations["india"].clone());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.faith = 100_000.into();
        player.civilization = "rome".into();
        player.leader = "trajan".into();
    }
    let indian = game.players.get_mut(INDIA).unwrap();
    indian.civilization = TRAIT_OWNER.into();
    indian.leader = "gandhi".into();
    indian.technologies.insert("writing".into());
    for plot in &mut game.board.plots {
        *plot = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    game.board.cliff_edges.clear();
    let [home, peer] = [(INDIA, PlotId(10)), (OTHER, PlotId(25))].map(|(owner, plot)| {
        let city = game.cities.insert(City {
            plot,
            owner,
            founder: owner,
            population: 6,
            hp: 200,
            ..Default::default()
        });
        game.board.get_mut(plot).unwrap().city = Some(city);
        let player = game.players.get_mut(owner).unwrap();
        player.cities.push(city);
        player.capital = Some(city);
        district(&mut game, city, plot, DistrictKind::CityCenter, &["palace"]);
        city
    });
    let neighbors = game.board.neighbors(PlotId(10));
    district(
        &mut game,
        home,
        neighbors[0],
        DistrictKind::HolySite,
        &["shrine", "temple"],
    );
    district(&mut game, home, neighbors[1], DistrictKind::Campus, &[]);
    visibility::refresh_visibility(&rules, &mut game);
    (rules, game, home, peer)
}

fn faith(game: &mut Game, founder: PlayerId, name: &str, beliefs: &[&str]) -> ReligionId {
    game.world.religions.insert(Religion {
        founder,
        name: name.into(),
        beliefs: beliefs.iter().map(|&key| key.into()).collect(),
        holy_city: None,
    })
}

#[test]
fn satyagraha_credits_met_peaceful_founders_to_the_national_faith_balance() {
    let (rules, mut game, city, _) = fixture();
    game.players.get_mut(INDIA).unwrap().met.remove(&OTHER);
    let city_faith = c6_sim::query::city_yields(&rules, &game, city).faith;
    game.players.insert(Player {
        alive: true,
        kind: PlayerKind::Barbarian,
        ..Default::default()
    });
    for (founder, name) in [(INDIA, "Indian religion"), (OTHER, "Other religion")] {
        let religion = faith(&mut game, founder, name, &[]);
        game.players.get_mut(founder).unwrap().religion = Some(religion);
    }
    assert_eq!(
        c6_sim::query::city_yields(&rules, &game, city).faith,
        city_faith
    );

    let credit = |game: &mut Game| {
        let balance = |game: &Game| game.players.get(INDIA).unwrap().faith.raw_q8();
        let opening = balance(game);
        religion::on_player_turn(&rules, game, INDIA);
        balance(game) - opening
    };
    assert_eq!(credit(&mut game), 5 * 256);
    game.players.get_mut(INDIA).unwrap().met.insert(OTHER);
    assert_eq!(credit(&mut game), 10 * 256);
    game.diplomacy.relation_mut(INDIA, OTHER).at_war = true;
    assert_eq!(credit(&mut game), 0);
}

#[test]
fn minority_follower_beliefs_apply_once_even_without_a_city_majority() {
    let (mut rules, mut game, city, _) = fixture();
    let relic = faith(
        &mut game,
        OTHER,
        "Relic faith",
        &["reliquaries", "mosque", "tithe"],
    );
    let food = faith(
        &mut game,
        OTHER,
        "Food faith",
        &["feed_the_world", "zen_meditation"],
    );
    let duplicate = faith(&mut game, OTHER, "Imported duplicate", &["feed_the_world"]);
    let absent = faith(&mut game, OTHER, "No followers", &["work_ethic"]);
    game.cities.get_mut(city).unwrap().religion_followers =
        [(relic, 2), (food, 2), (duplicate, 1), (absent, 0)].into();
    assert_eq!(religion::majority(game.cities.get(city).unwrap()), None);
    assert!(culture::create_relic(&mut game, INDIA, Some(city)));
    let city_faith = |r: &Ruleset, g: &Game| culture::city_yields(r, g, city).faith;
    let city_tourism = |r: &Ruleset, g: &Game| culture::tourism_sources(r, g, INDIA).religious;
    let mut ordinary = game.clone();
    ordinary.players.get_mut(INDIA).unwrap().civilization = "rome".into();

    assert!(city_faith(&rules, &ordinary) > 0);
    assert!(city_tourism(&rules, &ordinary) > 0);
    assert_eq!(city_faith(&rules, &game), 3 * city_faith(&rules, &ordinary));
    assert_eq!(
        city_tourism(&rules, &game),
        3 * city_tourism(&rules, &ordinary)
    );
    assert_eq!(religion::city_yields(&rules, &game, city).food, 600);
    assert_eq!(religion::housing(&rules, &game, city), 4);
    assert_eq!(religion::amenities(&rules, &game, city), 1);
    assert_eq!(
        civilization::traits::amenities(&rules, &game, city)
            - civilization::traits::amenities(&rules, &ordinary, city),
        3
    );
    for inactive in ["tithe", "mosque", "work_ethic"] {
        assert!(!religion::follower_belief_active(
            &rules, &game, city, inactive
        ));
    }
    assert!(!religion::worship_building_allowed(
        &rules, &game, city, "mosque"
    ));
    rules.beliefs.remove("reliquaries");
    assert_eq!(city_faith(&rules, &game), city_faith(&rules, &ordinary));
    assert_eq!(city_tourism(&rules, &game), city_tourism(&rules, &ordinary));
}

#[test]
fn minority_purchase_unlocks_agree_with_player_choices_and_checked_execution() {
    let (rules, mut game, city, _) = fixture();
    game.world.victory_conditions = VictoryConditions::from_enabled(
        VictoryKind::ALL
            .into_iter()
            .filter(|&kind| kind != VictoryKind::Religion),
    );
    let majority = faith(&mut game, OTHER, "Local majority", &["choral_music"]);
    let monks = faith(&mut game, OTHER, "Monk faith", &["warrior_monks"]);
    let jesuit = faith(&mut game, INDIA, "Education faith", &["jesuit_education"]);
    game.cities.get_mut(city).unwrap().religious_pressure =
        [(majority, 2000), (monks, 300), (jesuit, 300)].into();
    religion::add_pressure(&mut game, city, majority, 0);
    let monk = Command::System(SystemCommand::Religion(ReligionCommand::Purchase {
        city,
        kind: "warrior_monk".into(),
    }));
    let library = Command::Purchase {
        city,
        item: Production::Building("library".into()),
        currency: Currency::Faith,
    };
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let offered = |sim: &Simulator, command: &Command| {
        let view = sim.player_view().unwrap();
        match command {
            Command::System(SystemCommand::Religion(ReligionCommand::Purchase {
                city, ..
            })) => view
                .religion_city_options(*city)
                .iter()
                .any(|family| family.choices.contains(command)),
            Command::Purchase {
                city,
                item,
                currency,
            } => view
                .assess_construction(*city, item, ConstructionMethod::Purchase(*currency))
                .is_ok(),
            _ => panic!("unexpected purchase {command:?}"),
        }
    };
    let mut multiple_monk_faiths = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    let duplicate = faith(
        &mut multiple_monk_faiths.game,
        OTHER,
        "Another Monk faith",
        &["warrior_monks"],
    );
    assert!(!offered(&multiple_monk_faiths, &monk));
    assert!(multiple_monk_faiths.validate(INDIA, &monk).is_err());
    religion::add_pressure(&mut multiple_monk_faiths.game, city, majority, 400);
    religion::add_pressure(&mut multiple_monk_faiths.game, city, monks, 300);
    religion::add_pressure(&mut multiple_monk_faiths.game, city, duplicate, 600);
    assert!(offered(&multiple_monk_faiths, &monk));
    multiple_monk_faiths.validate(INDIA, &monk).unwrap();

    let rng = sim.game.rng.clone();
    for cmd in [&monk, &library] {
        assert!(offered(&sim, cmd), "policy choice {cmd:?}");
        sim.validate(INDIA, cmd).unwrap();
    }
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .religious_pressure
        .remove(&majority);
    religion::add_pressure(&mut sim.game, city, majority, 0);
    assert_eq!(religion::majority(sim.game.cities.get(city).unwrap()), None);
    assert!(offered(&sim, &monk));
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&monk)
    );
    let mut no_majority = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    no_majority.execute(INDIA, monk.clone()).unwrap();
    assert!(
        no_majority
            .game
            .units
            .iter()
            .any(|(_, unit)| { unit.kind == "warrior_monk" && unit.religion == Some(jesuit) })
    );

    let mut no_religion = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    no_religion
        .game
        .world
        .religions
        .get_mut(jesuit)
        .unwrap()
        .founder = OTHER;
    let before_ids: Vec<_> = no_religion.game.units.ids().collect();
    let before_faith = no_religion
        .game
        .players
        .get(INDIA)
        .unwrap()
        .faith
        .hundredths();
    let price =
        religion::purchase_cost(&no_religion.rules, &no_religion.game, city, "warrior_monk")
            .unwrap();
    no_religion.execute(INDIA, monk.clone()).unwrap();
    assert_eq!(no_religion.game.units.ids().collect::<Vec<_>>(), before_ids);
    assert_eq!(
        no_religion
            .game
            .players
            .get(INDIA)
            .unwrap()
            .faith
            .hundredths(),
        before_faith - price
    );
    let saved = serde_json::to_value(&no_religion.game).unwrap();
    assert!(saved["units"]["unplaced"].is_null());
    assert!(
        !no_religion
            .game
            .systems
            .religion
            .purchase_counts
            .contains_key(&INDIA)
    );

    assert!(offered(&sim, &library));
    sim.execute(INDIA, library).unwrap();

    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .religious_pressure
        .insert(majority, 2000);
    religion::add_pressure(&mut sim.game, city, majority, 0);
    sim.execute(INDIA, monk).unwrap();
    let unit = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.kind == "warrior_monk")
        .unwrap()
        .1;
    assert_eq!(unit.religion, Some(majority));
    let missionary = Command::System(SystemCommand::Religion(ReligionCommand::Purchase {
        city,
        kind: "missionary".into(),
    }));
    sim.execute(INDIA, missionary).unwrap();
    let unit = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.kind == "missionary")
        .unwrap()
        .1;
    assert_eq!(unit.religion, Some(majority));
    assert_eq!(unit.charges, 5);
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn route_owner_dharma_doubles_both_contributions_in_the_shared_pressure_pipeline() {
    let (rules, mut game, origin, destination) = fixture();
    let home = faith(&mut game, INDIA, "Origin faith", &[]);
    let abroad = faith(&mut game, OTHER, "Destination faith", &[]);
    game.players.get_mut(INDIA).unwrap().religion = Some(home);
    game.players.get_mut(OTHER).unwrap().religion = Some(abroad);
    for (city, religion) in [(origin, home), (destination, abroad)] {
        let c = game.cities.get_mut(city).unwrap();
        c.religious_pressure.insert(religion, 4000);
        religion::recompute_followers(c);
    }
    let mut no_route = game.clone();
    let trader = game.units.insert(Unit {
        owner: INDIA,
        kind: "trader".into(),
        plot: game.cities.get(origin).unwrap().plot,
        hp: 100,
        ..Default::default()
    });
    game.players.get_mut(INDIA).unwrap().units.push(trader);
    game.trade_routes.insert(TradeRoute {
        owner: INDIA,
        origin,
        destination,
        trader,
        path: vec![
            game.cities.get(origin).unwrap().plot,
            game.cities.get(destination).unwrap().plot,
        ],
        path_domains: Vec::new(),
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    });
    let mut ordinary = game.clone();
    let mut ordinary_rules = rules.clone();
    ordinary_rules
        .civilizations
        .get_mut(TRAIT_OWNER)
        .unwrap()
        .abilities
        .retain(|ability| !matches!(ability, Ability::Rule(Trait::Dharma)));
    let pressure = |g: &Game, city: CityId, r: ReligionId| {
        g.cities
            .get(city)
            .unwrap()
            .religious_pressure
            .get(&r)
            .copied()
            .unwrap_or(0)
    };
    for round in 1..=2 {
        for actor in [INDIA, OTHER] {
            religion::on_player_turn(&rules, &mut no_route, actor);
            religion::on_player_turn(&ordinary_rules, &mut ordinary, actor);
            religion::on_player_turn(&rules, &mut game, actor);
        }
        let outgoing = pressure(&no_route, destination, home);
        let returning = pressure(&no_route, origin, abroad);
        assert_eq!(pressure(&game, destination, home) - outgoing, 2 * round);
        assert_eq!(pressure(&ordinary, destination, home) - outgoing, round);
        assert_eq!(pressure(&game, origin, abroad) - returning, round);
        assert_eq!(pressure(&ordinary, origin, abroad) - returning, round / 2);
    }
    assert_eq!(game.rng, no_route.rng);
}
