use c6_sim::model::BuildingKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::UnitKind;
use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/city_state_opening.rs"]
mod city_state_opening;

use c6_sim::{
    Command, Simulator,
    civilization::CivilizationSelection,
    ids::{CityId, PlayerId, UnitId},
    model::{Game, Production, VictoryConditions, VictoryKind},
    query,
    research::ResearchKind,
    rules::Ruleset,
    setup::{GameConfig, StartEra, new_game_with_roster},
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);

fn settlement_fixture(
    rules: &Ruleset,
    start_era: StartEra,
    leader: (CivilizationKind, LeaderKind),
) -> Result<Game, String> {
    fixture(
        rules,
        GameConfig {
            start_era,
            victory_conditions: VictoryConditions::from_enabled(
                VictoryKind::ALL
                    .into_iter()
                    .filter(|&kind| kind != VictoryKind::Domination),
            ),
            ..GameConfig::default()
        },
        leader,
    )
}

fn fixture(
    rules: &Ruleset,
    mut config: GameConfig,
    leader: (CivilizationKind, LeaderKind),
) -> Result<Game, String> {
    config.major_players = 1;
    config.city_states = 0;
    config.barbarians = false;
    config.tribal_villages = false;
    new_game_with_roster(
        rules,
        config,
        &[CivilizationSelection {
            civilization: leader.0,
            leader: leader.1,
        }],
    )
}

fn found(sim: &mut Simulator, settler: UnitId, name: &str) -> CityId {
    sim.execute(
        ACTOR,
        Command::FoundCity {
            settler,
            name: name.into(),
        },
    )
    .unwrap();
    *sim.game.players.get(ACTOR).unwrap().cities.last().unwrap()
}

fn configure_policies(sim: &mut Simulator) {
    sim.execute(
        ACTOR,
        Command::SetPolicies {
            policies: vec![PolicyKind::Discipline, PolicyKind::UrbanPlanning],
        },
    )
    .unwrap();
}

#[test]
fn ancient_opening_selects_code_of_laws_before_the_first_city() {
    let rules = Ruleset::stock();
    let game = fixture(
        &rules,
        GameConfig::default(),
        (CivilizationKind::Rome, LeaderKind::Trajan),
    )
    .unwrap();
    let sim = Simulator::new(Arc::new(rules), game).unwrap();
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.research_queue(ResearchKind::Civic)
            .iter()
            .map(|key| key.as_str())
            .collect::<Vec<_>>(),
        ["code_of_laws"]
    );
    assert!(
        !view
            .obligations()
            .contains(&c6_sim::engine::Obligation::Civic)
    );
}

#[test]
fn ancient_city_states_find_their_capital_on_the_first_activation() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            major_players: 1,
            city_states: 1,
            city_state_pool: Some(vec!["geneva".into()]),
            barbarians: false,
            ..GameConfig::default()
        },
        &[CivilizationSelection {
            civilization: CivilizationKind::Rome,
            leader: LeaderKind::Trajan,
        }],
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = PlayerId(1);
    assert!(sim.game.players.get(actor).unwrap().capital.is_none());
    city_state_opening::found_city_state_capital(&mut sim, actor);
    let player = sim.game.players.get(actor).unwrap();
    let capital = player.capital.unwrap();
    assert_eq!(player.cities, [capital]);
    let city = sim.game.cities.get(capital).unwrap();
    assert_eq!((city.name.as_str(), city.founded_turn), ("Geneva", 1));
}

#[test]
fn opening_combat_history_is_independent_of_the_units_on_the_map() {
    let rules = Ruleset::stock();
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            major_players: 1,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
        &[CivilizationSelection {
            civilization: CivilizationKind::Aztec,
            leader: LeaderKind::Montezuma,
        }],
    )
    .unwrap();
    let player = game.players.get(ACTOR).unwrap();
    assert!(
        player
            .units
            .iter()
            .any(|&id| game.units.get(id).unwrap().kind == UnitKind::EagleWarrior)
    );
    assert!(rules.units[UnitKind::EagleWarrior].melee > 20);
    assert_eq!(game.systems.tactics.strongest_melee[&ACTOR], 20);
    assert_eq!(game.systems.tactics.strongest_melee[&PlayerId(1)], 25);
}

#[test]
fn starting_settlers_deliver_saved_grants_and_later_cities_keep_the_founding_profile() {
    let rules = Arc::new(Ruleset::stock());
    let game = settlement_fixture(
        &rules,
        StartEra::Renaissance,
        (CivilizationKind::Rome, LeaderKind::Trajan),
    )
    .unwrap();
    let settlers: Vec<_> = game
        .units
        .iter()
        .filter_map(|(id, u)| (u.opening_settler_for == Some(ACTOR)).then_some(id))
        .collect();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    configure_policies(&mut sim);
    let capital = found(&mut sim, settlers[0], "Capital");
    let city = sim.game.cities.get(capital).unwrap();
    assert_eq!(
        (city.population, city.housing_bonus, city.amenities_bonus),
        (7, 5, 3)
    );
    assert_eq!(
        city.territory.len(),
        sim.game.board.neighbors(city.plot).len() + 4
    );
    let center = sim.game.districts.get(city.districts[0]).unwrap();
    for building in [
        BuildingKind::Monument,
        BuildingKind::Granary,
        BuildingKind::AncientWalls,
    ] {
        assert!(center.building_operational(building), "{building}");
    }
    for key in [UnitKind::Builder, UnitKind::Pikeman, UnitKind::Trader] {
        assert_eq!(
            sim.game
                .units
                .iter()
                .filter(|(_, unit)| unit.kind == key)
                .count(),
            1
        );
    }
    assert!(sim.game.units.iter().any(|(_, unit)| {
        unit.kind == UnitKind::Trader && unit.owner == ACTOR && unit.plot == city.plot
    }));

    let saved = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(rules, &saved).unwrap();
    let center = sim.game.cities.get(capital).unwrap().plot;
    let next = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            sim.game.board.distance(plot, center).unwrap() >= 5
                && query::is_passable_land(sim.game.board.get(plot).unwrap())
                && c6_sim::geography::natural_wonder_at(&sim.game, plot).is_none()
        })
        .unwrap();
    sim.game.units.get_mut(settlers[1]).unwrap().plot = next;
    let second = found(&mut sim, settlers[1], "Second");
    let city = sim.game.cities.get(second).unwrap();
    assert_eq!(
        (city.population, city.housing_bonus, city.amenities_bonus),
        (2, 1, 0)
    );
    for (key, count) in [
        (UnitKind::Builder, 2),
        (UnitKind::Pikeman, 2),
        (UnitKind::Trader, 1),
    ] {
        assert_eq!(
            sim.game
                .units
                .iter()
                .filter(|(_, unit)| unit.kind == key)
                .count(),
            count
        );
    }

    let plot = sim
        .game
        .cities
        .get(capital)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            let draft = Production::District {
                kind: DistrictKind::Campus,
                plot,
                layout: Default::default(),
            };
            sim.validate(
                ACTOR,
                &Command::SetProduction {
                    city: capital,
                    production: draft,
                },
            )
            .is_ok()
        })
        .unwrap();
    let campus = Production::District {
        kind: DistrictKind::Campus,
        plot,
        layout: Default::default(),
    };
    sim.execute(
        ACTOR,
        Command::SetProduction {
            city: capital,
            production: campus.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, capital, &campus).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, capital, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        capital,
        &mut Vec::new()
    ));
    let district = sim.game.board.get(plot).unwrap().district.unwrap();
    assert!(
        sim.game
            .districts
            .get(district)
            .unwrap()
            .building_operational(BuildingKind::Library)
    );

    let train = Production::Unit(UnitKind::Settler.into());
    sim.execute(
        ACTOR,
        Command::SetProduction {
            city: capital,
            production: train.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, capital, &train).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, capital, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        capital,
        &mut Vec::new()
    ));
    let trained = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.kind == UnitKind::Settler)
        .unwrap()
        .0;
    let third_plot = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            sim.game
                .cities
                .iter()
                .all(|(_, city)| sim.game.board.distance(plot, city.plot).unwrap() >= 5)
                && query::is_passable_land(sim.game.board.get(plot).unwrap())
                && c6_sim::geography::natural_wonder_at(&sim.game, plot).is_none()
        })
        .unwrap();
    sim.game.units.get_mut(trained).unwrap().plot = third_plot;
    let units_before = sim.game.units.len();
    let third = found(&mut sim, trained, "Third");
    assert_eq!(sim.game.cities.get(third).unwrap().population, 2);
    assert_eq!(sim.game.units.len(), units_before - 1);
}

#[test]
fn future_is_not_a_start_era() {
    assert!("future".parse::<StartEra>().is_err());
    assert!(serde_json::from_str::<StartEra>(r#""future""#).is_err());
}

#[test]
fn later_starts_count_completed_research_in_plot_prices_and_block_past_wonders() {
    use c6_sim::city_economy;
    let rules = Arc::new(Ruleset::stock());
    let game = settlement_fixture(
        &rules,
        StartEra::Medieval,
        (CivilizationKind::Rome, LeaderKind::Trajan),
    )
    .unwrap();
    let settler = game
        .units
        .iter()
        .find(|(_, u)| u.kind == UnitKind::Settler)
        .unwrap()
        .0;
    let mut sim = Simulator::new(rules, game).unwrap();
    configure_policies(&mut sim);
    let city = found(&mut sim, settler, "Capital");
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim.game.board.neighbors(center)[0];
    let wonder = Command::SetProduction {
        city,
        production: Production::Wonder {
            kind: WonderKind::Pyramids,
            plot,
            layout: Default::default(),
        },
    };
    let error = sim.validate(ACTOR, &wonder).unwrap_err();
    assert!(format!("{error:?}").contains("unavailable for the selected Start Era"));
    assert!(!sim.player_view().unwrap().allows(&wonder).unwrap());

    let plot = sim
        .game
        .board
        .ids()
        .find(|&plot| city_economy::eligible_border_tile(&sim.game, city, plot, 3))
        .unwrap();
    let distance = f64::from(sim.game.board.distance(center, plot).unwrap());
    let player = sim.game.players.get(ACTOR).unwrap();
    let tech = player.technologies.len() as f64 / sim.rules.technologies.len() as f64;
    let civic = player.civics.len() as f64 / sim.rules.civics.len() as f64;
    let gold = (25.0 * distance * (1.0 + 4.0 * tech.max(civic)) / 5.0).floor() as i32 * 5;
    assert!(f64::from(gold) > 25.0 * distance);
    assert_eq!(
        city_economy::tile_purchase_cost(&sim.rules, &sim.game, city, plot),
        Some(gold * 100)
    );
}
