//! Public-reference approximate rules; these tests make no native-parity claim.
use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    culture, diplomacy,
    engine::{self, Command, Simulator},
    environment,
    ids::*,
    model::*,
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value},
    ordinary_content::WonderEffect,
    production, query,
    rules::{Ruleset, WonderDef},
    setup::{GameConfig, new_game},
    validation::validate_game,
};
use std::sync::Arc;

fn fixture() -> (Simulator, CityId, Vec<PlotId>) {
    let r = Arc::new(Ruleset::stock());
    let g = new_game(
        &r,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = Simulator::new(r, g).unwrap();
    let a = s.game.active_player;
    let found = s
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    s.execute(a, found).unwrap();
    let city = s.game.players.get(a).unwrap().cities[0];
    let plots = s
        .game
        .board
        .neighbors(s.game.cities.get(city).unwrap().plot);
    for &id in &plots {
        s.game.cities.get_mut(city).unwrap().territory.insert(id);
        let t = s.game.board.get_mut(id).unwrap();
        t.owner = Some(a);
        t.terrain = Terrain::Grassland;
        t.hills = false;
        vegetation_fixture::clear_feature(t);
        t.resource = None;
    }
    for (_, p) in s.game.players.iter_mut() {
        p.met.extend([PlayerId(0), PlayerId(1)]);
        p.civics.insert("early_empire".into());
    }
    configuration_fixture::repair(&mut s, a);
    s.game.active_player = PlayerId(1);
    configuration_fixture::repair(&mut s, PlayerId(1));
    s.game.active_player = a;
    (s, city, plots)
}
fn installation(s: &mut Simulator, id: PlotId, kind: &str) {
    s.game.board.get_mut(id).unwrap().improvement = Some(Improvement {
        kind: kind.into(),
        pillaged: false,
    });
}
fn district(
    s: &mut Simulator,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
    buildings: &[&str],
) -> DistrictId {
    let d = s.game.districts.insert(District {
        city,
        plot,
        kind,
        buildings: buildings.iter().map(|x| (*x).into()).collect(),
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().districts.push(d);
    s.game.board.get_mut(plot).unwrap().district = Some(d);
    d
}
fn wonder(s: &mut Simulator, city: CityId, plot: PlotId) {
    s.game.world.wonders.insert(WonderKind::Biosphere, city);
    s.game.board.get_mut(plot).unwrap().wonder = Some(WonderKind::Biosphere);
}
fn tourism(s: &Simulator, city: CityId) -> u32 {
    environment::renewable_power_tourism(&s.rules, &s.game, city)
}

#[test]
fn completion_unlocks_all_five_unworked_sources_without_demand() {
    let (mut s, c, p) = fixture();
    for (id, kind) in p.iter().zip([
        "solar_farm",
        "wind_farm",
        "offshore_wind_farm",
        "geothermal_plant",
    ]) {
        installation(&mut s, *id, kind);
    }
    district(&mut s, c, p[4], DistrictKind::Dam, &["hydroelectric_dam"]);
    assert_eq!(environment::effective_power(&s.rules, &s.game, c).demand, 0);
    assert_eq!(environment::renewable_power(&s.rules, &s.game, c), 16);
    assert_eq!(tourism(&s, c), 0);
    let plot = p[5];
    let neighbor = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|id| !p.contains(id) && Some(*id) != s.game.cities.get(c).map(|c| c.plot))
        .unwrap();
    s.game.cities.get_mut(c).unwrap().territory.insert(neighbor);
    s.game.board.get_mut(neighbor).unwrap().owner = Some(PlayerId(0));
    district(&mut s, c, neighbor, DistrictKind::Neighborhood, &[]);
    s.game.board.get_mut(plot).unwrap().river = true;
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("synthetic_materials".into());
    let item = Production::Wonder {
        kind: WonderKind::Biosphere,
        plot,
        layout: Default::default(),
    };
    let cost = query::production_cost_in_city(&s.rules, &s.game, c, &item).unwrap();
    production::select(&s.rules, &mut s.game, c, item).unwrap();
    production::add(&s.rules, &mut s.game, c, cost).unwrap();
    assert!(engine::complete_city_production(
        &s.rules,
        &mut s.game,
        c,
        &mut vec![]
    ));
    assert_eq!(tourism(&s, c), 48);
    assert_eq!(environment::renewable_power(&s.rules, &s.game, c), 48);
}

#[test]
fn live_operation_reyna_radius_and_ownership_share_generation() {
    let (mut s, c, p) = fixture();
    installation(&mut s, p[0], "solar_farm");
    let hydro = district(&mut s, c, p[1], DistrictKind::Dam, &["hydroelectric_dam"]);
    wonder(&mut s, c, p[5]);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .governors
        .push(Governor {
            kind: "reyna".into(),
            city: Some(c),
            promotions: ["renewable_subsidizer".into()].into(),
            established_turn: s.game.turn,
            ..Governor::default()
        });
    assert_eq!(tourism(&s, c), 36);
    assert_eq!(diplomacy::renewable_extra_power(&s.game, c), 4);
    s.game.board.get_mut(p[0]).unwrap().owner = Some(PlayerId(1));
    assert_eq!(tourism(&s, c), 24);
    assert_eq!(diplomacy::renewable_extra_power(&s.game, c), 2);
    s.game.board.get_mut(p[0]).unwrap().owner = Some(PlayerId(0));
    s.game
        .board
        .get_mut(p[0])
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(tourism(&s, c), 24);
    s.game
        .board
        .get_mut(p[0])
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = false;
    let solar_tile = s.game.board.get_mut(p[0]).unwrap();
    solar_tile.road = c6_sim::RouteTier::Ancient;
    solar_tile.route_pillaged = true;
    assert_eq!(tourism(&s, c), 36);
    assert_eq!(diplomacy::renewable_extra_power(&s.game, c), 4);
    s.game
        .districts
        .get_mut(hydro)
        .unwrap()
        .buildings
        .set_pillaged("hydroelectric_dam", true);
    assert_eq!(tourism(&s, c), 12);
    s.game
        .districts
        .get_mut(hydro)
        .unwrap()
        .buildings
        .set_pillaged("hydroelectric_dam", false);
    s.game.districts.get_mut(hydro).unwrap().pillaged = true;
    assert_eq!(tourism(&s, c), 36);
    s.game.districts.get_mut(hydro).unwrap().pillaged = false;
    s.game.districts.get_mut(hydro).unwrap().construction = production::ConstructionStatus::Placed;
    assert_eq!(tourism(&s, c), 12);
    s.game.districts.get_mut(hydro).unwrap().construction =
        production::ConstructionStatus::Complete;
    let center = s.game.cities.get(c).unwrap().plot;
    let far = s
        .game
        .board
        .ids()
        .find(|id| s.game.board.distance(center, *id).is_some_and(|d| d > 3))
        .unwrap();
    s.game.cities.get_mut(c).unwrap().territory.insert(far);
    s.game.board.get_mut(far).unwrap().owner = Some(PlayerId(0));
    installation(&mut s, far, "wind_farm");
    assert_eq!(tourism(&s, c), 36);
    assert_eq!(environment::renewable_power(&s.rules, &s.game, c), 48);
    let founder = PlayerId(0);
    let captor = PlayerId(1);
    // Treat the developed fixture as a secondary city for the Raze decision.
    s.game.players.get_mut(founder).unwrap().capital_identity = None;
    engine::transfer_city(&s.rules, &mut s.game, c, captor).unwrap();
    assert_eq!(tourism(&s, c), 24); // New owner has no Reyna; distant source still supplies Power.
    assert_eq!(environment::renewable_power(&s.rules, &s.game, c), 30);
    s.game.cities.get_mut(c).unwrap().owner_before_occupation = Some(founder);
    s.game.systems.pending_captures.insert(
        c,
        c6_sim::systems::PendingCapture {
            captor,
            previous_owner: founder,
        },
    );
    let cmd = c6_sim::systems::SystemCommand::ResolveCapturedCity {
        city: c,
        disposition: c6_sim::systems::CaptureDisposition::Raze,
    };
    c6_sim::systems::validate(&s.rules, &s.game, captor, &cmd).unwrap();
    c6_sim::systems::apply(&s.rules, &mut s.game, captor, cmd);
    assert_eq!(tourism(&s, c), 0);
}

#[test]
fn installed_custom_effects_and_extra_renewables_are_authoritative() {
    let (mut s, c, p) = fixture();
    installation(&mut s, p[0], "solar_farm");
    wonder(&mut s, c, p[5]);
    let r = Arc::make_mut(&mut s.rules);
    let stock = r.wonders.remove(WonderKind::Biosphere).unwrap();
    assert_eq!(
        stock
            .effects
            .iter()
            .filter(|e| matches!(e, WonderEffect::RenewablePowerTourism))
            .count(),
        1
    );
    let mut custom = stock.clone();
    custom.modifier_rules.clear();
    custom.effects = vec![
        WonderEffect::PowerYieldPercent(50),
        WonderEffect::RenewablePowerTourism,
    ];
    r.wonders.insert(WonderKind::EiffelTower, custom);
    assert_eq!(tourism(&s, c), 0);
    assert_eq!(environment::renewable_power(&s.rules, &s.game, c), 2);
    s.game.world.wonders.clear();
    s.game.world.wonders.insert(WonderKind::EiffelTower, c);
    assert_eq!(tourism(&s, c), 3);
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut(WonderKind::EiffelTower)
        .unwrap()
        .effects
        .retain(|e| !matches!(e, WonderEffect::RenewablePowerTourism));
    assert_eq!(tourism(&s, c), 0);
    assert_eq!(environment::renewable_power(&s.rules, &s.game, c), 3);
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut(WonderKind::EiffelTower)
        .unwrap()
        .effects = vec![
        WonderEffect::PowerYieldPercent(200),
        WonderEffect::RenewablePowerTourism,
    ];
    let a = s.game.players.get_mut(PlayerId(0)).unwrap();
    a.government = "synthetic_technocracy".into();
    a.government_history = c6_sim::government::initial_history(&a.government);
    a.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&s.rules, &a.government);
    a.civics.insert("exodus_imperative".into());
    a.policies.insert("future_victory_science".into());
    let spaceport = district(&mut s, c, p[1], DistrictKind::Spaceport, &[]);
    let cs = s.game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    s.game.systems.diplomacy.city_states.insert(
        cs,
        diplomacy::CityState {
            identity: diplomacy::CityStateIdentity::Other("cardiff".into()),
            category: diplomacy::CityStateCategory::Industrial,
            quests: Default::default(),
        },
    );
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .envoys
        .insert(cs, 3);
    let harbor = district(
        &mut s,
        c,
        p[2],
        DistrictKind::Harbor,
        &["lighthouse", "shipyard", "seaport"],
    );
    let sources = environment::renewable_generation(&s.rules, &s.game, c);
    assert_eq!(
        (
            sources.installations,
            sources.cardiff,
            sources.government,
            sources.aerospace_contractors
        ),
        (6, 18, 9, 9)
    );
    assert_eq!(tourism(&s, c), 42);
    s.game.districts.get_mut(harbor).unwrap().pillaged = true;
    assert_eq!(tourism(&s, c), 42);
    s.game.districts.get_mut(spaceport).unwrap().pillaged = true;
    assert_eq!(tourism(&s, c), 33);
    s.game.districts.get_mut(spaceport).unwrap().pillaged = false;
    s.game
        .districts
        .get_mut(harbor)
        .unwrap()
        .buildings
        .set_pillaged("seaport", true);
    assert_eq!(tourism(&s, c), 36);
    let pillaged_sources = environment::renewable_generation(&s.rules, &s.game, c);
    Arc::make_mut(&mut s.rules)
        .wonders
        .insert(WonderKind::EiffelTower, stock);
    assert_eq!(
        environment::renewable_generation(&s.rules, &s.game, c),
        pillaged_sources
    );
    assert_eq!(tourism(&s, c), 36);
}

#[test]
fn installed_power_modifier_edits_removals_and_legacy_percentages_compose() {
    let (mut s, c, p) = fixture();
    installation(&mut s, p[0], "solar_farm");
    wonder(&mut s, c, p[5]);
    let amounts = |s: &Simulator| {
        (
            environment::renewable_power(&s.rules, &s.game, c),
            tourism(s, c),
        )
    };
    let stock = &s.rules.wonders[WonderKind::Biosphere];
    assert!(
        stock
            .effects
            .iter()
            .all(|effect| !matches!(effect, WonderEffect::PowerYieldPercent(_)))
    );
    assert_eq!(
        stock.modifier_rules,
        vec![Rule {
            recipient: RecipientKind::Player,
            conditions: vec![RecipientCondition::SameOwner],
            operations: vec![Operation::AddPercent(Value::RenewablePower(200))],
        }]
    );
    assert_eq!(amounts(&s), (6, 6));

    let mut edited = stock.modifier_rules[0].clone();
    edited.operations = vec![Operation::AddPercent(Value::RenewablePower(75))];
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut(WonderKind::Biosphere)
        .unwrap()
        .modifier_rules = vec![edited.clone()];
    assert_eq!(amounts(&s), (3, 3));
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut(WonderKind::Biosphere)
        .unwrap()
        .modifier_rules
        .clear();
    assert_eq!(amounts(&s), (2, 2));

    // It takes all three 20 percentage point bonuses to reach 3 Power.
    edited.operations = vec![Operation::AddPercent(Value::RenewablePower(20)); 2];
    let rules = Arc::make_mut(&mut s.rules);
    rules
        .wonders
        .get_mut(WonderKind::Biosphere)
        .unwrap()
        .modifier_rules
        .push(edited);
    rules.wonders.insert(
        WonderKind::EiffelTower,
        WonderDef {
            name: "Custom Power".into(),
            cost: 100,
            effects: vec![WonderEffect::PowerYieldPercent(20)],
            ..Default::default()
        },
    );
    s.game.world.wonders.insert(WonderKind::EiffelTower, c);
    assert_eq!(amounts(&s), (3, 3));
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut(WonderKind::EiffelTower)
        .unwrap()
        .effects
        .push(WonderEffect::PowerYieldPercent(-200));
    assert_eq!(amounts(&s), (0, 0));
}

#[test]
fn renewable_power_modifier_requires_percentage_and_player_owner_scope() {
    let (s, _, _) = fixture();
    let mut rules = (*s.rules).clone();
    let stock = rules.wonders[WonderKind::Biosphere].modifier_rules[0].clone();
    validate_game(&rules, &s.game).unwrap();
    for invalid in [
        Rule {
            recipient: RecipientKind::City,
            ..stock.clone()
        },
        Rule {
            conditions: vec![],
            ..stock.clone()
        },
        Rule {
            conditions: vec![RecipientCondition::DifferentOwner],
            ..stock.clone()
        },
        Rule {
            operations: vec![Operation::Add(Value::RenewablePower(200))],
            ..stock.clone()
        },
        Rule {
            operations: vec![stock.operations[0], Operation::Add(Value::TradeCapacity(1))],
            ..stock.clone()
        },
    ] {
        rules
            .wonders
            .get_mut(WonderKind::Biosphere)
            .unwrap()
            .modifier_rules = vec![invalid];
        assert!(
            validate_game(&rules, &s.game)
                .unwrap_err()
                .contains("wonder renewable Power modifier")
        );
    }
}

#[test]
fn city_local_global_rival_film_studio_and_activation_snapshot_pressure() {
    let (mut s, c, p) = fixture();
    installation(&mut s, p[0], "solar_farm");
    wonder(&mut s, c, p[5]);
    district(
        &mut s,
        c,
        p[1],
        DistrictKind::TheaterSquare,
        &["film_studio"],
    );
    let a = PlayerId(0);
    let b = PlayerId(1);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert("computers".into());
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .civics
        .insert("environmentalism".into());
    let rival = s.game.players.get_mut(b).unwrap();
    // The rival's activation recomputes its personal era from completed research.
    rival.technologies.insert("flight".into());
    rival.era = s.rules.technologies["flight"].era;
    let before = culture::tourism_sources_in_city(&s.rules, &s.game, a, c).secular;
    assert_eq!(
        culture::tourism_sources(&s.rules, &s.game, a).secular,
        before
    );
    // Remove capability to isolate the conversion from wonder's own Tourism.
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut(WonderKind::Biosphere)
        .unwrap()
        .effects
        .retain(|e| !matches!(e, WonderEffect::RenewablePowerTourism));
    let without = culture::tourism_to(&s.rules, &s.game, a, b);
    assert_eq!(
        before - culture::tourism_sources(&s.rules, &s.game, a).secular,
        900
    );
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut(WonderKind::Biosphere)
        .unwrap()
        .effects
        .push(WonderEffect::RenewablePowerTourism);
    assert_eq!(culture::tourism_to(&s.rules, &s.game, a, b) - without, 1800);
    s.game.systems.diplomacy.treaties.push(diplomacy::Treaty {
        agreement: 0,
        from: b,
        to: a,
        terms: diplomacy::Terms {
            open_borders: true,
            ..Default::default()
        },
        until: s.game.turn + 1,
    });
    let open_with = culture::tourism_to(&s.rules, &s.game, a, b);
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut(WonderKind::Biosphere)
        .unwrap()
        .effects
        .retain(|e| !matches!(e, WonderEffect::RenewablePowerTourism));
    assert_eq!(
        open_with - culture::tourism_to(&s.rules, &s.game, a, b),
        2250
    );
    s.game.systems.diplomacy.treaties.pop();
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut(WonderKind::Biosphere)
        .unwrap()
        .effects
        .push(WonderEffect::RenewablePowerTourism);
    s.execute(
        a,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    s.execute(
        a,
        Command::SetProduction {
            city: c,
            production: Production::Building("monument".into()),
        },
    )
    .unwrap();
    let expected = culture::tourism_to(&s.rules, &s.game, a, b);
    let json = s.snapshot_json().unwrap();
    environment::renewable_generation(&s.rules, &s.game, c);
    culture::tourism_to(&s.rules, &s.game, a, b);
    let mut replay = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    assert_eq!(s.snapshot_json().unwrap(), json); // Pure generation and tourism queries.
    crate::owner_activation::next_activation(&mut s, a);
    crate::owner_activation::next_activation(&mut replay, a);
    assert_eq!(s.snapshot_json().unwrap(), replay.snapshot_json().unwrap());
    assert_eq!(s.game.systems.culture.tourism_by_target[&a][&b], expected);
}

#[test]
fn tourism_belongs_to_generating_city_and_excludes_plants_and_projects() {
    let (mut s, c, p) = fixture();
    wonder(&mut s, c, p[5]);
    installation(&mut s, p[0], "solar_farm");
    let c2 = s.game.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: p[2],
        population: 1,
        territory: [p[2], p[3]].into(),
        ..Default::default()
    });
    for id in [p[2], p[3]] {
        s.game.cities.get_mut(c).unwrap().territory.remove(&id);
    }
    s.game.players.get_mut(PlayerId(0)).unwrap().cities.push(c2);
    installation(&mut s, p[3], "geothermal_plant");
    district(
        &mut s,
        c,
        p[1],
        DistrictKind::IndustrialZone,
        &["coal_power_plant", "oil_power_plant", "nuclear_power_plant"],
    );
    s.game
        .cities
        .get_mut(c)
        .unwrap()
        .completed_projects
        .insert("industrial_zone_logistics".into(), 5);
    assert_eq!((tourism(&s, c), tourism(&s, c2)), (6, 12));
    let before = [c, c2]
        .map(|city| culture::tourism_sources_in_city(&s.rules, &s.game, PlayerId(0), city).secular);
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut(WonderKind::Biosphere)
        .unwrap()
        .effects
        .retain(|e| !matches!(e, WonderEffect::RenewablePowerTourism));
    let after = [c, c2]
        .map(|city| culture::tourism_sources_in_city(&s.rules, &s.game, PlayerId(0), city).secular);
    assert_eq!((before[0] - after[0], before[1] - after[1]), (600, 1200));
}
