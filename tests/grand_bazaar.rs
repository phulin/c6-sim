//! Independent public-rule regressions; these do not establish native Civ VI parity.
use c6_sim::model::DistrictKind;
use c6_sim::{
    Command, GameConfig, Simulator, city_economy,
    civilization::CivilizationSelection,
    culture,
    diplomacy::{Terms, Treaty},
    engine::{Currency, complete_city_production, transfer_city},
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{District, Improvement, Plot, Production, Terrain},
    production::{self, ConstructionStatus},
    query,
    rules::Ruleset,
    setup::new_game_with_roster,
    unit_economy,
};
use std::sync::Arc;

fn fixture() -> (Simulator, PlayerId, CityId, DistrictId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game_with_roster(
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
        &["ottoman", "america"].map(|key| CivilizationSelection {
            civilization: key.into(),
            leader: rules.civilizations[key].default_leader.clone(),
        }),
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, found).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    sim.game.board.cliff_edges.clear();
    for (_, player) in sim.game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for tile in &mut sim.game.board.plots {
        tile.resource = None;
    }
    let site = site(&mut sim, city, None, None, Terrain::Grassland);
    let district = sim.game.districts.insert(District {
        city,
        plot: site,
        kind: DistrictKind::CommercialHub,
        construction: ConstructionStatus::Complete,
        buildings: ["market".into()].into(),
        ..Default::default()
    });
    sim.game.board.get_mut(site).unwrap().district = Some(district);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    let p = sim.game.players.get_mut(actor).unwrap();
    p.technologies.insert("banking".into());
    p.gold.set_cents(1_000_000);
    (sim, actor, city, district)
}

fn site(
    sim: &mut Simulator,
    city: CityId,
    resource: Option<&str>,
    improvement: Option<&str>,
    terrain: Terrain,
) -> PlotId {
    let owner = sim.game.cities.get(city).unwrap().owner;
    let plot = sim
        .game
        .board
        .ids()
        .find(|p| {
            let t = sim.game.board.get(*p).unwrap();
            t.city.is_none() && t.district.is_none() && t.owner.is_none()
        })
        .unwrap();
    let river = sim.game.board.get(plot).unwrap().river;
    *sim.game.board.get_mut(plot).unwrap() = Plot {
        river,
        owner: Some(owner),
        terrain,
        resource: resource.map(Into::into),
        improvement: improvement.map(|kind| Improvement {
            kind: kind.into(),
            pillaged: false,
        }),
        ..Default::default()
    };
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(plot);
    if let Some(tech) = resource.and_then(|key| sim.rules.resources[key].reveal_technology.clone())
    {
        sim.game
            .players
            .get_mut(owner)
            .unwrap()
            .technologies
            .insert(tech);
    }
    plot
}

fn buy(sim: &mut Simulator, actor: PlayerId, city: CityId) {
    let command = Command::Purchase {
        city,
        item: Production::Building("grand_bazaar".into()),
        currency: Currency::Gold,
    };
    assert!(sim.validate(actor, &command).is_ok());
    sim.execute(actor, command).unwrap();
}

#[test]
fn purchased_bazaar_inherits_bank_economy_and_accumulates_one_per_local_type() {
    let (mut sim, actor, city, district) = fixture();
    site(
        &mut sim,
        city,
        Some("iron"),
        Some("mine"),
        Terrain::Grassland,
    );
    site(
        &mut sim,
        city,
        Some("iron"),
        Some("mine"),
        Terrain::Grassland,
    );
    site(
        &mut sim,
        city,
        Some("horses"),
        Some("pasture"),
        Terrain::Grassland,
    );
    let before_gold = query::city_yields(&sim.rules, &sim.game, city).gold;
    let before_gp = culture::city_great_people_points(&sim.rules, &sim.game, city);
    let slots = city_economy::specialist_slots(&sim.rules, &sim.game, district);
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)["iron"],
        4
    );
    buy(&mut sim, actor, city);
    let def = &sim.rules.buildings["grand_bazaar"];
    assert_eq!(
        (def.cost, def.gold_cost, def.yields.gold),
        (22_000, 88_000, 500)
    );
    assert_eq!(
        query::city_yields(&sim.rules, &sim.game, city).gold,
        before_gold + 500
    );
    assert_eq!(def.prerequisite_building.as_deref(), Some("market"));
    assert_eq!(def.district, DistrictKind::CommercialHub);
    assert_eq!(
        city_economy::specialist_slots(&sim.rules, &sim.game, district),
        slots + 1
    );
    assert_eq!(
        culture::city_great_people_points(&sim.rules, &sim.game, city)[&culture::Class::Merchant],
        before_gp[&culture::Class::Merchant] + 100
    );
    let income = unit_economy::resource_income(&sim.rules, &sim.game, actor);
    assert_eq!(income["iron"], 5);
    assert_eq!(income["horses"], 3);
    unit_economy::settle_resources(&sim.rules, &mut sim.game, actor);
    assert_eq!(sim.game.players.get(actor).unwrap().resources["iron"], 5);
    assert_eq!(sim.game.players.get(actor).unwrap().resources["horses"], 3);
}

#[test]
fn connection_revelation_terrain_coverage_and_stock_cap_are_shared() {
    let (mut sim, actor, city, _) = fixture();
    let iron = site(
        &mut sim,
        city,
        Some("iron"),
        Some("mine"),
        Terrain::Grassland,
    );
    site(
        &mut sim,
        city,
        Some("oil"),
        Some("oil_well"),
        Terrain::Coast,
    ); // wrong water variant
    let offshore = site(
        &mut sim,
        city,
        Some("oil"),
        Some("offshore_oil_rig"),
        Terrain::Coast,
    );
    site(
        &mut sim,
        city,
        Some("horses"),
        Some("mine"),
        Terrain::Grassland,
    ); // wrong improvement
    let coal = site(
        &mut sim,
        city,
        Some("coal"),
        Some("mine"),
        Terrain::Grassland,
    );
    sim.game
        .board
        .get_mut(coal)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    buy(&mut sim, actor, city);
    let tech = sim.rules.resources["iron"]
        .reveal_technology
        .clone()
        .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove(&tech);
    let income = unit_economy::resource_income(&sim.rules, &sim.game, actor);
    assert!(!income.contains_key("iron"));
    assert!(!income.contains_key("horses"));
    assert!(!income.contains_key("coal"));
    assert_eq!(income["oil"], 4);
    sim.game
        .board
        .get_mut(offshore)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert!(!unit_economy::resource_income(&sim.rules, &sim.game, actor).contains_key("oil"));
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(tech);
    sim.game.board.get_mut(iron).unwrap().improvement = None;
    assert!(!unit_economy::resource_income(&sim.rules, &sim.game, actor).contains_key("iron"));
    // City centers connect covered deposits through the existing physical-source rule.
    let center = sim.game.cities.get(city).unwrap().plot;
    sim.game.board.get_mut(center).unwrap().resource = Some("iron".into());
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)["iron"],
        3
    );
    let cap = c6_sim::ordinary_content::resource_stockpile_capacity(&sim.rules, &sim.game, actor);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("iron".into(), cap - 1);
    unit_economy::settle_resources(&sim.rules, &mut sim.game, actor);
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources["iron"],
        cap + 2
    );
}

#[test]
fn amenities_use_local_distinct_physical_luxuries_not_imports_or_grants() {
    let (mut sim, actor, city, district) = fixture();
    site(
        &mut sim,
        city,
        Some("silk"),
        Some("plantation"),
        Terrain::Grassland,
    );
    site(
        &mut sim,
        city,
        Some("silk"),
        Some("plantation"),
        Terrain::Grassland,
    );
    let salt = site(
        &mut sim,
        city,
        Some("salt"),
        Some("mine"),
        Terrain::Grassland,
    );
    let outside = site(
        &mut sim,
        city,
        Some("diamonds"),
        Some("mine"),
        Terrain::Grassland,
    );
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .remove(&outside);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("spices".into(), 1);
    let before = query::amenities(&sim.rules, &sim.game, city);
    buy(&mut sim, actor, city);
    assert_eq!(
        c6_sim::ordinary_content::ordinary_building_amenities(&sim.rules, &sim.game, city),
        2
    );
    assert_eq!(query::amenities(&sim.rules, &sim.game, city), before + 2);
    sim.game.systems.diplomacy.treaties.push(Treaty {
        agreement: 0,
        from: actor,
        to: PlayerId(1),
        until: sim.game.turn + 30,
        terms: Terms {
            luxuries: [("silk".into(), 2)].into(),
            ..Default::default()
        },
    });
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .resources
        .insert("wine".into(), 1);
    sim.game.systems.diplomacy.treaties.push(Treaty {
        agreement: 1,
        from: PlayerId(1),
        to: actor,
        until: sim.game.turn + 30,
        terms: Terms {
            luxuries: [("wine".into(), 1)].into(),
            ..Default::default()
        },
    });
    assert_eq!(
        c6_sim::ordinary_content::ordinary_building_amenities(&sim.rules, &sim.game, city),
        2
    );
    sim.game.board.get_mut(salt).unwrap().owner = Some(PlayerId(1));
    assert_eq!(
        c6_sim::ordinary_content::ordinary_building_amenities(&sim.rules, &sim.game, city),
        1
    );
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("grand_bazaar", true);
    assert_eq!(
        c6_sim::ordinary_content::ordinary_building_amenities(&sim.rules, &sim.game, city),
        0
    );
}

#[test]
fn operating_status_repair_capture_and_snapshot_rederive_both_bonuses() {
    let (mut sim, actor, city, district) = fixture();
    site(
        &mut sim,
        city,
        Some("iron"),
        Some("mine"),
        Terrain::Grassland,
    );
    site(
        &mut sim,
        city,
        Some("silk"),
        Some("plantation"),
        Terrain::Grassland,
    );
    buy(&mut sim, actor, city);
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)["iron"],
        2
    );
    assert_eq!(
        c6_sim::ordinary_content::ordinary_building_amenities(&sim.rules, &sim.game, city),
        0
    );
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Complete;
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)["iron"],
        2
    );
    sim.game.districts.get_mut(district).unwrap().pillaged = false;
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("grand_bazaar", true);
    let repair = Production::Repair(c6_sim::tactics::RepairTarget::Building {
        district,
        building: "grand_bazaar".into(),
    });
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: repair.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &repair).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)["iron"],
        3
    );
    assert_eq!(
        c6_sim::ordinary_content::ordinary_building_amenities(&sim.rules, &sim.game, city),
        1
    );
    transfer_city(&sim.rules, &mut sim.game, city, PlayerId(1)).unwrap();
    assert!(
        sim.game
            .districts
            .get(district)
            .unwrap()
            .buildings
            .is_unpillaged("bank")
    );
    assert!(
        !sim.game
            .districts
            .get(district)
            .unwrap()
            .buildings
            .is_installed("grand_bazaar")
    );
    let tech = sim.rules.resources["iron"]
        .reveal_technology
        .clone()
        .unwrap();
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .technologies
        .insert(tech);
    assert!(!unit_economy::resource_income(&sim.rules, &sim.game, actor).contains_key("iron"));
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, PlayerId(1))["iron"],
        2
    );
    assert_eq!(
        c6_sim::ordinary_content::ordinary_building_amenities(&sim.rules, &sim.game, city),
        0
    );
    let assert_bank_roles = |sim: &mut Simulator| {
        let district_state = sim.game.districts.get(district).unwrap();
        assert_eq!(district_state.construction, ConstructionStatus::Complete);
        assert!(district_state.buildings.is_unpillaged("bank"));
        assert!(!district_state.buildings.is_installed("grand_bazaar"));
        let gold = query::city_yields(&sim.rules, &sim.game, city).gold;
        let points = culture::city_great_people_points(&sim.rules, &sim.game, city)
            [&culture::Class::Merchant];
        let slots = city_economy::specialist_slots(&sim.rules, &sim.game, district);
        sim.game
            .districts
            .get_mut(district)
            .unwrap()
            .buildings
            .remove("bank");
        assert!(gold > query::city_yields(&sim.rules, &sim.game, city).gold);
        assert_eq!(
            points
                - culture::city_great_people_points(&sim.rules, &sim.game, city)
                    [&culture::Class::Merchant],
            100
        );
        assert_eq!(
            slots - city_economy::specialist_slots(&sim.rules, &sim.game, district),
            1
        );
        sim.game
            .districts
            .get_mut(district)
            .unwrap()
            .buildings
            .install("bank".into());
    };
    assert_bank_roles(&mut sim);
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
    assert_bank_roles(&mut restored);
    assert_eq!(
        unit_economy::resource_income(&restored.rules, &restored.game, PlayerId(1))["iron"],
        2
    );
    assert_eq!(
        query::amenities(&restored.rules, &restored.game, city),
        query::amenities(&sim.rules, &sim.game, city)
    );
}

#[test]
fn installed_effect_amounts_are_rules_driven_and_never_multiply_flat_income() {
    let (mut sim, actor, city, district) = fixture();
    site(
        &mut sim,
        city,
        Some("iron"),
        Some("mine"),
        Terrain::Grassland,
    );
    // A second city supplies coal but has no Bazaar of its own.
    let mut other = sim.game.cities.get(city).unwrap().clone();
    other.districts.clear();
    other.territory.clear();
    other.name = "Other".into();
    let other_city = sim.game.cities.insert(other);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .cities
        .push(other_city);
    site(
        &mut sim,
        other_city,
        Some("coal"),
        Some("mine"),
        Terrain::Grassland,
    );
    sim.game
        .systems
        .culture
        .people_effects
        .resource_income
        .insert(
            actor,
            [("iron".into(), 7), ("coal".into(), 6), ("horses".into(), 9)].into(),
        );
    let plot = sim.game.districts.get(district).unwrap().plot;
    let person = sim.game.systems.culture.people.len() as u32;
    sim.game.systems.culture.people.push(culture::Person {
        definition: "john_rockefeller".into(),
        owner: actor,
        charges: 1,
        location: culture::PersonLocation::OnMap {
            plot,
            movement: c6_sim::MovementPoints::from_whole(1),
            embarked: false,
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    let activate = culture::Command::Activate {
        person,
        target: culture::Target::City(city),
    };
    culture::validate(&sim.rules, &sim.game, actor, &activate).unwrap();
    culture::apply(&sim.rules, &mut sim.game, actor, activate);
    buy(&mut sim, actor, city);
    let income = unit_economy::resource_income(&sim.rules, &sim.game, actor);
    assert_eq!(income["iron"], 10); // 2 deposit + 1 Bazaar + 7 grant
    assert_eq!(income["coal"], 9); // other city's 3 deposit + 6 grant
    assert_eq!(income["horses"], 9); // no physical source
    assert_eq!(income["oil"], 3); // Rockefeller grants income before Oil is revealed
    let mut rules = (*sim.rules).clone();
    let effects = &mut rules.buildings.get_mut("grand_bazaar").unwrap().effects;
    effects.retain(|e| {
        !matches!(
            e,
            c6_sim::ordinary_content::BuildingEffect::StrategicAccumulationPerLocalType(_)
        )
    });
    effects.push(c6_sim::ordinary_content::BuildingEffect::StrategicAccumulationPerLocalType(4));
    assert_eq!(
        unit_economy::resource_income(&rules, &sim.game, actor)["iron"],
        13
    );
    // Pure queries neither consume resource income nor alter RNG/state.
    let before = serde_json::to_string(&sim.game).unwrap();
    for _ in 0..3 {
        unit_economy::resource_income(&rules, &sim.game, actor);
        query::amenities(&rules, &sim.game, city);
    }
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);
}
