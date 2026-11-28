use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use std::sync::Arc;

use c6_sim::{
    Simulator,
    civilization::CivilizationSelection,
    engine::{Command, grant_research},
    ids::PlayerId,
    model::{Era, PlayerKind},
    research::{self, ResearchKind::*},
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game_with_roster},
};

fn simulator(major_players: u32) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let identity = CivilizationSelection {
        civilization: CivilizationKind::Rome,
        leader: LeaderKind::Trajan,
    };
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            seed: 37,
            width: 36,
            height: 24,
            major_players,
            city_states: 2,
            barbarians: true,
            game_speed: GameSpeed::Epic,
            ..GameConfig::default()
        },
        &vec![identity; major_players as usize],
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn player_of_kind(sim: &Simulator, kind: PlayerKind) -> PlayerId {
    sim.game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == kind).then_some(id))
        .unwrap()
}

fn choose_technology(sim: &mut Simulator, key: TechnologyId) {
    sim.execute(
        sim.game.active_player,
        Command::ChooseResearch { technology: key },
    )
    .unwrap();
}

#[test]
fn discoveries_count_living_majors_individually_and_update_only_eligible_players() {
    let mut sim = simulator(4);
    let key = &ResearchKey::Technology(TechnologyId::Pottery);
    sim.game.world.era = Era::Classical;
    let price = research::full_cost(&sim.rules, &sim.game, Technology, key).unwrap();
    assert_eq!(price, 3000);
    let actor = sim.game.active_player;
    let teammate = PlayerId(1);
    let surviving_rival = PlayerId(2);
    let defeated_major = PlayerId(3);
    let city_state = PlayerId(4);
    let already_known_city_state = PlayerId(5);
    let barbarian = player_of_kind(&sim, PlayerKind::Barbarian);
    let free_cities = player_of_kind(&sim, PlayerKind::FreeCities);
    sim.game.players.get_mut(free_cities).unwrap().alive = false;
    for id in [actor, teammate] {
        sim.game.players.get_mut(id).unwrap().team = Some(1);
    }
    let defeated = sim.game.players.get_mut(defeated_major).unwrap();
    defeated.alive = false;
    defeated.technologies.insert(key.technology().unwrap());
    sim.game
        .players
        .get_mut(already_known_city_state)
        .unwrap()
        .technologies
        .insert(key.technology().unwrap());
    for (id, progress) in [(city_state, 120), (free_cities, price + 300)] {
        let player = sim.game.players.get_mut(id).unwrap();
        assert!(!player.met.contains(&teammate));
        player.research.investments.insert(*key, progress);
    }

    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, price).unwrap();
    choose_technology(&mut sim, key.technology().unwrap());
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 0).unwrap();
    assert_eq!(
        sim.game
            .players
            .get(city_state)
            .unwrap()
            .research
            .invested(key),
        120
    );

    assert!(grant_research(&sim.rules, &mut sim.game, teammate, key, false).unwrap());
    choose_technology(&mut sim, TechnologyId::Mining);
    for id in [city_state, free_cities] {
        let player = sim.game.players.get(id).unwrap();
        assert_eq!(player.research.invested(key), price - 100);
        assert!(!player.technologies.contains(&key.technology().unwrap()));
        assert_eq!(player.research.selected, None);
    }
    for id in [surviving_rival, already_known_city_state, barbarian] {
        let player = sim.game.players.get(id).unwrap();
        assert_eq!(player.research.invested(key), 0);
    }
}

#[test]
fn civic_catch_up_settles_from_a_saved_completion_and_leaves_one_culture_to_spend() {
    let mut sim = simulator(2);
    let key = &ResearchKey::Civic(CivicId::CodeOfLaws);
    let city_state = PlayerId(2);
    let other_city_state = PlayerId(3);
    let free_cities = player_of_kind(&sim, PlayerKind::FreeCities);
    let price = research::full_cost(&sim.rules, &sim.game, Civic, key).unwrap();
    let prior_progress = 120;
    for (recipient, progress) in [(city_state, prior_progress), (other_city_state, price - 50)] {
        research::select(&sim.rules, &mut sim.game, recipient, Civic, *key).unwrap();
        research::credit_income(&sim.rules, &mut sim.game, recipient, Civic, progress).unwrap();
    }
    assert!(grant_research(&sim.rules, &mut sim.game, PlayerId(1), key, true).unwrap());
    sim.game
        .players
        .get_mut(city_state)
        .unwrap()
        .civic_research
        .overflow = 20.into();

    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for sim in [&mut sim, &mut replay] {
        let mut expected = sim.game.clone();
        c6_sim::culture::record_culture(&mut expected, city_state, price - 100 - prior_progress);
        c6_sim::culture::record_culture(&mut expected, free_cities, price - 100);
        let rng = sim.game.rng.clone();
        choose_technology(sim, TechnologyId::Mining);
        let player = sim.game.players.get(city_state).unwrap();
        assert_eq!(player.civic_research.selected.as_ref(), Some(key));
        assert_eq!(player.civic_research.invested(key), price - 100);
        assert_eq!(player.civic_research.overflow, 20);
        assert!(!player.civics.contains(&key.civic().unwrap()));
        assert!(!player.boosted_civics.contains(&key.civic().unwrap()));
        for recipient in [other_city_state, free_cities] {
            let player = sim.game.players.get(recipient).unwrap();
            assert_eq!(player.civic_research.invested(key), price - 100);
            assert!(!player.civics.contains(&key.civic().unwrap()));
        }
        assert_eq!(
            sim.game.systems.culture.lifetime_culture,
            expected.systems.culture.lifetime_culture
        );
        assert_eq!(sim.game.rng, rng);

        research::credit_income(&sim.rules, &mut sim.game, city_state, Civic, 80).unwrap();
        let player = sim.game.players.get(city_state).unwrap();
        assert!(player.civics.contains(&key.civic().unwrap()));
        assert_eq!(player.civic_research.overflow, 0);

        let other_track = &mut sim
            .game
            .players
            .get_mut(other_city_state)
            .unwrap()
            .civic_research;
        other_track.investments.remove(key);
        choose_technology(sim, TechnologyId::Pottery);
        let other_track = &sim
            .game
            .players
            .get(other_city_state)
            .unwrap()
            .civic_research;
        assert_eq!(other_track.invested(key), 0);
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}
