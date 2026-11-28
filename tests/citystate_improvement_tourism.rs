//! Public-reference approximate Flight conversion, through construction and settlement.
use c6_sim::model::ImprovementKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use c6_sim::{
    MovementPoints, Simulator, culture,
    diplomacy::CityStateIdentity,
    engine::Command,
    ids::*,
    model::*,
    rules::{FlightTourismSource, Ruleset},
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture(kind: ImprovementKind) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    crate::founding::found_first_city(&mut sim, actor);
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim.game.board.neighbors(center).into_iter().next().unwrap();
    for id in sim.game.board.neighbors(plot) {
        let tile = sim.game.board.get_mut(id).unwrap();
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.resource = None;
        tile.improvement = None;
        if tile.city.is_none() {
            tile.terrain = Terrain::Grassland;
        }
    }
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(plot);
    let river = sim.game.board.get(plot).unwrap().river;
    *sim.game.board.get_mut(plot).unwrap() = Plot {
        owner: Some(actor),
        terrain: Terrain::Grassland,
        river,
        ..Default::default()
    };
    let builder = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Builder,
        plot,
        hp: 100,
        charges: 3,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    let p = sim.game.players.get_mut(actor).unwrap();
    p.units.push(builder);
    p.envoys.insert(PlayerId(2), 3);
    p.met.extend([PlayerId(1), PlayerId(2)]);
    let identity = match kind {
        ImprovementKind::Alcazar => CityStateIdentity::Granada,
        ImprovementKind::Batey => CityStateIdentity::Caguana,
        ImprovementKind::ColossalHead => CityStateIdentity::LaVenta,
        ImprovementKind::Moai => CityStateIdentity::RapaNui,
        _ => unreachable!(),
    };
    sim.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&PlayerId(2))
        .unwrap()
        .identity = identity;
    // Close the rival border so base assertions isolate conversion.
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .civics
        .insert(CivicId::EarlyEmpire);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        actor,
        Command::ImproveTile {
            builder,
            plot,
            improvement: kind,
        },
    )
    .unwrap();
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .worked_plots
        .remove(&plot);
    (sim, actor, city, builder, plot)
}
fn flight(s: &mut Simulator, a: PlayerId) {
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert(TechnologyId::Flight);
}
fn tourism(s: &Simulator, a: PlayerId) -> i32 {
    culture::tourism(&s.rules, &s.game, a)
}

#[test]
fn constructed_unworked_improvements_convert_dynamic_yields() {
    for (kind, expected) in [
        (ImprovementKind::Alcazar, 200),
        (ImprovementKind::Batey, 100),
        (ImprovementKind::ColossalHead, 200),
        (ImprovementKind::Moai, 100),
    ] {
        let (mut s, a, _, _, _) = fixture(kind);
        assert_eq!(tourism(&s, a), 0, "{kind}");
        flight(&mut s, a);
        assert_eq!(tourism(&s, a), expected, "{kind}");
    }
    let (mut s, a, _, _, plot) = fixture(ImprovementKind::Batey);
    let neighbors: Vec<_> = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .filter(|&id| s.game.board.get(id).unwrap().city.is_none())
        .collect();
    for &id in &neighbors[..2] {
        s.game.board.get_mut(id).unwrap().resource = Some(ResourceKind::Wheat);
    }
    flight(&mut s, a);
    assert_eq!(tourism(&s, a), 300);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .civics
        .insert(CivicId::Exploration);
    assert_eq!(tourism(&s, a), 500);

    let (mut s, a, _, _, plot) = fixture(ImprovementKind::ColossalHead);
    let neighbors = s.game.board.neighbors(plot);
    for &id in &neighbors[..2] {
        s.game.board.get_mut(id).unwrap().feature = Some(Feature::Woods);
    }
    flight(&mut s, a);
    assert_eq!(tourism(&s, a), 300);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .civics
        .insert(CivicId::Humanism);
    assert_eq!(tourism(&s, a), 400);
    // Extra Faith is supplied by the same special tile composition used for work.
    s.game.board.get_mut(neighbors[2]).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::NazcaLine,
        pillaged: false,
    });
    assert_eq!(tourism(&s, a), 500);
    s.game
        .board
        .get_mut(neighbors[2])
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(tourism(&s, a), 400);

    let (mut s, a, _, _, plot) = fixture(ImprovementKind::Moai);
    for id in s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .filter(|&id| s.game.board.get(id).unwrap().city.is_none())
        .take(2)
        .collect::<Vec<_>>()
    {
        s.game.board.get_mut(id).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::Moai,
            pillaged: false,
        });
    }
    flight(&mut s, a);
    assert_eq!(tourism(&s, a), 200);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .civics
        .insert(CivicId::MedievalFaires);
    assert_eq!(tourism(&s, a), 300);
}

#[test]
fn range_definition_authority_intrinsic_exclusions_and_multipliers() {
    let (mut s, a, city, _, plot) = fixture(ImprovementKind::Alcazar);
    flight(&mut s, a);
    s.game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Coffee);
    assert_eq!(tourism(&s, a), 200, "intrinsic resource Culture excluded");
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert(TechnologyId::Computers);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .civics
        .insert(CivicId::Environmentalism);
    assert_eq!(tourism(&s, a), 300);
    assert_eq!(culture::tourism_to(&s.rules, &s.game, a, PlayerId(1)), 300);
    s.game
        .world
        .wonders
        .insert(WonderKind::GoldenGateBridge, city);
    let improvement = s.game.board.get_mut(plot).unwrap().improvement.take();
    let wonder_only = tourism(&s, a);
    s.game.board.get_mut(plot).unwrap().improvement = improvement;
    assert_eq!(tourism(&s, a) - wonder_only, 600);
    s.game.world.wonders.clear();
    let center = s.game.cities.get(city).unwrap().plot;
    let far = s
        .game
        .board
        .ids()
        .find(|&id| s.game.board.distance(center, id) == Some(4))
        .unwrap();
    s.game.cities.get_mut(city).unwrap().territory.remove(&plot);
    s.game.board.get_mut(plot).unwrap().owner = None;
    let improvement = s.game.board.get_mut(plot).unwrap().improvement.take();
    s.game.cities.get_mut(city).unwrap().territory.insert(far);
    let t = s.game.board.get_mut(far).unwrap();
    t.owner = Some(a);
    t.improvement = improvement;
    assert_eq!(tourism(&s, a), 0, "fourth-ring tile excluded");
    let improvement = s.game.board.get_mut(far).unwrap().improvement.take();
    s.game.cities.get_mut(city).unwrap().territory.insert(plot);
    let t = s.game.board.get_mut(plot).unwrap();
    t.owner = Some(a);
    t.improvement = improvement;
    Arc::make_mut(&mut s.rules)
        .improvements
        .get_mut(ImprovementKind::Alcazar)
        .unwrap()
        .flight_tourism_source = None;
    assert_eq!(tourism(&s, a), 0);
    Arc::make_mut(&mut s.rules)
        .improvements
        .get_mut(ImprovementKind::Alcazar)
        .unwrap()
        .flight_tourism_source = Some(FlightTourismSource::Faith);
    assert_eq!(tourism(&s, a), 0);
    Arc::make_mut(&mut s.rules)
        .improvements
        .remove(ImprovementKind::Alcazar);
    assert_eq!(tourism(&s, a), 0);
    let mut custom = s
        .rules
        .improvements
        .get(ImprovementKind::Batey)
        .unwrap()
        .clone();
    custom.yields.culture = 357;
    custom.flight_tourism_source = Some(FlightTourismSource::Culture);
    Arc::make_mut(&mut s.rules)
        .improvements
        .insert(ImprovementKind::Camp, custom);
    s.game
        .board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .kind = ImprovementKind::Camp;
    assert_eq!(
        tourism(&s, a),
        535,
        "custom definitions opt in without a name whitelist"
    );
    let mut serialized =
        serde_json::to_value(&s.rules.improvements[ImprovementKind::Camp]).unwrap();
    serialized
        .as_object_mut()
        .unwrap()
        .remove("flight_tourism_source");
    let legacy: c6_sim::rules::ImprovementDef = serde_json::from_value(serialized).unwrap();
    assert_eq!(legacy.flight_tourism_source, None);
    let mut rules = Ruleset::stock();
    rules
        .improvements
        .get_mut(ImprovementKind::Alcazar)
        .unwrap()
        .flight_tourism_source = None;
    c6_sim::diplomacy::install_citystate_rules(&mut rules);
    assert_eq!(
        rules.improvements[ImprovementKind::Alcazar].flight_tourism_source,
        None,
        "installer preserves custom definition"
    );
}

#[test]
fn owner_activation_settles_tourism_into_cultural_victory_ledger() {
    let (mut s, a, city, _, _) = fixture(ImprovementKind::Alcazar);
    flight(&mut s, a);
    s.execute(
        a,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
    s.execute(
        a,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Builder.into()),
        },
    )
    .unwrap();
    let b = PlayerId(1);
    let lifetime_pressure = |game: &Game| {
        game.systems
            .culture
            .tourism_by_target
            .get(&a)
            .and_then(|targets| targets.get(&b))
            .copied()
            .unwrap_or_default()
    };
    let before = lifetime_pressure(&s.game);
    assert_eq!(culture::tourism_to(&s.rules, &s.game, a, b), 200);
    let mut closing = Simulator {
        rules: s.rules.clone(),
        game: s.game.clone(),
    };
    closing.execute(a, Command::EndTurn).unwrap();
    assert_eq!(lifetime_pressure(&closing.game), before);
    crate::owner_activation::next_activation(&mut s, a);
    assert_eq!(lifetime_pressure(&s.game), before + 200);
}
