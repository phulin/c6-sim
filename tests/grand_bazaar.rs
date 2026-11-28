//! Independent public-rule regressions; these do not establish native Civ VI parity.
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::membership::TechnologyId;
use c6_sim::{
    Command, GameConfig, Simulator, city_economy,
    civilization::CivilizationSelection,
    culture,
    diplomacy::{Terms, Treaty},
    engine::Currency,
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{District, Improvement, Plot, Production, Terrain},
    production::ConstructionStatus,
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
        &[CivilizationKind::Ottoman, CivilizationKind::America].map(|key| CivilizationSelection {
            civilization: key,
            leader: rules.civilizations[key].default_leader.unwrap(),
        }),
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    crate::founding::found_first_city(&mut sim, actor);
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
        buildings: [BuildingKind::Market].into(),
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
    p.technologies.insert(TechnologyId::Banking);
    p.gold.set_cents(1_000_000);
    (sim, actor, city, district)
}

fn site(
    sim: &mut Simulator,
    city: CityId,
    resource: Option<ResourceKind>,
    improvement: Option<ImprovementKind>,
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
        resource: resource,
        improvement: improvement.map(|kind| Improvement {
            kind,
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
        item: Production::Building(BuildingKind::GrandBazaar),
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
        Some(ResourceKind::Iron),
        Some(ImprovementKind::Mine),
        Terrain::Grassland,
    );
    site(
        &mut sim,
        city,
        Some(ResourceKind::Iron),
        Some(ImprovementKind::Mine),
        Terrain::Grassland,
    );
    site(
        &mut sim,
        city,
        Some(ResourceKind::Horses),
        Some(ImprovementKind::Pasture),
        Terrain::Grassland,
    );
    let before_gold = query::city_yields(&sim.rules, &sim.game, city).gold;
    let before_gp = culture::city_great_people_points(&sim.rules, &sim.game, city);
    let slots = city_economy::specialist_slots(&sim.rules, &sim.game, district);
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)[&ResourceKind::Iron],
        4
    );
    buy(&mut sim, actor, city);
    let def = &sim.rules.buildings[BuildingKind::GrandBazaar];
    assert_eq!(
        (def.cost, def.gold_cost, def.yields.gold),
        (22_000, 88_000, 500)
    );
    assert_eq!(
        query::city_yields(&sim.rules, &sim.game, city).gold,
        before_gold + 500
    );
    assert_eq!(def.prerequisite_building, Some(BuildingKind::Market));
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
    assert_eq!(income[&ResourceKind::Iron], 5);
    assert_eq!(income[&ResourceKind::Horses], 3);
    unit_economy::settle_resources(&sim.rules, &mut sim.game, actor);
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources[ResourceKind::Iron],
        5
    );
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources[ResourceKind::Horses],
        3
    );
}

#[test]
fn amenities_use_local_distinct_physical_luxuries_not_imports_or_grants() {
    let (mut sim, actor, city, district) = fixture();
    site(
        &mut sim,
        city,
        Some(ResourceKind::Silk),
        Some(ImprovementKind::Plantation),
        Terrain::Grassland,
    );
    site(
        &mut sim,
        city,
        Some(ResourceKind::Silk),
        Some(ImprovementKind::Plantation),
        Terrain::Grassland,
    );
    let salt = site(
        &mut sim,
        city,
        Some(ResourceKind::Salt),
        Some(ImprovementKind::Mine),
        Terrain::Grassland,
    );
    let outside = site(
        &mut sim,
        city,
        Some(ResourceKind::Diamonds),
        Some(ImprovementKind::Mine),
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
        .insert(ResourceKind::Spices, 1);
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
            luxuries: [(ResourceKind::Silk, 2)].into(),
            ..Default::default()
        },
    });
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .resources
        .insert(ResourceKind::Wine, 1);
    sim.game.systems.diplomacy.treaties.push(Treaty {
        agreement: 1,
        from: PlayerId(1),
        to: actor,
        until: sim.game.turn + 30,
        terms: Terms {
            luxuries: [(ResourceKind::Wine, 1)].into(),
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
        .set_pillaged(BuildingKind::GrandBazaar, true);
    assert_eq!(
        c6_sim::ordinary_content::ordinary_building_amenities(&sim.rules, &sim.game, city),
        0
    );
}

#[test]
fn installed_effect_amounts_are_rules_driven_and_never_multiply_flat_income() {
    let (mut sim, actor, city, district) = fixture();
    site(
        &mut sim,
        city,
        Some(ResourceKind::Iron),
        Some(ImprovementKind::Mine),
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
        Some(ResourceKind::Coal),
        Some(ImprovementKind::Mine),
        Terrain::Grassland,
    );
    sim.game
        .systems
        .culture
        .people_effects
        .resource_income
        .insert(
            actor,
            [
                (ResourceKind::Iron, 7),
                (ResourceKind::Coal, 6),
                (ResourceKind::Horses, 9),
            ]
            .into(),
        );
    let plot = sim.game.districts.get(district).unwrap().plot;
    let person = sim.game.systems.culture.people.len() as u32;
    sim.game.systems.culture.people.push(culture::Person {
        definition: c6_sim::culture::PersonDefId::JohnRockefeller,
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
    assert_eq!(income[&ResourceKind::Iron], 10); // 2 deposit + 1 Bazaar + 7 grant
    assert_eq!(income[&ResourceKind::Coal], 9); // other city's 3 deposit + 6 grant
    assert_eq!(income[&ResourceKind::Horses], 9); // no physical source
    assert_eq!(income[&ResourceKind::Oil], 3); // Rockefeller grants income before Oil is revealed
    let mut rules = (*sim.rules).clone();
    let effects = &mut rules
        .buildings
        .get_mut(BuildingKind::GrandBazaar)
        .unwrap()
        .effects;
    effects.retain(|e| {
        !matches!(
            e,
            c6_sim::ordinary_content::BuildingEffect::StrategicAccumulationPerLocalType(_)
        )
    });
    effects.push(c6_sim::ordinary_content::BuildingEffect::StrategicAccumulationPerLocalType(4));
    assert_eq!(
        unit_economy::resource_income(&rules, &sim.game, actor)[&ResourceKind::Iron],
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
