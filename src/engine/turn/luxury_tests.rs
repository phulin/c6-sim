use super::settle_owner_economy;
use crate::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use crate::{
    research::ResearchKind,
    rules::Ruleset,
    setup::{GameConfig, new_game},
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
        (
            ResearchKind::Technology,
            &ResearchKey::Technology(TechnologyId::Pottery),
        ),
        (
            ResearchKind::Civic,
            &ResearchKey::Civic(CivicId::CodeOfLaws),
        ),
    ];
    let player = game.players.get_mut(actor).unwrap();
    for (kind, key) in projects {
        let track = kind.track_mut(player);
        track.selected = Some(*key);
        track.overflow = 100.into();
        track.investments.insert(*key, 100);
    }

    settle_owner_economy(&stock_rules, &mut game, actor, &mut Vec::new(), None);
    let player = game.players.get(actor).unwrap();
    for (kind, key) in projects {
        let track = kind.track(player);
        assert_eq!(track.selected.as_ref(), Some(key));
        assert_eq!(track.overflow, 100);
        assert_eq!(track.invested(key), 100);
    }
}

#[test]
fn local_growth_preserves_the_next_city_opening_yields() {
    use super::{OwnerIncome, settle_cities};
    use crate::{
        city_economy::FoodBank,
        ids::{PlayerId, PlotId},
        model::{City, District, DistrictKind, Plot, Production, Terrain, UnitKind},
        production,
    };

    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = PlayerId(0);
    game.board.plots.fill(Plot {
        terrain: Terrain::Plains,
        ..Default::default()
    });
    let [first, second] = [PlotId(45), PlotId(100)].map(|plot| {
        let city = game.cities.insert(City {
            owner: actor,
            founder: actor,
            plot,
            population: 1,
            loyalty: 100,
            territory: [plot].into(),
            ..Default::default()
        });
        let center = game.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(center);
        game.players.get_mut(actor).unwrap().cities.push(city);
        let tile = game.board.get_mut(plot).unwrap();
        tile.city = Some(city);
        tile.district = Some(center);
        tile.owner = Some(actor);
        city
    });
    let growth = crate::city_economy::growth_threshold_for_game(&game, 1);
    game.cities.get_mut(first).unwrap().food = FoodBank::from_hundredths(growth * 100 + 200);
    let order = Production::Unit(UnitKind::Warrior.into());
    production::select(&rules, &mut game, second, order).unwrap();
    crate::resources::settle_luxury_amenities(&rules, &mut game, actor);

    let mut expected = game.clone();
    let mut expected_events = Vec::new();
    let mut broad = OwnerIncome::read(&rules, &expected, actor, None).cities;
    broad.keep_other_cities = false;
    settle_cities(
        &rules,
        &mut expected,
        actor,
        &mut expected_events,
        &mut broad,
    );
    assert!(broad.opening_city(1, second).is_none());

    let mut events = Vec::new();
    let mut scoped = OwnerIncome::read(&rules, &game, actor, None).cities;
    settle_cities(&rules, &mut game, actor, &mut events, &mut scoped);
    assert_eq!(game.cities.get(first).unwrap().population, 2);
    assert!(production::progress(&game, second) > 0);
    assert!(scoped.opening_city(0, first).is_none());
    assert!(scoped.opening_city(1, second).is_some());
    assert_eq!(events, expected_events);
    assert_eq!(
        serde_json::to_vec(&game).unwrap(),
        serde_json::to_vec(&expected).unwrap()
    );
}
