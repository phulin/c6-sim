use c6_sim::model::DistrictKind;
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
    fixture_with_campus_center(Hex { q: 1, r: 5 })
}

fn fixture_with_campus_center(center: Hex) -> (Ruleset, Game, CityId, CityId, PlotId, PlotId) {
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
    let campus_city = city(&mut game, CAMPUS_OWNER, center);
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
    add_district(game, city, plot, DistrictKind::CityCenter);
    city
}

fn claim(game: &mut Game, city: CityId, hex: Hex) -> PlotId {
    let plot = game.board.id_at(hex).unwrap();
    let city = game.cities.get_mut(city).unwrap();
    city.territory.insert(plot);
    game.board.get_mut(plot).unwrap().owner = Some(city.owner);
    plot
}

fn add_district(game: &mut Game, city: CityId, plot: PlotId, kind: DistrictKind) -> DistrictId {
    let id = game.districts.insert(District {
        city,
        plot,
        kind,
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
    let campus_id = add_district(&mut game, campus_city, campus, DistrictKind::Campus);
    let other = game.board.id_at(Hex { q: 7, r: 4 }).unwrap();
    let encampment = claim(&mut game, campus_city, Hex { q: 4, r: 4 });
    let campus_science =
        |game: &Game| query::district_adjacency(&rules, game, campus, DistrictKind::Campus).science;
    let city_science = |game: &Game| query::city_yields(&rules, game, campus_city).science;
    let baseline_income = city_science(&game);
    assert_eq!(campus_science(&game), 0);

    let order = Production::District {
        kind: DistrictKind::GovernmentPlaza,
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
        query::district_adjacency(&rules, &game, other, DistrictKind::Campus).science,
        0
    );
    assert_eq!(
        query::district_adjacency(&rules, &game, encampment, DistrictKind::Encampment),
        Yields::ZERO
    );

    add_district(&mut game, campus_city, encampment, DistrictKind::Encampment);
    assert_eq!(campus_science(&game), 100);

    let player = game.players.get_mut(CAMPUS_OWNER).unwrap();
    player.civics.insert("recorded_history".into());
    player.policies.insert("natural_philosophy".into());
    assert_eq!(campus_science(&game), 200);
    assert_eq!(city_science(&game), baseline_income + 200);

    game.districts.get_mut(campus_id).unwrap().pillaged = true;
    assert_eq!(city_science(&game), baseline_income);
    game.districts.get_mut(campus_id).unwrap().pillaged = false;
    game.districts.get_mut(plaza_id).unwrap().pillaged = true;
    assert_eq!(campus_science(&game), 0);
    assert_eq!(city_science(&game), baseline_income);

    let repair = Production::Repair(RepairTarget::District(plaza_id));
    production::select(&rules, &mut game, plaza_city, repair.clone()).unwrap();
    finish(&rules, &mut game, plaza_city, &repair);
    assert_eq!(campus_science(&game), 200);

    engine::transfer_city(&rules, &mut game, plaza_city, CAMPUS_OWNER).unwrap();
    assert_eq!(game.board.get(plaza).unwrap().district, None);
    assert_eq!(campus_science(&game), 0);
}

#[test]
fn ordinary_stock_adjacency_counts_operating_districts_from_the_same_owner() {
    let (rules, mut game, campus_city, neighbor_city, campus, neighbor) =
        fixture_with_campus_center(Hex { q: 2, r: 5 });
    let campus_science =
        |game: &Game| query::district_adjacency(&rules, game, campus, DistrictKind::Campus).science;
    let starting_science = |game: &Game| {
        query::starting_district_adjacency(&rules, game, campus, DistrictKind::Campus.as_str())
            .science
    };
    let check_science = |game: &Game, expected| {
        assert_eq!(campus_science(game), expected);
        assert_eq!(starting_science(game), expected);
    };
    check_science(&game, 0);

    let source = add_district(
        &mut game,
        neighbor_city,
        neighbor,
        DistrictKind::CommercialHub,
    );
    check_science(&game, 0);
    let mut authored = rules.clone();
    authored.id = "authored-adjacency".into();
    assert_eq!(
        query::district_adjacency(&authored, &game, campus, DistrictKind::Campus).science,
        100
    );

    game.districts.get_mut(source).unwrap().kind = DistrictKind::GovernmentPlaza;
    check_science(&game, 100);
    game.districts.get_mut(source).unwrap().kind = DistrictKind::CommercialHub;
    engine::transfer_city(&rules, &mut game, neighbor_city, CAMPUS_OWNER).unwrap();
    check_science(&game, 100);

    let campus_id = add_district(&mut game, campus_city, campus, DistrictKind::Campus);
    check_science(&game, 100);
    game.districts.get_mut(source).unwrap().construction = ConstructionStatus::Placed;
    check_science(&game, 0);
    game.districts.get_mut(source).unwrap().construction = ConstructionStatus::Complete;
    game.districts.get_mut(source).unwrap().pillaged = true;
    check_science(&game, 0);
    game.districts.get_mut(source).unwrap().pillaged = false;
    check_science(&game, 100);
    game.districts.get_mut(campus_id).unwrap().pillaged = true;
    check_science(&game, 0);
}

#[test]
fn stock_industrial_zone_counts_typed_infrastructure_across_borders() {
    let (rules, mut game, city, neighbor_city, industry, neighbor) =
        fixture_with_campus_center(Hex { q: 2, r: 5 });
    add_district(&mut game, city, industry, DistrictKind::IndustrialZone);
    let production = |game: &Game| {
        query::district_adjacency(&rules, game, industry, DistrictKind::IndustrialZone).production
    };
    let source = add_district(&mut game, neighbor_city, neighbor, DistrictKind::Aqueduct);
    for kind in [
        DistrictKind::Aqueduct,
        DistrictKind::Bath,
        DistrictKind::Dam,
        DistrictKind::Canal,
    ] {
        game.districts.get_mut(source).unwrap().kind = kind.into();
        assert_eq!(production(&game), 200, "{kind}");
    }
    game.districts.get_mut(source).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(production(&game), 0);
    game.districts.get_mut(source).unwrap().construction = ConstructionStatus::Complete;
    game.districts.get_mut(source).unwrap().pillaged = true;
    assert_eq!(production(&game), 0);
}

#[test]
fn stock_hansa_counts_exact_infrastructure_and_revealed_resources_across_borders() {
    let (rules, mut game, city, neighbor_city, industry, neighbor) =
        fixture_with_campus_center(Hex { q: 2, r: 5 });
    let player = game.players.get_mut(CAMPUS_OWNER).unwrap();
    player.civilization = "germany".into();
    player.leader = "frederick_barbarossa".into();
    add_district(&mut game, city, industry, DistrictKind::Hansa);
    let production = |game: &Game| {
        query::district_adjacency(&rules, game, industry, DistrictKind::Hansa).production
    };

    let source = add_district(
        &mut game,
        neighbor_city,
        neighbor,
        DistrictKind::CommercialHub,
    );
    for (kind, expected) in [
        (DistrictKind::Aqueduct, 200),
        (DistrictKind::Bath, 0),
        (DistrictKind::Dam, 200),
        (DistrictKind::Canal, 200),
        (DistrictKind::Suguba, 0),
        (DistrictKind::GovernmentPlaza, 100),
        (DistrictKind::CommercialHub, 200),
    ] {
        game.districts.get_mut(source).unwrap().kind = kind.into();
        assert_eq!(production(&game), expected, "{kind}");
    }
    game.districts.get_mut(source).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(production(&game), 0);
    game.districts.get_mut(source).unwrap().construction = ConstructionStatus::Complete;
    game.districts.get_mut(source).unwrap().pillaged = true;
    assert_eq!(production(&game), 0);

    let encampment = claim(&mut game, city, Hex { q: 4, r: 4 });
    add_district(&mut game, city, encampment, DistrictKind::Encampment);
    assert_eq!(production(&game), 100);
    let resource = game.board.id_at(Hex { q: 3, r: 4 }).unwrap();
    let tile = game.board.get_mut(resource).unwrap();
    tile.resource = Some("stone".into());
    assert_eq!(production(&game), 200);
    let tile = game.board.get_mut(resource).unwrap();
    tile.improvement = Some(Improvement {
        kind: "quarry".into(),
        pillaged: false,
    });
    assert_eq!(production(&game), 200);
    let tile = game.board.get_mut(resource).unwrap();
    tile.resource = Some("iron".into());
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: true,
    });
    assert_eq!(production(&game), 100);
    game.players
        .get_mut(CAMPUS_OWNER)
        .unwrap()
        .technologies
        .insert("bronze_working".into());
    assert_eq!(production(&game), 200);
}

#[test]
fn stock_major_district_adjacency_counts_owned_completed_districts_even_if_pillaged() {
    let (rules, mut game, city, neighbor_city, receiver, neighbor) =
        fixture_with_campus_center(Hex { q: 2, r: 5 });
    add_district(
        &mut game,
        neighbor_city,
        neighbor,
        DistrictKind::CommercialHub,
    );
    let encampment = claim(&mut game, city, Hex { q: 4, r: 4 });
    let encampment = add_district(&mut game, city, encampment, DistrictKind::Encampment);
    let target = add_district(&mut game, city, receiver, DistrictKind::Campus);

    for (civilization, leader, kind, expected) in [
        (
            "japan",
            "hojo_tokimune",
            DistrictKind::Campus,
            Yields {
                science: 100,
                ..Yields::ZERO
            },
        ),
        (
            "poland",
            "jadwiga",
            DistrictKind::HolySite,
            Yields {
                faith: 100,
                ..Yields::ZERO
            },
        ),
    ] {
        let player = game.players.get_mut(CAMPUS_OWNER).unwrap();
        player.civilization = civilization.into();
        player.leader = leader.into();
        game.districts.get_mut(target).unwrap().kind = kind.into();
        for (construction, pillaged, count) in [
            (ConstructionStatus::Placed, false, 1),
            (ConstructionStatus::Complete, true, 2),
            (ConstructionStatus::Complete, false, 2),
        ] {
            let district = game.districts.get_mut(encampment).unwrap();
            district.construction = construction;
            district.pillaged = pillaged;
            assert_eq!(
                query::district_adjacency(&rules, &game, receiver, kind),
                expected.scale_percent(100 * count),
                "{civilization}: {construction:?}, pillaged = {pillaged}"
            );
        }
    }
}

#[test]
fn seowon_and_observatory_keep_their_own_adjacency_formulas() {
    let (rules, mut game, campus_city, plaza_city, campus, plaza) = fixture();
    let campus_id = add_district(&mut game, campus_city, campus, DistrictKind::Seowon);
    let plaza_id = add_district(&mut game, plaza_city, plaza, DistrictKind::GovernmentPlaza);
    let mountain = game.board.id_at(Hex { q: 3, r: 4 }).unwrap();
    let plantation = game.board.id_at(Hex { q: 4, r: 4 }).unwrap();
    game.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
    game.board.get_mut(plantation).unwrap().improvement = Some(Improvement {
        kind: "plantation".into(),
        pillaged: false,
    });
    for (civilization, leader, kind, with_plaza, without_bonus) in [
        ("korea", "seondeok", DistrictKind::Seowon, 400, 300),
        ("maya", "lady_six_sky", DistrictKind::Observatory, 350, 250),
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
    let industry_id = add_district(&mut game, campus_city, industry, DistrictKind::Hansa);
    let plaza_id = add_district(&mut game, plaza_city, plaza, DistrictKind::GovernmentPlaza);
    let quarry = game.board.id_at(Hex { q: 3, r: 4 }).unwrap();
    let tile = game.board.get_mut(quarry).unwrap();
    tile.resource = Some("stone".into());
    tile.improvement = Some(Improvement {
        kind: "quarry".into(),
        pillaged: false,
    });
    for (civilization, leader, kind, without_bonus) in [
        ("germany", "frederick_barbarossa", DistrictKind::Hansa, 100),
        ("gaul", "ambiorix", DistrictKind::Oppidum, 200),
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
    let stock = &rules.districts[DistrictKind::GovernmentPlaza];
    let mut encoded = serde_json::to_value(stock).unwrap();
    assert_eq!(encoded["adjacency_contribution_percent"], 100);
    encoded
        .as_object_mut()
        .unwrap()
        .remove("adjacency_contribution_percent");
    let legacy: DistrictDef = serde_json::from_value(encoded).unwrap();
    assert_eq!(legacy.adjacency_contribution_percent, 0);
    rules
        .districts
        .insert(DistrictKind::GovernmentPlaza, legacy);
    let source = add_district(&mut game, plaza_city, plaza, DistrictKind::GovernmentPlaza);
    assert_eq!(
        query::district_adjacency(&rules, &game, campus, DistrictKind::Campus).science,
        0
    );

    let mut custom = rules.districts[DistrictKind::EntertainmentComplex].clone();
    custom.adjacency_contribution_percent = 200;
    rules.districts.insert(DistrictKind::Aerodrome, custom);
    game.districts.get_mut(source).unwrap().kind = DistrictKind::Aerodrome;
    assert_eq!(
        query::district_adjacency(&rules, &game, campus, DistrictKind::Campus).science,
        200
    );
}
