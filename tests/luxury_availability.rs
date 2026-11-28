//! Approximate public-rule luxury connections and commitments; no native parity claim.
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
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
        resource: Some(ResourceKind::Honey),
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
    sim.game.players.get_mut(actor).unwrap().units.push(builder);
    for (_, p) in sim.game.players.iter_mut() {
        p.gold.set_cents(100_000);
        p.technologies.extend([
            TechnologyId::AnimalHusbandry,
            TechnologyId::Mining,
            TechnologyId::Sailing,
            TechnologyId::Irrigation,
        ]);
        p.civics.insert(CivicId::EarlyEmpire);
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
fn copies(sim: &Simulator, actor: u32, key: ResourceKind) -> i32 {
    luxury_availability(&sim.rules, &sim.game, PlayerId(actor))
        .get(&key)
        .copied()
        .unwrap_or(0)
}
fn lease(key: ResourceKind) -> Terms {
    Terms {
        luxuries: [(key, 1)].into(),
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
            improvement: ImprovementKind::Camp,
        },
    )
    .unwrap();
}

#[test]
fn a_city_does_not_carry_its_luxury_awards_into_a_transfer() {
    let (mut sim, city, _, _) = fixture();
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .resources
        .insert(ResourceKind::Toys, 2);
    let offer = propose(&mut sim, 2, lease(ResourceKind::Toys), Terms::default());
    accept(&mut sim, 2, offer);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 1);

    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(1)).unwrap();
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 0);
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(0)).unwrap();
    assert_eq!(copies(&sim, 0, ResourceKind::Toys), 1);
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
        .insert(ResourceKind::Diamonds, 1);
    improve(&mut sim, builder);
    assert_eq!(copies(&sim, owner.0, ResourceKind::Honey), 1);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, departing), 2);

    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, departing, recipient).unwrap();
    assert_eq!(copies(&sim, owner.0, ResourceKind::Honey), 0);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, departing), 1);
    let retained: i32 = survivors
        .into_iter()
        .map(|city| query::luxury_amenities(&sim.rules, &sim.game, city))
        .sum();
    assert_eq!(retained, 3);
}
#[test]
fn metadata_terrain_pillage_capture_reveal_and_covered_sources() {
    let (mut sim, city, _, plot) = fixture();
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    assert_eq!(copies(&sim, 0, ResourceKind::Honey), 0);
    tile_mut(&mut sim, plot).improvement.as_mut().unwrap().kind = ImprovementKind::Camp;
    assert_eq!(copies(&sim, 0, ResourceKind::Honey), 1);
    let tile = tile_mut(&mut sim, plot);
    tile.road = c6_sim::RouteTier::Ancient;
    tile.route_pillaged = true;
    assert_eq!(copies(&sim, 0, ResourceKind::Honey), 1);
    tile_mut(&mut sim, plot)
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(copies(&sim, 0, ResourceKind::Honey), 0);
    tile_mut(&mut sim, plot)
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = false;
    tile_mut(&mut sim, plot).owner = Some(PlayerId(1));
    assert_eq!(
        (
            copies(&sim, 0, ResourceKind::Honey),
            copies(&sim, 1, ResourceKind::Honey)
        ),
        (0, 1)
    );
    tile_mut(&mut sim, plot).resource = Some(ResourceKind::Amber);
    tile_mut(&mut sim, plot).terrain = Terrain::Coast;
    tile_mut(&mut sim, plot).improvement.as_mut().unwrap().kind = ImprovementKind::Mine;
    assert_eq!(copies(&sim, 1, ResourceKind::Amber), 0);
    tile_mut(&mut sim, plot).improvement.as_mut().unwrap().kind = ImprovementKind::FishingBoats;
    assert_eq!(copies(&sim, 1, ResourceKind::Amber), 1);
    tile_mut(&mut sim, plot).improvement = None;
    tile_mut(&mut sim, plot).city = Some(city);
    assert_eq!(copies(&sim, 1, ResourceKind::Amber), 1);
    Arc::make_mut(&mut sim.rules)
        .resources
        .get_mut(ResourceKind::Amber)
        .unwrap()
        .reveal_technology = Some(TechnologyId::Radio);
    assert_eq!(copies(&sim, 1, ResourceKind::Amber), 0);
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .technologies
        .insert(TechnologyId::Radio);
    assert_eq!(copies(&sim, 1, ResourceKind::Amber), 1);
}
fn tile_mut(sim: &mut Simulator, plot: PlotId) -> &mut Plot {
    sim.game.board.get_mut(plot).unwrap()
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
        .find(|d| d.id == c6_sim::culture::PersonDefId::HelenaRubinstein)
        .unwrap();
    let id = sim.game.systems.culture.people.len() as u32;
    sim.game.systems.culture.people.push(Person {
        definition: def.id,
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
    assert_eq!(copies(&sim, 0, ResourceKind::Cosmetics), 2);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 1);
    let id = propose(
        &mut sim,
        1,
        lease(ResourceKind::Cosmetics),
        Terms::default(),
    );
    accept(&mut sim, 1, id);
    assert_eq!(copies(&sim, 0, ResourceKind::Cosmetics), 1);
    assert_eq!(
        sim.game.players.get(PlayerId(0)).unwrap().resources[ResourceKind::Cosmetics],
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
    assert_eq!(copies(&sim, 0, ResourceKind::Cosmetics), 2);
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
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    assert!(
        !d::amenity_resource_keys(&sim.rules, &sim.game, PlayerId(0))
            .contains(&ResourceKind::Honey)
    );
    tile_mut(&mut sim, plot).improvement.as_mut().unwrap().kind = ImprovementKind::Camp;
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .envoys
        .remove(&cs);
    d::grant_envoys(&sim.rules, &mut sim.game, PlayerId(0), cs, 3);
    assert!(
        d::amenity_resource_keys(&sim.rules, &sim.game, PlayerId(0)).contains(&ResourceKind::Honey)
    );
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, city), 1);
    assert_eq!(
        luxury_export_capacity(&sim.rules, &sim.game, PlayerId(0)).get(&ResourceKind::Honey),
        None
    );
    tile_mut(&mut sim, plot)
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert!(
        !d::amenity_resource_keys(&sim.rules, &sim.game, PlayerId(0))
            .contains(&ResourceKind::Honey)
    );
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
            options.receive.luxuries[&ResourceKind::Cosmetics].maximum,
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
        .insert(ResourceKind::Cosmetics, 99);
    let after = serde_json::to_value(choices(&sim)).unwrap();
    assert_eq!(before, after);
}

#[test]
fn aztec_combat_uses_domestic_physical_types_independently_of_exports_and_grants() {
    let (mut sim, _, builder, plot) = fixture();
    improve(&mut sim, builder);
    let player = sim.game.players.get_mut(PlayerId(0)).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Aztec));
    player.leader = Some(LeaderKind::Montezuma);
    let unit = sim.game.units.insert(Unit {
        owner: PlayerId(0),
        plot,
        kind: UnitKind::Warrior,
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
        .insert(ResourceKind::Cosmetics, 2);
    assert_eq!(strength(&sim), connected);
    let id = propose(&mut sim, 1, lease(ResourceKind::Honey), Terms::default());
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
fn registered_leases_keep_acceptance_order_and_remain_active_after_source_loss() {
    let (mut sim, city, builder, plot) = fixture();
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
    tile.resource = Some(ResourceKind::Honey);
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Camp,
        pillaged: false,
    });
    assert_eq!(copies(&sim, 0, ResourceKind::Honey), 2);
    let proposed_first = propose(&mut sim, 1, lease(ResourceKind::Honey), Terms::default());
    let proposed_second = propose(&mut sim, 2, lease(ResourceKind::Honey), Terms::default());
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
    assert_eq!(
        (
            copies(&sim, 1, ResourceKind::Honey),
            copies(&sim, 2, ResourceKind::Honey)
        ),
        (1, 1)
    );
    assert!(d::reconcile_luxury_leases(&sim.rules, &mut sim.game).is_empty());
    let treaties = &sim.game.systems.diplomacy.treaties;
    assert_eq!(treaties.len(), 4);
    assert_eq!(treaties[0].agreement, proposed_second);
    assert!(
        treaties
            .iter()
            .any(|treaty| treaty.agreement == proposed_first)
    );
}

#[test]
fn reciprocal_luxury_leases_accept_stock_and_loaded_balances() {
    let (mut sim, _, builder, plot) = fixture();
    improve(&mut sim, builder);
    let (owner, partner) = (PlayerId(0), PlayerId(1));
    let custom = ResourceKind::Olives;
    let honey = sim.rules.resources[ResourceKind::Honey].clone();
    Arc::make_mut(&mut sim.rules)
        .resources
        .insert(custom, honey);
    tile_mut(&mut sim, plot).resource = Some(custom);
    sim.game.players.get_mut(owner).unwrap().resources.extend([
        (custom, i32::MAX),
        (ResourceKind::Cosmetics, 1),
        (ResourceKind::Honey, -2),
    ]);
    sim.game.players.get_mut(partner).unwrap().resources =
        serde_json::from_value(serde_json::json!({"honey": 1})).unwrap();

    assert_eq!(connected_luxuries(&sim.rules, &sim.game, owner)[&custom], 1);
    let domestic = domestic_luxuries(&sim.rules, &sim.game, owner);
    assert_eq!(domestic[&custom], i32::MAX);
    assert!(!domestic.contains_key(&ResourceKind::Honey));
    let mut give = lease(custom);
    give.luxuries.insert(ResourceKind::Cosmetics, 1);
    let agreement = propose(&mut sim, partner.0, give, lease(ResourceKind::Honey));
    accept(&mut sim, partner.0, agreement);
    let check = |sim: &Simulator| {
        assert_eq!(copies(sim, owner.0, ResourceKind::Honey), 1);
        assert_eq!(copies(sim, partner.0, custom), 1);
        assert_eq!(copies(sim, partner.0, ResourceKind::Cosmetics), 1);
        assert_eq!(
            luxury_export_capacity(&sim.rules, &sim.game, owner)[&custom],
            i32::MAX - 1
        );
        assert_eq!(
            luxury_export_capacity(&sim.rules, &sim.game, partner)[&ResourceKind::Honey],
            0
        );
    };
    check(&sim);
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .resources
        .remove(ResourceKind::Honey);
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    check(&restored);
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
}
