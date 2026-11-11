use std::sync::Arc;

use c6_sim::{
    Command, MovementPoints, Simulator,
    culture::{Person, PersonLocation},
    ids::{CityId, PlayerId, PlotId},
    model::{City, District, Game, Phase, Player, PlayerKind, Religion, Unit, VictoryKind},
    production::ConstructionStatus,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::{ScoreBreakdown, score_breakdown, victories},
    tactics::{self, PillageTarget},
};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);

fn fixture() -> (Ruleset, Game) {
    let rules = Ruleset::stock();
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            turn_limit: 2,
            ..GameConfig::default()
        },
    )
    .unwrap();
    (rules, game)
}

fn city(game: &mut Game, owner: PlayerId, plot: u32, population: u32) -> CityId {
    let plot = PlotId(plot);
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population,
        territory: [plot].into(),
        ..City::default()
    });
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.city = Some(city);
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(city);
    player.capital.get_or_insert(city);
    city
}

#[test]
fn score_counts_completed_assets_and_historical_recruitment() {
    let (rules, mut game) = fixture();
    let capital = city(&mut game, A, 0, 4);
    let own_city = city(&mut game, A, 4, 2);
    let foreign_city = city(&mut game, B, 6, 4);
    let city_state = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Player::default()
    });
    let converted_city_state = city(&mut game, city_state, 8, 2);
    let religion = game.world.religions.insert(Religion {
        founder: A,
        holy_city: Some(capital),
        beliefs: ["work_ethic".into(), "tithe".into()].into(),
        ..Religion::default()
    });
    for (city, followers) in [(capital, 4), (foreign_city, 2), (converted_city_state, 2)] {
        game.cities
            .get_mut(city)
            .unwrap()
            .religion_followers
            .insert(religion, followers);
    }
    let player = game.players.get_mut(A).unwrap();
    player.religion = Some(religion);
    player
        .technologies
        .extend(["pottery".into(), "future_tech".into()]);
    player
        .civics
        .extend(["code_of_laws".into(), "future_civic".into()]);
    player.research.additional_completions = 2;
    player.civic_research.additional_completions = 1;
    player.era_score = 11;
    for (kind, plot, buildings, construction) in [
        (
            "city_center",
            0,
            &["monument"][..],
            ConstructionStatus::Complete,
        ),
        ("lavra", 1, &["shrine"][..], ConstructionStatus::Complete),
        ("campus", 2, &[][..], ConstructionStatus::Placed),
    ] {
        let plot = PlotId(plot);
        let district = game.districts.insert(District {
            kind: kind.into(),
            plot,
            city: capital,
            buildings: buildings.iter().map(|key| (*key).into()).collect(),
            construction,
            ..District::default()
        });
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(A);
        tile.district = Some(district);
        let capital = game.cities.get_mut(capital).unwrap();
        capital.districts.push(district);
        capital.territory.insert(plot);
    }
    let wonder_plot = PlotId(3);
    game.world.wonders.insert("pyramids".into(), capital);
    let tile = game.board.get_mut(wonder_plot).unwrap();
    tile.owner = Some(A);
    tile.wonder = Some("pyramids".into());
    game.cities
        .get_mut(capital)
        .unwrap()
        .territory
        .insert(wonder_plot);
    let culture = &mut game.systems.culture;
    culture.claimed.insert("hypatia".into());
    culture.people.push(Person {
        owner: A,
        definition: "hypatia".into(),
        location: PersonLocation::Retired,
        charges: 0,
        activations: 1,
        charge_grants: Default::default(),
    });
    culture.skipped.insert("boudica".into());

    let score = score_breakdown(&rules, &game, A).unwrap();
    assert_eq!(
        score,
        ScoreBreakdown {
            cities: 2,
            population: 6,
            territory: 5,
            districts: 2,
            unique_districts: 1,
            buildings: 3,
            wonders: 1,
            great_people: 1,
            founded_religion: true,
            beliefs: 2,
            foreign_religious_cities: 1,
            technologies: 4,
            civics: 3,
            era_score: 11,
        }
    );
    assert_eq!(score.empire_points(), 25);
    assert_eq!(score.religion_points(), 12);
    assert_eq!(score.total(), 85);

    let plot = PlotId(1);
    let district = game.board.get(plot).unwrap().district.unwrap();
    game.diplomacy.relation_mut(A, B).at_war = true;
    let raider = game.units.insert(Unit {
        owner: B,
        kind: "warrior".into(),
        plot,
        movement: MovementPoints::from_whole(6),
        hp: 100,
        ..Unit::default()
    });
    game.players.get_mut(B).unwrap().units.push(raider);
    for target in [
        PillageTarget::Building("shrine".into()),
        PillageTarget::District,
    ] {
        let command = tactics::Command::Pillage {
            unit: raider,
            target,
        };
        tactics::validate(&rules, &game, B, &command).unwrap();
        tactics::apply(&rules, &mut game, B, command);
    }
    assert!(game.districts.get(district).unwrap().buildings.is_empty());
    assert!(game.districts.get(district).unwrap().pillaged);
    assert!(game.systems.tactics.pillaged_buildings[&district].contains("shrine"));
    assert_eq!(score_breakdown(&rules, &game, A), Some(score));

    // Resolve the retained inventory according to current ownership. The Palace
    // is now in A's replacement seat, and B already has its own Palace.
    game.cities.get_mut(capital).unwrap().owner = B;
    game.players.get_mut(A).unwrap().cities = vec![own_city];
    game.players.get_mut(A).unwrap().capital = Some(own_city);
    game.players.get_mut(B).unwrap().cities.push(capital);
    for plot in 0..4 {
        game.board.get_mut(PlotId(plot)).unwrap().owner = Some(B);
    }
    let a = score_breakdown(&rules, &game, A).unwrap();
    let b = score_breakdown(&rules, &game, B).unwrap();
    assert_eq!(
        (a.cities, a.territory, a.buildings, a.wonders),
        (1, 1, 1, 0)
    );
    assert_eq!(
        (b.cities, b.territory, b.buildings, b.wonders),
        (2, 5, 3, 1)
    );
    assert_eq!(a.foreign_religious_cities, 2);
    assert_eq!(a.great_people, 1);
}

#[test]
fn eligible_survivors_use_component_ties_and_other_victories_take_precedence() {
    let (rules, mut game) = fixture();
    let eliminated = game.players.insert(Player {
        era_score: 100,
        ..Player::default()
    });
    for kind in [
        PlayerKind::CityState,
        PlayerKind::FreeCities,
        PlayerKind::Barbarian,
    ] {
        let id = game.players.insert(Player {
            kind,
            alive: true,
            era_score: 100,
            ..Player::default()
        });
        assert_eq!(score_breakdown(&rules, &game, id), None);
    }
    assert_eq!(score_breakdown(&rules, &game, eliminated), None);
    assert_eq!(score_breakdown(&rules, &game, PlayerId(u32::MAX)), None);
    game.players.get_mut(A).unwrap().era_score = -5;
    assert_eq!(score_breakdown(&rules, &game, A).unwrap().total(), 0);
    assert!(victories(&rules, &game).is_empty());

    game.turn = game.world.turn_limit;
    assert_eq!(victories(&rules, &game)[0].player, A);
    game.players.get_mut(A).unwrap().era_score = 3;
    game.players
        .get_mut(B)
        .unwrap()
        .civics
        .insert("code_of_laws".into());
    let score = victories(&rules, &game);
    assert_eq!((score[0].player, score[0].kind), (B, VictoryKind::Score));

    game.players.get_mut(A).unwrap().diplomatic_victory_points = 20;
    let wins = victories(&rules, &game);
    assert_eq!(wins.len(), 1);
    assert_eq!((wins[0].player, wins[0].kind), (A, VictoryKind::Diplomacy));

    game.players.get_mut(A).unwrap().alive = false;
    game.players.get_mut(B).unwrap().alive = false;
    assert!(victories(&rules, &game).is_empty());
}

#[test]
fn end_turn_stores_score_winner_at_the_round_limit() {
    let (rules, game) = fixture();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    for (actor, technology) in [(A, "mining"), (B, "pottery")] {
        sim.execute(
            actor,
            Command::ChooseResearch {
                technology: technology.into(),
            },
        )
        .unwrap();
        sim.execute(
            actor,
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
            },
        )
        .unwrap();
        sim.execute(actor, Command::EndTurn).unwrap();
    }
    assert_eq!(sim.game.phase, Phase::Finished);
    let winner = sim.game.world.winner.as_ref().unwrap();
    assert_eq!(
        (winner.player, winner.kind, winner.turn),
        (A, VictoryKind::Score, 2)
    );
}
