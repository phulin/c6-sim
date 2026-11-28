//! Approximate public-rule luxury connections and commitments; no native parity claim.
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command as EngineCommand, MovementPoints, Simulator,
    diplomacy::{self as d, Command, Terms},
    ids::*,
    model::*,
    query,
    resources::{
        connected_luxuries, domestic_luxuries, luxury_availability, luxury_export_capacity,
    },
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture() -> (Simulator, CityId, UnitId, PlotId) {
    fixture_with_rules(Ruleset::stock())
}

fn authored_lease_fixture() -> (Simulator, CityId, UnitId, PlotId) {
    let mut rules = Ruleset::stock();
    rules.id = "authored-luxury-cancellation".into();
    fixture_with_rules(rules)
}

fn fixture_with_rules(rules: Ruleset) -> (Simulator, CityId, UnitId, PlotId) {
    let rules = Arc::new(rules);
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 3,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    assert_eq!(actor, PlayerId(0));
    let command = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|c| matches!(c, EngineCommand::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, command).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .board
        .neighbors(center)
        .into_iter()
        .find(|p| sim.game.board.get(*p).unwrap().city.is_none())
        .unwrap();
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(plot);
    let river = sim.game.board.get(plot).unwrap().river;
    *sim.game.board.get_mut(plot).unwrap() = Plot {
        river,
        owner: Some(actor),
        terrain: Terrain::Grassland,
        resource: Some("honey".into()),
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
    sim.game.players.get_mut(actor).unwrap().units.push(builder);
    for (_, p) in sim.game.players.iter_mut() {
        p.gold.set_cents(100_000);
        p.technologies
            .extend(["animal_husbandry", "mining", "sailing", "irrigation"].map(String::from));
        p.civics.insert("early_empire".into());
    }
    for id in 0..4 {
        sim.game.players.get_mut(PlayerId(id)).unwrap().met =
            (0..4).filter(|j| *j != id).map(PlayerId).collect();
    }
    for owner in [PlayerId(0), PlayerId(1), PlayerId(2)] {
        sim.game.active_player = owner;
        configuration_fixture::repair(&mut sim, owner);
    }
    sim.game.active_player = actor;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, city, builder, plot)
}
fn copies(sim: &Simulator, actor: u32, key: &str) -> i32 {
    luxury_availability(&sim.rules, &sim.game, PlayerId(actor))
        .get(key)
        .copied()
        .unwrap_or(0)
}
fn lease(key: &str) -> Terms {
    Terms {
        luxuries: [(key.into(), 1)].into(),
        ..Default::default()
    }
}
fn propose(sim: &mut Simulator, target: u32, give: Terms, receive: Terms) -> u32 {
    let id = sim.game.systems.diplomacy.offers.len() as u32;
    d::apply_checked(
        &sim.rules,
        &mut sim.game,
        PlayerId(0),
        Command::Propose {
            target: PlayerId(target),
            give,
            receive,
            duration: 10,
        },
    )
    .unwrap();
    id
}
fn accept(sim: &mut Simulator, target: u32, id: u32) {
    d::apply_checked(
        &sim.rules,
        &mut sim.game,
        PlayerId(target),
        Command::Respond {
            offer: id,
            accept: true,
        },
    )
    .unwrap();
}
fn improve(sim: &mut Simulator, builder: UnitId) {
    sim.execute(
        PlayerId(0),
        EngineCommand::ImproveTile {
            builder,
            plot: sim.game.units.get(builder).unwrap().plot,
            improvement: "camp".into(),
        },
    )
    .unwrap();
}
#[test]
fn honey_build_connects_amenities_trade_and_expiry_without_accumulation() {
    let (mut sim, city, builder, _) = fixture();
    let importer = PlayerId(1);
    sim.game.active_player = importer;
    let settle = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|command| matches!(command, EngineCommand::FoundCity { .. }))
        .unwrap();
    sim.execute(importer, settle).unwrap();
    let imported_city = sim.game.players.get(importer).unwrap().cities[0];
    sim.game.active_player = PlayerId(0);
    assert_eq!(copies(&sim, 0, "honey"), 0);
    improve(&mut sim, builder);
    assert_eq!(copies(&sim, 0, "honey"), 1);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 1);
    assert!(
        !sim.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .resources
            .contains_key("honey")
    );
    let families = sim
        .player_view()
        .unwrap()
        .diplomatic_peer_options(PlayerId(1));
    let options = families
        .iter()
        .find_map(|f| match &f.choices {
            c6_sim::action_space::ActionFamily::NegotiatedDeal(deal)
                if deal.target == PlayerId(1) =>
            {
                Some(deal)
            }
            _ => None,
        })
        .unwrap();
    assert!(matches!(
        options.give.luxuries["honey"].maximum,
        c6_sim::action_space::Knowledge::Known(1)
    ));
    assert!(matches!(
        options.receive.luxuries["honey"].maximum,
        c6_sim::action_space::Knowledge::Unknown
    ));
    let id = propose(&mut sim, 1, lease("honey"), Terms::default());
    assert_eq!(
        luxury_export_capacity(&sim.rules, &sim.game, PlayerId(0))["honey"],
        1
    );
    accept(&mut sim, 1, id);
    assert_eq!((copies(&sim, 0, "honey"), copies(&sim, 1, "honey")), (0, 1));
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 0);
    assert_eq!(
        query::luxury_amenities(&sim.rules, &sim.game, imported_city),
        1
    );
    assert!(
        !sim.game
            .players
            .get(PlayerId(1))
            .unwrap()
            .resources
            .contains_key("honey")
    );
    assert!(
        d::validate(
            &sim.rules,
            &sim.game,
            PlayerId(1),
            &Command::Propose {
                target: PlayerId(2),
                give: lease("honey"),
                receive: Terms::default(),
                duration: 10
            }
        )
        .is_err()
    );
    sim.game.turn += 29;
    assert_eq!((copies(&sim, 0, "honey"), copies(&sim, 1, "honey")), (0, 1));
    super::owner_activation::next_activation(&mut sim, PlayerId(0));
    assert_eq!((copies(&sim, 0, "honey"), copies(&sim, 1, "honey")), (1, 0));
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 1);
    assert_eq!(
        query::luxury_amenities(&sim.rules, &sim.game, imported_city),
        0
    );
}

#[test]
fn a_city_does_not_carry_its_luxury_awards_into_a_transfer() {
    let (mut sim, city, _, _) = fixture();
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .resources
        .insert("toys".into(), 2);
    let offer = propose(&mut sim, 2, lease("toys"), Terms::default());
    accept(&mut sim, 2, offer);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 1);

    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(1)).unwrap();
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 0);
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(0)).unwrap();
    assert_eq!(copies(&sim, 0, "toys"), 1);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 0);
}

#[test]
fn losing_a_citys_resource_can_assign_a_luxury_award_to_the_departing_city() {
    let (mut sim, departing, builder, _) = fixture();
    let owner = PlayerId(0);
    let recipient = PlayerId(1);
    let plots: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&plot| {
            sim.game
                .board
                .get(plot)
                .is_some_and(|tile| tile.owner.is_none())
        })
        .take(4)
        .collect();
    assert_eq!(plots.len(), 4);
    let mut survivors = Vec::new();
    for plot in plots {
        let city = sim.game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            population: 1,
            loyalty: 100,
            territory: [plot].into(),
            ..City::default()
        });
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.city = Some(city);
        tile.resource = None;
        sim.game.players.get_mut(owner).unwrap().cities.push(city);
        survivors.push(city);
    }
    sim.game.cities.get_mut(departing).unwrap().population = 15;
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .resources
        .insert("diamonds".into(), 1);
    improve(&mut sim, builder);
    assert_eq!(copies(&sim, owner.0, "honey"), 1);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, departing), 2);

    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, departing, recipient).unwrap();
    assert_eq!(copies(&sim, owner.0, "honey"), 0);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, departing), 1);
    let retained: i32 = survivors
        .into_iter()
        .map(|city| query::luxury_amenities(&sim.rules, &sim.game, city))
        .sum();
    assert_eq!(retained, 3);
}
#[test]
fn overlapping_pending_offers_recheck_supply_on_acceptance_without_double_spending() {
    let (mut sim, _, builder, _) = fixture();
    improve(&mut sim, builder);
    let first = propose(&mut sim, 1, lease("honey"), Terms::default());
    let second = propose(&mut sim, 2, lease("honey"), Terms::default());
    assert_eq!(
        luxury_export_capacity(&sim.rules, &sim.game, PlayerId(0))["honey"],
        1
    );
    accept(&mut sim, 1, first);
    accept(&mut sim, 2, second);
    assert_eq!(
        sim.game.systems.diplomacy.offers[second as usize].outcome,
        Some(d::OfferOutcome::Unavailable)
    );
    assert_eq!(
        (
            copies(&sim, 0, "honey"),
            copies(&sim, 1, "honey"),
            copies(&sim, 2, "honey")
        ),
        (0, 1, 0)
    );
}
#[test]
fn stale_acceptance_and_whole_agreement_cancellation_keep_completed_transfers_and_unrelated_deals()
{
    let (mut sim, _, builder, plot) = authored_lease_fixture();
    improve(&mut sim, builder);
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .resources
        .insert("silk".into(), 1);
    let honey = propose(
        &mut sim,
        1,
        lease("honey"),
        Terms {
            gold: 100,
            gold_per_turn: 10,
            ..Default::default()
        },
    );
    accept(&mut sim, 1, honey);
    let silk = propose(&mut sim, 1, lease("silk"), Terms::default());
    accept(&mut sim, 1, silk);
    assert_ne!(honey, silk);
    let snapshot = sim.snapshot_json().unwrap();
    let mut aliased: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    aliased["game"]["systems"]["diplomacy"]["treaties"][2]["agreement"] = honey.into();
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &aliased.to_string()).is_err());
    assert!(
        sim.game
            .systems
            .diplomacy
            .treaties
            .iter()
            .all(|t| t.until == sim.game.turn + 10)
    );
    let gold = sim.game.players.get(PlayerId(0)).unwrap().gold.cents();
    sim.game
        .board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(copies(&sim, 1, "honey"), 0); // immutable reads immediately see interruption
    assert_eq!(copies(&sim, 1, "silk"), 1);
    assert!(!d::reconcile_luxury_leases(&sim.rules, &mut sim.game).is_empty());
    assert_eq!(sim.game.systems.diplomacy.treaties.len(), 2);
    assert!(
        sim.game
            .systems
            .diplomacy
            .treaties
            .iter()
            .all(|t| t.agreement == silk)
    );
    assert_eq!(
        sim.game.players.get(PlayerId(0)).unwrap().gold.cents(),
        gold
    );
    sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::from_whole(2);
    sim.execute(PlayerId(0), EngineCommand::RepairTile { builder })
        .unwrap();
    assert_eq!((copies(&sim, 0, "honey"), copies(&sim, 1, "honey")), (1, 0));
    let stale = propose(
        &mut sim,
        2,
        lease("honey"),
        Terms {
            gold: 500,
            ..Default::default()
        },
    );
    sim.game
        .board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    let before = sim.game.players.get(PlayerId(2)).unwrap().gold.cents();
    accept(&mut sim, 2, stale);
    assert_eq!(
        sim.game.systems.diplomacy.offers[stale as usize].outcome,
        Some(d::OfferOutcome::Unavailable)
    );
    assert_eq!(
        sim.game.players.get(PlayerId(2)).unwrap().gold.cents(),
        before
    );
    assert!(
        sim.game
            .players
            .iter()
            .all(|(_, p)| p.resources.values().all(|n| *n >= 0))
    );
}
#[test]
fn metadata_terrain_pillage_capture_reveal_and_covered_sources() {
    let (mut sim, city, _, plot) = fixture();
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    assert_eq!(copies(&sim, 0, "honey"), 0);
    tile_mut(&mut sim, plot).improvement.as_mut().unwrap().kind = "camp".into();
    assert_eq!(copies(&sim, 0, "honey"), 1);
    let tile = tile_mut(&mut sim, plot);
    tile.road = c6_sim::RouteTier::Ancient;
    tile.route_pillaged = true;
    assert_eq!(copies(&sim, 0, "honey"), 1);
    tile_mut(&mut sim, plot)
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(copies(&sim, 0, "honey"), 0);
    tile_mut(&mut sim, plot)
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = false;
    tile_mut(&mut sim, plot).owner = Some(PlayerId(1));
    assert_eq!((copies(&sim, 0, "honey"), copies(&sim, 1, "honey")), (0, 1));
    tile_mut(&mut sim, plot).resource = Some("amber".into());
    tile_mut(&mut sim, plot).terrain = Terrain::Coast;
    tile_mut(&mut sim, plot).improvement.as_mut().unwrap().kind = "mine".into();
    assert_eq!(copies(&sim, 1, "amber"), 0);
    tile_mut(&mut sim, plot).improvement.as_mut().unwrap().kind = "fishing_boats".into();
    assert_eq!(copies(&sim, 1, "amber"), 1);
    tile_mut(&mut sim, plot).improvement = None;
    tile_mut(&mut sim, plot).city = Some(city);
    assert_eq!(copies(&sim, 1, "amber"), 1);
    Arc::make_mut(&mut sim.rules)
        .resources
        .get_mut("amber")
        .unwrap()
        .reveal_technology = Some("radio".into());
    assert_eq!(copies(&sim, 1, "amber"), 0);
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .technologies
        .insert("radio".into());
    assert_eq!(copies(&sim, 1, "amber"), 1);
}
fn tile_mut(sim: &mut Simulator, plot: PlotId) -> &mut Plot {
    sim.game.board.get_mut(plot).unwrap()
}
#[test]
fn snapshot_roundtrip_and_queries_preserve_grants_contracts_and_rng() {
    let (mut sim, _, builder, _) = fixture();
    improve(&mut sim, builder);
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .resources
        .insert("cosmetics".into(), 2);
    let id = propose(&mut sim, 1, lease("cosmetics"), Terms::default());
    accept(&mut sim, 1, id);
    let before = sim.snapshot_json().unwrap();
    let loaded = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    assert_eq!(loaded.snapshot_json().unwrap(), before);
    assert_eq!(copies(&loaded, 0, "cosmetics"), 1);
    assert_eq!(copies(&loaded, 1, "cosmetics"), 1);
    for actor in [PlayerId(0), PlayerId(1)] {
        let _ = luxury_availability(&sim.rules, &sim.game, actor);
        let _ = domestic_luxuries(&sim.rules, &sim.game, actor);
    }
    let view = sim.player_view().unwrap();
    let peer = if view.player() == PlayerId(0) {
        PlayerId(1)
    } else {
        PlayerId(0)
    };
    let _ = view.diplomatic_peer_options(peer);
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let mut bad: serde_json::Value = serde_json::from_str(&before).unwrap();
    bad["game"]["systems"]["diplomacy"]["treaties"][0]["agreement"] = 999.into();
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &bad.to_string()).is_err());
}
#[test]
fn war_cleanup_releases_imports_without_mutating_domestic_resources() {
    let (mut sim, _, builder, _) = fixture();
    improve(&mut sim, builder);
    let id = propose(&mut sim, 1, lease("honey"), Terms::default());
    accept(&mut sim, 1, id);
    d::enact_war_obligation(&mut sim.game, PlayerId(0), PlayerId(1)).unwrap();
    assert_eq!((copies(&sim, 0, "honey"), copies(&sim, 1, "honey")), (0, 1));
    super::owner_activation::next_activation(&mut sim, PlayerId(0));
    assert_eq!((copies(&sim, 0, "honey"), copies(&sim, 1, "honey")), (1, 0));
    assert!(
        sim.game
            .players
            .iter()
            .all(|(_, p)| !p.resources.contains_key("honey"))
    );
}

#[test]
fn manufactured_great_person_grant_is_independent_and_lease_safe() {
    use c6_sim::culture::{self, Person, PersonLocation, Target};
    let (mut sim, city, _, _) = fixture();
    let plot = sim.game.cities.get(city).unwrap().plot;
    let district = sim.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::CommercialHub,
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    let def = culture::roster()
        .iter()
        .find(|d| d.id == "helena_rubinstein")
        .unwrap();
    let id = sim.game.systems.culture.people.len() as u32;
    sim.game.systems.culture.people.push(Person {
        definition: def.id.as_str().into(),
        owner: PlayerId(0),
        charges: culture::definition_charges(def),
        location: PersonLocation::OnMap {
            embarked: false,
            plot,
            movement: MovementPoints::from_whole(4),
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    let command = culture::Command::Activate {
        person: id,
        target: Target::City(city),
    };
    culture::validate(&sim.rules, &sim.game, PlayerId(0), &command).unwrap();
    culture::apply(&sim.rules, &mut sim.game, PlayerId(0), command);
    assert_eq!(copies(&sim, 0, "cosmetics"), 2);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 1);
    let id = propose(&mut sim, 1, lease("cosmetics"), Terms::default());
    accept(&mut sim, 1, id);
    assert_eq!(copies(&sim, 0, "cosmetics"), 1);
    assert_eq!(
        sim.game.players.get(PlayerId(0)).unwrap().resources["cosmetics"],
        2
    );
    sim.game.districts.remove(district);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .retain(|&id| id != district);
    sim.game.turn += 29;
    super::owner_activation::next_activation(&mut sim, PlayerId(0));
    assert_eq!(copies(&sim, 0, "cosmetics"), 2);
}

#[test]
fn city_state_amenities_require_real_connection_and_do_not_create_export_stock() {
    let (mut sim, city, _, plot) = fixture();
    let cs = PlayerId(3);
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .envoys
        .insert(cs, 3);
    tile_mut(&mut sim, plot).owner = Some(cs);
    tile_mut(&mut sim, plot).improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    assert!(!d::amenity_resource_keys(&sim.rules, &sim.game, PlayerId(0)).contains("honey"));
    tile_mut(&mut sim, plot).improvement.as_mut().unwrap().kind = "camp".into();
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .envoys
        .remove(&cs);
    d::grant_envoys(&sim.rules, &mut sim.game, PlayerId(0), cs, 3);
    assert!(d::amenity_resource_keys(&sim.rules, &sim.game, PlayerId(0)).contains("honey"));
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 1);
    assert_eq!(
        luxury_export_capacity(&sim.rules, &sim.game, PlayerId(0)).get("honey"),
        None
    );
    tile_mut(&mut sim, plot)
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert!(!d::amenity_resource_keys(&sim.rules, &sim.game, PlayerId(0)).contains("honey"));
}

#[test]
fn own_projection_never_discloses_foreign_inventory_or_changes_from_hidden_stock() {
    let (mut sim, _, builder, _) = fixture();
    improve(&mut sim, builder);
    let choices = |sim: &Simulator| {
        let view = sim.player_view().unwrap();
        assert_eq!(view.player(), PlayerId(0));
        let families = view.diplomatic_peer_options(PlayerId(1));
        let options = families
            .iter()
            .find_map(|family| match &family.choices {
                c6_sim::action_space::ActionFamily::NegotiatedDeal(deal) => Some(deal),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            options.receive.luxuries["cosmetics"].maximum,
            c6_sim::action_space::Knowledge::Unknown
        );
        families
    };
    let before = serde_json::to_value(choices(&sim)).unwrap();
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .resources
        .insert("cosmetics".into(), 99);
    let after = serde_json::to_value(choices(&sim)).unwrap();
    assert_eq!(before, after);
}

#[test]
fn engine_source_removal_cancels_bilateral_installments_before_next_decision() {
    let (mut sim, _, builder, _) = authored_lease_fixture();
    improve(&mut sim, builder);
    let agreement = propose(
        &mut sim,
        1,
        lease("honey"),
        Terms {
            gold_per_turn: 10,
            ..Default::default()
        },
    );
    accept(&mut sim, 1, agreement);
    sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::from_whole(2);
    sim.execute(PlayerId(0), EngineCommand::RemoveImprovement { builder })
        .unwrap();
    assert!(
        !sim.game
            .systems
            .diplomacy
            .treaties
            .iter()
            .any(|t| t.agreement == agreement)
    );
    assert_eq!(copies(&sim, 1, "honey"), 0);
    let gold = sim.game.players.get(PlayerId(0)).unwrap().gold.cents();
    sim.game.turn += 1;
    d::on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.game.players.get(PlayerId(0)).unwrap().gold.cents(),
        gold
    );
}

#[test]
fn aztec_combat_uses_domestic_physical_types_independently_of_exports_and_grants() {
    let (mut sim, _, builder, plot) = fixture();
    improve(&mut sim, builder);
    let player = sim.game.players.get_mut(PlayerId(0)).unwrap();
    player.civilization = "aztec".into();
    player.leader = "montezuma".into();
    let unit = sim.game.units.insert(Unit {
        owner: PlayerId(0),
        plot,
        kind: "warrior".into(),
        hp: 100,
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .push(unit);
    let strength = |sim: &Simulator| {
        c6_sim::civilization::complete::strength(&sim.rules, &sim.game, unit, None, true, plot)
    };
    let connected = strength(&sim);
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .resources
        .insert("cosmetics".into(), 2);
    assert_eq!(strength(&sim), connected);
    let id = propose(&mut sim, 1, lease("honey"), Terms::default());
    accept(&mut sim, 1, id);
    assert_eq!(strength(&sim), connected);
    tile_mut(&mut sim, plot)
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(strength(&sim), connected - 1);
}

#[test]
fn interrupted_leases_keep_actual_acceptance_order_when_proposals_are_reversed() {
    let (mut sim, city, builder, plot) = authored_lease_fixture();
    improve(&mut sim, builder);
    let center = sim.game.cities.get(city).unwrap().plot;
    let second = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&id| {
            id != plot
                && id != center
                && sim
                    .game
                    .board
                    .get(id)
                    .is_some_and(|t| t.owner == Some(PlayerId(0)) && t.district.is_none())
        })
        .unwrap();
    let tile = tile_mut(&mut sim, second);
    tile.terrain = Terrain::Grassland;
    tile.feature = None;
    tile.resource = Some("honey".into());
    tile.improvement = Some(Improvement {
        kind: "camp".into(),
        pillaged: false,
    });
    assert_eq!(copies(&sim, 0, "honey"), 2);
    let proposed_first = propose(&mut sim, 1, lease("honey"), Terms::default());
    let proposed_second = propose(&mut sim, 2, lease("honey"), Terms::default());
    accept(&mut sim, 2, proposed_second);
    accept(&mut sim, 1, proposed_first);
    assert_eq!(
        sim.game.systems.diplomacy.treaties[0].agreement,
        proposed_second
    );
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    tile_mut(&mut sim, plot)
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!((copies(&sim, 1, "honey"), copies(&sim, 2, "honey")), (0, 1));
    d::reconcile_luxury_leases(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.systems.diplomacy.treaties.len(), 2);
    assert!(
        sim.game
            .systems
            .diplomacy
            .treaties
            .iter()
            .all(|t| t.agreement == proposed_second)
    );
}

#[test]
fn reciprocal_luxury_leases_accept_mixed_catalogs_and_named_balances() {
    let (mut sim, _, builder, plot) = authored_lease_fixture();
    improve(&mut sim, builder);
    let (owner, partner) = (PlayerId(0), PlayerId(1));
    let custom = "authored_honey";
    let honey = sim.rules.resources["honey"].clone();
    Arc::make_mut(&mut sim.rules)
        .resources
        .insert(custom.into(), honey);
    tile_mut(&mut sim, plot).resource = Some(custom.into());
    sim.game.players.get_mut(owner).unwrap().resources.extend([
        (custom.into(), i32::MAX),
        ("cosmetics".into(), 1),
        ("honey".into(), -2),
    ]);
    sim.game.players.get_mut(partner).unwrap().resources =
        serde_json::from_value(serde_json::json!({"honey": 1})).unwrap();

    assert_eq!(connected_luxuries(&sim.rules, &sim.game, owner)[custom], 1);
    let domestic = domestic_luxuries(&sim.rules, &sim.game, owner);
    assert_eq!(domestic[custom], i32::MAX);
    assert!(!domestic.contains_key("honey"));
    let mut give = lease(custom);
    give.luxuries.insert("cosmetics".into(), 1);
    let agreement = propose(&mut sim, partner.0, give, lease("honey"));
    accept(&mut sim, partner.0, agreement);
    let check = |sim: &Simulator| {
        assert_eq!(copies(sim, owner.0, "honey"), 1);
        assert_eq!(copies(sim, partner.0, custom), 1);
        assert_eq!(copies(sim, partner.0, "cosmetics"), 1);
        assert_eq!(
            luxury_export_capacity(&sim.rules, &sim.game, owner)[custom],
            i32::MAX - 1
        );
        assert_eq!(
            luxury_export_capacity(&sim.rules, &sim.game, partner)["honey"],
            0
        );
    };
    check(&sim);
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .resources
        .remove("honey");
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    check(&restored);
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
}

#[test]
fn stock_no_cap_counts_signed_supply_after_an_export_loses_its_source() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};

    let (mut sim, city, builder, _) = fixture();
    let (owner, importer, supplier) = (PlayerId(0), PlayerId(1), PlayerId(2));
    improve(&mut sim, builder);
    let export = propose(&mut sim, importer.0, lease("honey"), Terms::default());
    accept(&mut sim, importer.0, export);

    sim.game
        .players
        .get_mut(supplier)
        .unwrap()
        .resources
        .insert("honey".into(), 1);
    let import = sim.game.systems.diplomacy.offers.len() as u32;
    d::apply_checked(
        &sim.rules,
        &mut sim.game,
        supplier,
        Command::Propose {
            target: owner,
            give: lease("honey"),
            receive: Terms::default(),
            duration: 30,
        },
    )
    .unwrap();
    accept(&mut sim, owner.0, import);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 1);

    let mut no_cap = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    no_cap.game.systems.congress.active.push(Enactment {
        resolution: Resolution::LuxuryPolicy,
        side: Side::A,
        target: Target::Resource("honey".into()),
        expires: no_cap.game.turn + 30,
    });
    for branch in [&mut sim, &mut no_cap] {
        branch.game.units.get_mut(builder).unwrap().movement = MovementPoints::from_whole(2);
        branch
            .execute(owner, EngineCommand::RemoveImprovement { builder })
            .unwrap();
        assert_eq!(copies(branch, owner.0, "honey"), 1);
        assert_eq!(copies(branch, importer.0, "honey"), 1);
    }
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 1);
    assert_eq!(
        query::luxury_amenities(&no_cap.rules, &no_cap.game, city),
        0
    );
}
