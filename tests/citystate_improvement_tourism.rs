//! Public-reference approximate Flight conversion, through construction and settlement.
use c6_sim::{
    MovementPoints, Simulator, culture,
    diplomacy::{self, CityStateIdentity},
    engine::{Command, transfer_city},
    ids::*,
    model::*,
    rules::{FlightTourismSource, Ruleset},
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture(kind: &str) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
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
        kind: "builder".into(),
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
    let key = match kind {
        "alcazar" => "granada",
        "batey" => "caguana",
        "colossal_head" => "la_venta",
        "moai" => "rapa_nui",
        _ => unreachable!(),
    };
    sim.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&PlayerId(2))
        .unwrap()
        .identity = CityStateIdentity::Other(key.into());
    // Close the rival border so base assertions isolate conversion.
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .civics
        .insert("early_empire".into());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        actor,
        Command::ImproveTile {
            builder,
            plot,
            improvement: kind.into(),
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
        .insert("flight".into());
}
fn tourism(s: &Simulator, a: PlayerId) -> i32 {
    culture::tourism(&s.rules, &s.game, a)
}

#[test]
fn constructed_unworked_improvements_convert_dynamic_yields() {
    for (kind, expected) in [
        ("alcazar", 200),
        ("batey", 100),
        ("colossal_head", 200),
        ("moai", 100),
    ] {
        let (mut s, a, _, _, _) = fixture(kind);
        assert_eq!(tourism(&s, a), 0, "{kind}");
        flight(&mut s, a);
        assert_eq!(tourism(&s, a), expected, "{kind}");
    }
    let (mut s, a, _, _, plot) = fixture("batey");
    let neighbors: Vec<_> = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .filter(|&id| s.game.board.get(id).unwrap().city.is_none())
        .collect();
    for &id in &neighbors[..2] {
        s.game.board.get_mut(id).unwrap().resource = Some("wheat".into());
    }
    flight(&mut s, a);
    assert_eq!(tourism(&s, a), 300);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .civics
        .insert("exploration".into());
    assert_eq!(tourism(&s, a), 500);

    let (mut s, a, _, _, plot) = fixture("colossal_head");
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
        .insert("humanism".into());
    assert_eq!(tourism(&s, a), 400);
    // Extra Faith is supplied by the same special tile composition used for work.
    s.game.board.get_mut(neighbors[2]).unwrap().improvement = Some(Improvement {
        kind: "nazca_line".into(),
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

    let (mut s, a, _, _, plot) = fixture("moai");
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
            kind: "moai".into(),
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
        .insert("medieval_faires".into());
    assert_eq!(tourism(&s, a), 300);
}

#[test]
fn pillage_repair_suzerainty_transfer_and_snapshot_are_live() {
    let (mut s, a, city, builder, plot) = fixture("alcazar");
    let granada = PlayerId(2);
    let recipient = PlayerId(1);
    flight(&mut s, a);
    assert_eq!(diplomacy::suzerain(&s.game, granada), Some(a));
    s.game.players.get_mut(a).unwrap().envoys.clear();
    assert_eq!(diplomacy::suzerain(&s.game, granada), None);
    assert_eq!(tourism(&s, a), 200);
    s.game
        .board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(tourism(&s, a), 0);
    s.game.units.get_mut(builder).unwrap().movement = MovementPoints::from_whole(2);
    s.execute(a, Command::RepairTile { builder }).unwrap();
    assert_eq!(tourism(&s, a), 200);
    let bytes = serde_json::to_vec(&s.game).unwrap();
    assert_eq!(tourism(&s, a), 200);
    assert_eq!(
        serde_json::to_vec(&s.game).unwrap(),
        bytes,
        "query must not draw RNG or mutate state"
    );
    let snapshot = s.snapshot_json().unwrap();
    for has_granada_suzerainty in [false, true] {
        let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
        assert_eq!(tourism(&restored, a), 200);
        if has_granada_suzerainty {
            restored
                .game
                .players
                .get_mut(recipient)
                .unwrap()
                .envoys
                .insert(granada, 3);
        }
        assert_eq!(
            diplomacy::suzerain(&restored.game, granada),
            has_granada_suzerainty.then_some(recipient)
        );

        transfer_city(&restored.rules, &mut restored.game, city, recipient).unwrap();
        assert_eq!(restored.game.cities.get(city).unwrap().owner, recipient);
        let tile = restored.game.board.get(plot).unwrap();
        assert_eq!(tile.owner, Some(recipient));
        assert_eq!(
            tile.improvement,
            has_granada_suzerainty.then_some(Improvement {
                kind: "alcazar".into(),
                pillaged: false,
            })
        );
        assert_eq!(
            restored.game.systems.improvement_ownership.get(&plot),
            has_granada_suzerainty
                .then_some(ImprovementOwnership {
                    kind: "alcazar".into(),
                    owner: Some(recipient),
                    original_builder: Some(recipient),
                })
                .as_ref()
        );
        assert_eq!(tourism(&restored, a), 0);
        assert_eq!(tourism(&restored, recipient), 0);
        flight(&mut restored, recipient);
        assert_eq!(
            tourism(&restored, recipient),
            if has_granada_suzerainty { 200 } else { 0 }
        );
    }
}

#[test]
fn range_definition_authority_intrinsic_exclusions_and_multipliers() {
    let (mut s, a, city, _, plot) = fixture("alcazar");
    flight(&mut s, a);
    s.game.board.get_mut(plot).unwrap().resource = Some("coffee".into());
    assert_eq!(tourism(&s, a), 200, "intrinsic resource Culture excluded");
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
        .get_mut("alcazar")
        .unwrap()
        .flight_tourism_source = None;
    assert_eq!(tourism(&s, a), 0);
    Arc::make_mut(&mut s.rules)
        .improvements
        .get_mut("alcazar")
        .unwrap()
        .flight_tourism_source = Some(FlightTourismSource::Faith);
    assert_eq!(tourism(&s, a), 0);
    Arc::make_mut(&mut s.rules).improvements.remove("alcazar");
    assert_eq!(tourism(&s, a), 0);
    let mut custom = s.rules.improvements.get("batey").unwrap().clone();
    custom.yields.culture = 357;
    custom.flight_tourism_source = Some(FlightTourismSource::Culture);
    Arc::make_mut(&mut s.rules)
        .improvements
        .insert("custom_flight".into(), custom);
    s.game
        .board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .kind = "custom_flight".into();
    assert_eq!(
        tourism(&s, a),
        535,
        "custom definitions opt in without a name whitelist"
    );
    let mut serialized = serde_json::to_value(&s.rules.improvements["custom_flight"]).unwrap();
    serialized
        .as_object_mut()
        .unwrap()
        .remove("flight_tourism_source");
    let legacy: c6_sim::rules::ImprovementDef = serde_json::from_value(serialized).unwrap();
    assert_eq!(legacy.flight_tourism_source, None);
    let mut rules = Ruleset::stock();
    rules
        .improvements
        .get_mut("alcazar")
        .unwrap()
        .flight_tourism_source = None;
    c6_sim::diplomacy::install_citystate_rules(&mut rules);
    assert_eq!(
        rules.improvements["alcazar"].flight_tourism_source, None,
        "installer preserves custom definition"
    );
}

#[test]
fn flight_excludes_intrinsic_map_yields_but_keeps_external_faith() {
    use c6_sim::{
        geography::{NaturalWonder, WonderId, WonderInstance},
        yields::Yields,
    };
    let (mut s, a, city, _, plot) = fixture("colossal_head");
    flight(&mut s, a);
    let neighbor = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|&id| s.game.board.get(id).unwrap().city.is_none())
        .unwrap();
    s.game.board.get_mut(neighbor).unwrap().improvement = Some(Improvement {
        kind: "nazca_line".into(),
        pillaged: false,
    });
    // A deliberately non-round bonus verifies conversion does not independently round it.
    Arc::make_mut(&mut s.rules)
        .improvements
        .get_mut("colossal_head")
        .unwrap()
        .yields
        .faith = 217;
    s.game.cities.get_mut(city).unwrap().amenities_bonus = 100;
    assert_eq!(
        tourism(&s, a),
        317,
        "city happiness must not multiply the converted yield"
    );
    s.game
        .systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .fertility = Yields {
        faith: 333,
        culture: 777,
        ..Yields::ZERO
    };
    s.game
        .systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .volcanic_soil = true;
    s.game.systems.geography.wonders.insert(
        WonderId(999),
        WonderInstance {
            kind: NaturalWonder::Uluru,
            tiles: [neighbor].into(),
        },
    );
    assert!(c6_sim::query::worked_plot_yields(&s.rules, &s.game, city, plot).faith > 317);
    assert_eq!(
        tourism(&s, a),
        317,
        "fertility and natural-wonder intrinsic yields excluded"
    );
    let resource = s.rules.resources.get("incense").unwrap().yields.faith;
    assert!(resource > 0);
    s.game.board.get_mut(plot).unwrap().resource = Some("incense".into());
    // Nazca adds a further Faith for the resource; intrinsic resource Faith is excluded.
    assert_eq!(tourism(&s, a), 417);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert("computers".into());
    assert_eq!(
        tourism(&s, a),
        521,
        "national multiplier rounds once after tile conversion"
    );
    s.game
        .systems
        .diplomacy
        .treaties
        .push(c6_sim::diplomacy::Treaty {
            agreement: 0,
            from: PlayerId(1),
            to: a,
            terms: c6_sim::diplomacy::Terms {
                open_borders: true,
                ..Default::default()
            },
            until: s.game.turn + 1,
        });
    assert_eq!(
        culture::tourism_to(&s.rules, &s.game, a, PlayerId(1)),
        625,
        "Open Borders applies once to the city's five nominal Tourism"
    );
}

#[test]
fn owner_activation_settles_tourism_into_cultural_victory_ledger() {
    let (mut s, a, city, _, _) = fixture("alcazar");
    flight(&mut s, a);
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
            city,
            production: Production::Unit("builder".into()),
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
