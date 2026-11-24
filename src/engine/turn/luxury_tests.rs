use super::settle_owner_economy;
use crate::{
    city_economy::FoodBank,
    hex::Board,
    ids::PlotId,
    model::{City, Plot, Production, Terrain},
    modifier::{Condition, Effect, Modifier, Target},
    production, query,
    research::ResearchKind,
    resources::{note_resource_owner_change, reconcile_luxury_amenities, settle_luxury_amenities},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    yields::Yields,
};

#[test]
fn ordinary_income_skips_stock_barbarian_research_and_civics() {
    let stock_rules = Ruleset::stock();
    let mut game = new_game(
        &stock_rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: true,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = crate::npc::barbarian(&game).unwrap();
    let projects = [
        (ResearchKind::Technology, "pottery"),
        (ResearchKind::Civic, "code_of_laws"),
    ];
    let player = game.players.get_mut(actor).unwrap();
    for (kind, key) in projects {
        let track = kind.track_mut(player);
        track.selected = Some(key.into());
        track.overflow = 100.into();
        track.investments.insert(key.into(), 100);
    }

    let mut authored_rules = stock_rules.clone();
    authored_rules.id = "authored_research".into();
    for (rules, settles_research) in [(&stock_rules, false), (&authored_rules, true)] {
        let mut game = game.clone();
        settle_owner_economy(rules, &mut game, actor, &mut Vec::new(), None);
        let player = game.players.get(actor).unwrap();
        for (kind, key) in projects {
            let track = kind.track(player);
            assert_eq!(track.selected.as_deref(), Some(key));
            assert_eq!(track.overflow, if settles_research { 0 } else { 100 });
            assert_eq!(track.invested(key) > 100, settles_research);
        }
    }
}

#[test]
fn stock_luxury_amenities_carry_through_income_and_refresh_before_city_production() {
    let mut rules = Ruleset::stock();
    rules.resources.get_mut("diamonds").unwrap().amenity_cities = 1;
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
    game.board = Board::new(
        12,
        12,
        false,
        Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        },
    );
    let owner = game.active_player;
    let [first, second] = [PlotId(27), PlotId(81)].map(|plot| {
        let territory = std::iter::once(plot).chain(game.board.neighbors(plot));
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            population: 1,
            loyalty: 100,
            housing_bonus: 10,
            territory: territory.collect(),
            ..Default::default()
        });
        game.board.get_mut(plot).unwrap().city = Some(city);
        for &tile in &game.cities.get(city).unwrap().territory {
            game.board.get_mut(tile).unwrap().owner = Some(owner);
        }
        game.players.get_mut(owner).unwrap().cities.push(city);
        city
    });
    game.cities.get_mut(first).unwrap().amenities_bonus = 1;
    let city = game.cities.get_mut(second).unwrap();
    city.modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::FlatYields(Yields {
            gold: 500,
            production: 500,
            ..Yields::ZERO
        }),
    });
    let production = Production::Unit("warrior".into());
    for city in [first, second] {
        production::select(&rules, &mut game, city, production.clone()).unwrap();
    }
    let player = game.players.get_mut(owner).unwrap();
    player.gold.set_cents(10_000);
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    player.resources.insert("diamonds".into(), 2);
    note_resource_owner_change(&mut game, owner);
    assert!(reconcile_luxury_amenities(&rules, &mut game));
    assert_eq!(query::luxury_amenities(&rules, &game, second), 1);

    // A local Amenity change affects Happiness immediately and the recipients at the next refresh.
    game.cities.get_mut(first).unwrap().amenities_bonus = -1;
    assert_eq!(query::luxury_amenities(&rules, &game, first), 0);
    assert_eq!(query::luxury_amenities(&rules, &game, second), 1);
    let sealed = serde_json::to_string(&game).unwrap();
    let mut game = serde_json::from_str(&sealed).unwrap();
    assert_eq!(query::luxury_amenities(&rules, &game, second), 1);
    let expected_science = query::player_recurring_science(&rules, &game, owner);
    let opening_gold: i32 = [first, second]
        .into_iter()
        .map(|city| query::city_yields(&rules, &game, city).gold)
        .sum();
    let opening_maintenance = query::owner_gold_maintenance(&rules, &game, owner);
    let production_gold = game.players.get(owner).unwrap().gold.cents();
    let mut refreshed = game.clone();
    assert!(settle_luxury_amenities(&rules, &mut refreshed, owner));
    let city_yields = query::city_yields(&rules, &refreshed, second);
    let refreshed_production =
        query::production_yield(&rules, &refreshed, second, city_yields.production);
    let opening_production = query::city_yields(&rules, &game, second).production;
    assert!(opening_production > refreshed_production);

    settle_owner_economy(&rules, &mut game, owner, &mut Vec::new(), None);

    assert_eq!(query::luxury_amenities(&rules, &game, first), 1);
    assert_eq!(query::luxury_amenities(&rules, &game, second), 0);
    let player = game.players.get(owner).unwrap();
    assert_eq!(player.research.invested("pottery"), expected_science);
    assert_eq!(
        player.gold.cents(),
        production_gold + opening_gold - opening_maintenance
    );
    let city = game.cities.get(second).unwrap();
    assert_eq!(
        city.production_bank.invested(&production),
        refreshed_production
    );
    assert_eq!(
        city.food.raw_q8(),
        FoodBank::from_hundredths(city_yields.food - 200).raw_q8() * 218 / 256
    );
}
