use c6_sim::{
    engine,
    hex::{Board, Hex},
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{City, District, Game, Improvement, Plot, Production, Terrain},
    production::{self, ConstructionStatus},
    query,
    rules::{DistrictDef, Ruleset},
    setup::{GameConfig, new_game},
    tactics::RepairTarget,
    yields::Yields,
};

const CAMPUS_OWNER: PlayerId = PlayerId(0);
const PLAZA_OWNER: PlayerId = PlayerId(1);

fn fixture() -> (Ruleset, Game, CityId, CityId, PlotId, PlotId) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.board = Board::new(12, 12, false, Plot::default());
    game.systems.geography = Default::default();
    let player = game.players.get_mut(CAMPUS_OWNER).unwrap();
    player.civilization = "rome".into();
    player.leader = "trajan".into();
    player.technologies.insert("writing".into());
    game.players
        .get_mut(PLAZA_OWNER)
        .unwrap()
        .civics
        .insert("state_workforce".into());
    let campus_city = city(&mut game, CAMPUS_OWNER, Hex { q: 1, r: 5 });
    let plaza_city = city(&mut game, PLAZA_OWNER, Hex { q: 7, r: 5 });
    let campus = claim(&mut game, campus_city, Hex { q: 3, r: 5 });
    let plaza = claim(&mut game, plaza_city, Hex { q: 4, r: 5 });
    (rules, game, campus_city, plaza_city, campus, plaza)
}

fn city(game: &mut Game, owner: PlayerId, hex: Hex) -> CityId {
    let plot = game.board.id_at(hex).unwrap();
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        hp: 200,
        loyalty: 100,
        population: 1,
        amenities_bonus: 1,
        ..Default::default()
    });
    claim(game, city, hex);
    game.players.get_mut(owner).unwrap().cities.push(city);
    game.board.get_mut(plot).unwrap().city = Some(city);
    add_district(game, city, plot, "city_center");
    city
}

fn claim(game: &mut Game, city: CityId, hex: Hex) -> PlotId {
    let plot = game.board.id_at(hex).unwrap();
    let city = game.cities.get_mut(city).unwrap();
    city.territory.insert(plot);
    game.board.get_mut(plot).unwrap().owner = Some(city.owner);
    plot
}

fn add_district(game: &mut Game, city: CityId, plot: PlotId, kind: &str) -> DistrictId {
    let id = game.districts.insert(District {
        city,
        plot,
        kind: kind.into(),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    game.board.get_mut(plot).unwrap().district = Some(id);
    id
}

fn finish(rules: &Ruleset, game: &mut Game, city: CityId, order: &Production) {
    let cost = query::production_cost_in_city(rules, game, city, order).unwrap();
    production::add(rules, game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        rules,
        game,
        city,
        &mut Vec::new()
    ));
}

#[test]
fn live_plaza_contributes_across_city_and_empire_borders_and_scales_city_income() {
    let (rules, mut game, campus_city, plaza_city, campus, plaza) = fixture();
    let campus_id = add_district(&mut game, campus_city, campus, "campus");
    let other = game.board.id_at(Hex { q: 7, r: 4 }).unwrap();
    let encampment = claim(&mut game, campus_city, Hex { q: 4, r: 4 });
    let campus_science =
        |game: &Game| query::district_adjacency(&rules, game, campus, "campus").science;
    let city_science = |game: &Game| query::city_yields(&rules, game, campus_city).science;
    let baseline_income = city_science(&game);
    assert_eq!(campus_science(&game), 0);

    let order = Production::District {
        kind: "government_plaza".into(),
        plot: plaza,
        layout: Default::default(),
    };
    production::select(&rules, &mut game, plaza_city, order.clone()).unwrap();
    let plaza_id = game.board.get(plaza).unwrap().district.unwrap();
    assert_eq!(
        game.districts.get(plaza_id).unwrap().construction,
        ConstructionStatus::Placed
    );
    assert_eq!(campus_science(&game), 0);
    assert_eq!(city_science(&game), baseline_income);

    finish(&rules, &mut game, plaza_city, &order);
    assert_eq!(campus_science(&game), 100);
    assert_eq!(city_science(&game), baseline_income + 100);
    assert_eq!(
        query::district_adjacency(&rules, &game, other, "campus").science,
        0
    );
    assert_eq!(
        query::district_adjacency(&rules, &game, encampment, "encampment"),
        Yields::ZERO
    );

    add_district(&mut game, campus_city, encampment, "encampment");
    assert_eq!(campus_science(&game), 200);

    let player = game.players.get_mut(CAMPUS_OWNER).unwrap();
    player.civics.insert("recorded_history".into());
    player.policies.insert("natural_philosophy".into());
    assert_eq!(campus_science(&game), 400);
    assert_eq!(city_science(&game), baseline_income + 400);

    game.districts.get_mut(campus_id).unwrap().pillaged = true;
    assert_eq!(city_science(&game), baseline_income);
    game.districts.get_mut(campus_id).unwrap().pillaged = false;
    game.districts.get_mut(plaza_id).unwrap().pillaged = true;
    assert_eq!(campus_science(&game), 0);
    assert_eq!(city_science(&game), baseline_income);

    let repair = Production::Repair(RepairTarget::District(plaza_id));
    production::select(&rules, &mut game, plaza_city, repair.clone()).unwrap();
    finish(&rules, &mut game, plaza_city, &repair);
    assert_eq!(campus_science(&game), 400);

    engine::transfer_city(&rules, &mut game, plaza_city, CAMPUS_OWNER).unwrap();
    assert_eq!(game.board.get(plaza).unwrap().district, None);
    assert_eq!(campus_science(&game), 0);
}

#[test]
fn seowon_and_observatory_keep_their_own_adjacency_formulas() {
    let (rules, mut game, campus_city, plaza_city, campus, plaza) = fixture();
    let campus_id = add_district(&mut game, campus_city, campus, "seowon");
    let plaza_id = add_district(&mut game, plaza_city, plaza, "government_plaza");
    let mountain = game.board.id_at(Hex { q: 3, r: 4 }).unwrap();
    let plantation = game.board.id_at(Hex { q: 4, r: 4 }).unwrap();
    game.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
    game.board.get_mut(plantation).unwrap().improvement = Some(Improvement {
        kind: "plantation".into(),
        pillaged: false,
    });
    for (civilization, leader, kind, with_plaza, without_bonus) in [
        ("korea", "seondeok", "seowon", 400, 300),
        ("maya", "lady_six_sky", "observatory", 350, 250),
    ] {
        let player = game.players.get_mut(CAMPUS_OWNER).unwrap();
        player.civilization = civilization.into();
        player.leader = leader.into();
        game.districts.get_mut(campus_id).unwrap().kind = kind.into();
        game.districts.get_mut(plaza_id).unwrap().pillaged = false;
        assert_eq!(
            query::district_adjacency(&rules, &game, campus, kind).science,
            with_plaza
        );
        game.districts.get_mut(plaza_id).unwrap().pillaged = true;
        assert_eq!(
            query::district_adjacency(&rules, &game, campus, kind).science,
            without_bonus
        );
    }
}

#[test]
fn hansa_and_oppidum_keep_their_own_adjacency_formulas() {
    let (rules, mut game, campus_city, plaza_city, industry, plaza) = fixture();
    let industry_id = add_district(&mut game, campus_city, industry, "hansa");
    let plaza_id = add_district(&mut game, plaza_city, plaza, "government_plaza");
    let quarry = game.board.id_at(Hex { q: 3, r: 4 }).unwrap();
    let tile = game.board.get_mut(quarry).unwrap();
    tile.resource = Some("stone".into());
    tile.improvement = Some(Improvement {
        kind: "quarry".into(),
        pillaged: false,
    });
    for (civilization, leader, kind, without_bonus) in [
        ("germany", "frederick_barbarossa", "hansa", 150),
        ("gaul", "ambiorix", "oppidum", 200),
    ] {
        let player = game.players.get_mut(CAMPUS_OWNER).unwrap();
        player.civilization = civilization.into();
        player.leader = leader.into();
        game.districts.get_mut(industry_id).unwrap().kind = kind.into();
        game.districts.get_mut(plaza_id).unwrap().pillaged = false;
        assert_eq!(
            query::district_adjacency(&rules, &game, industry, kind).production,
            without_bonus + 100
        );
        game.districts.get_mut(plaza_id).unwrap().pillaged = true;
        assert_eq!(
            query::district_adjacency(&rules, &game, industry, kind).production,
            without_bonus
        );
    }
}

#[test]
fn the_operating_source_definition_owns_the_contribution() {
    let (mut rules, mut game, _, plaza_city, campus, plaza) = fixture();
    let stock = &rules.districts["government_plaza"];
    let mut encoded = serde_json::to_value(stock).unwrap();
    assert_eq!(encoded["adjacency_contribution_percent"], 100);
    encoded
        .as_object_mut()
        .unwrap()
        .remove("adjacency_contribution_percent");
    let legacy: DistrictDef = serde_json::from_value(encoded).unwrap();
    assert_eq!(legacy.adjacency_contribution_percent, 0);
    rules.districts.insert("government_plaza".into(), legacy);
    let source = add_district(&mut game, plaza_city, plaza, "government_plaza");
    assert_eq!(
        query::district_adjacency(&rules, &game, campus, "campus").science,
        0
    );

    let mut custom = rules.districts["entertainment_complex"].clone();
    custom.adjacency_contribution_percent = 200;
    rules.districts.insert("custom_source".into(), custom);
    game.districts.get_mut(source).unwrap().kind = "custom_source".into();
    assert_eq!(
        query::district_adjacency(&rules, &game, campus, "campus").science,
        200
    );
}
