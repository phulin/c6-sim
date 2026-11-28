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
    production,
    rules::Ruleset,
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
fn live_operation_reyna_radius_and_ownership_share_generation() {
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
        p[4],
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
    let biosphere_effects = s.rules.wonders["biosphere"].effects.clone();
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut("biosphere")
        .unwrap()
        .effects
        .retain(|effect| !matches!(effect, WonderEffect::RenewablePowerTourism));
    let after = [c, c2]
        .map(|city| culture::tourism_sources_in_city(&s.rules, &s.game, PlayerId(0), city).secular);
    assert_eq!((before[0] - after[0], before[1] - after[1]), (600, 1200));
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut("biosphere")
        .unwrap()
        .effects = biosphere_effects;

    let hydro = district(&mut s, c, p[1], DistrictKind::Dam, &["hydroelectric_dam"]);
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
