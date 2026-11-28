//! Government Plaza construction, policy availability and ownership transitions.
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command, Simulator,
    culture::{Slot, Work, WorkKind},
    engine,
    ids::*,
    model::*,
    ordinary_content, production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;
const ACTOR: PlayerId = PlayerId(0);

fn fixture(mut rules: Ruleset) -> (Simulator, CityId, PlotId) {
    rules
        .technologies
        .get_mut(&ResearchKey::Technology(TechnologyId::Pottery))
        .unwrap()
        .cost = 1_000_000;
    rules
        .civics
        .get_mut(&ResearchKey::Civic(CivicId::CodeOfLaws))
        .unwrap()
        .cost = 1_000_000;
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            victory_conditions: VictoryConditions::from_enabled(
                VictoryKind::ALL
                    .into_iter()
                    .filter(|&kind| kind != VictoryKind::Domination),
            ),
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = Simulator::new(Arc::new(rules), game).unwrap();
    crate::founding::found_first_city(&mut s, ACTOR);
    let city = s.game.players.get(ACTOR).unwrap().cities[0];
    let center = s.game.cities.get(city).unwrap().plot;
    let neighbors = s.game.board.neighbors(center);
    for plot in &neighbors {
        s.game.cities.get_mut(city).unwrap().territory.insert(*plot);
        let tile = s.game.board.get_mut(*plot).unwrap();
        tile.owner = Some(ACTOR);
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.hills = false;
        tile.resource = None;
        tile.improvement = None;
    }
    s.game.cities.get_mut(city).unwrap().population = 10;
    for (_, p) in s.game.players.iter_mut() {
        p.gold.set_cents(1_000_000);
        p.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        p.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    unlock(&mut s, CivicId::StateWorkforce);
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    (s, city, neighbors[0])
}
fn adopt(s: &mut Simulator, key: GovernmentKind) {
    if let Some(civic) = &s.rules.governments[key].requirements.civic {
        let civic = civic.clone();
        unlock(s, civic);
    }
    // Fixture adoptions build the comparison state without settling a world turn.
    let player = s.game.players.get_mut(ACTOR).unwrap();
    player.free_configuration = true;
    player.last_government_adoption_turn = None;
    s.execute(ACTOR, Command::SetGovernment { government: key })
        .unwrap();
    configuration_fixture::repair(s, s.game.active_player);
}
fn order(s: &mut Simulator, city: CityId, item: Production) {
    let description = format!("{item:?}");
    configuration_fixture::repair(s, s.game.active_player);
    s.execute(
        ACTOR,
        Command::SetProduction {
            city,
            production: item,
        },
    )
    .unwrap_or_else(|e| panic!("{description}: {e:?}; {:?}", s.game.cities.get(city)));
}
fn unlock(s: &mut Simulator, civic: CivicId) {
    let p = s.game.players.get_mut(ACTOR).unwrap();
    p.civics.insert(civic);
    p.civic_research.investments.remove(&civic.into());
}
fn flush(s: &mut Simulator, city: CityId) {
    let key = if s.game.cities.get(city).unwrap().production
        == Some(Production::Unit(UnitKind::Scout.into()))
    {
        UnitKind::Builder
    } else {
        UnitKind::Scout
    };
    order(s, city, Production::Unit(key.into()));
}
fn complete(s: &mut Simulator, city: CityId, item: Production) {
    order(s, city, item.clone());
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut vec![]
    ));
    flush(s, city);
}
fn plaza(s: &mut Simulator, city: CityId, plot: PlotId) -> DistrictId {
    complete(
        s,
        city,
        Production::District {
            kind: DistrictKind::GovernmentPlaza,
            plot,
            layout: Default::default(),
        },
    );
    s.game.board.get(plot).unwrap().district.unwrap()
}
fn cards(s: &Simulator) -> Vec<PolicyKind> {
    s.game
        .systems
        .ordinary_content
        .legacy_cards
        .get(&ACTOR)
        .map(|s| s.iter().cloned().collect())
        .unwrap_or_default()
}
fn assert_roundtrip(s: &Simulator) {
    let json = s.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    assert_eq!(json, restored.snapshot_json().unwrap());
}

#[test]
fn restored_old_plaza_title_tiers_preserve_prior_claims() {
    use ordinary_content::PlazaTitleSource;
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, GovernmentKind::Oligarchy);
    plaza(&mut s, city, plot);
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::AncestralHall),
    );

    let old_titles = [(ACTOR, 0), (ACTOR, 1)];
    let mut saved: serde_json::Value = serde_json::from_str(&s.snapshot_json().unwrap()).unwrap();
    let state = saved["game"]["systems"]["ordinary_content"]
        .as_object_mut()
        .unwrap();
    state.remove("government_plaza_title_sources");
    state.insert(
        "government_plaza_titles".into(),
        serde_json::to_value(old_titles).unwrap(),
    );
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &saved.to_string()).unwrap();
    assert_eq!(
        restored
            .game
            .systems
            .ordinary_content
            .government_plaza_titles,
        old_titles.into()
    );
    assert!(
        restored
            .game
            .systems
            .ordinary_content
            .government_plaza_title_sources
            .is_empty()
    );
    assert_eq!(restored.game.players.get(ACTOR).unwrap().governor_titles, 2);
    assert_roundtrip(&restored);

    for recipient in [PlayerId(1), ACTOR] {
        engine::transfer_city(&restored.rules, &mut restored.game, city, recipient).unwrap();
    }
    flush(&mut restored, city);
    adopt(&mut restored, GovernmentKind::Monarchy);
    plaza(&mut restored, city, plot);
    complete(
        &mut restored,
        city,
        Production::Building(BuildingKind::AudienceChamber),
    );
    complete(
        &mut restored,
        city,
        Production::Building(BuildingKind::ForeignMinistry),
    );
    assert_eq!(restored.game.players.get(ACTOR).unwrap().governor_titles, 3);
    assert_eq!(
        restored
            .game
            .systems
            .ordinary_content
            .government_plaza_title_sources,
        [(
            ACTOR,
            PlazaTitleSource::Building(BuildingKind::ForeignMinistry)
        )]
        .into()
    );
    assert_roundtrip(&restored);
}

#[test]
fn aliases_and_queens_bibliotheque_share_definition_owned_tiers() {
    let mut rules = Ruleset::stock();
    let mut government = rules.governments[GovernmentKind::Monarchy].clone();
    government.requirements = Default::default();
    rules
        .governments
        .insert(GovernmentKind::Theocracy, government);
    let mut card = rules.policies[PolicyKind::GovMonarchy].clone();
    card.eligibility.legacy_government = Some(GovernmentKind::Theocracy);
    rules.policies.insert(PolicyKind::GovCommunism, card);
    for (key, replaces) in [
        (BuildingKind::Grove, BuildingKind::ForeignMinistry),
        (BuildingKind::Sanctuary, BuildingKind::Grove),
    ] {
        let definition = rules.buildings[replaces].clone();
        rules.buildings.insert(key.into(), definition);
        rules.unique_content.buildings.insert(
            key.into(),
            c6_sim::civilization::UniqueBuilding {
                replaces: Some(replaces.into()),
                constructible: true,
                civilization: None,
                leader: None,
            },
        );
    }
    let (mut s, city, plot) = fixture(rules);
    adopt(&mut s, GovernmentKind::Autocracy);
    plaza(&mut s, city, plot);
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::AncestralHall),
    );
    assert!(
        query::can_produce(
            &s.rules,
            &s.game,
            city,
            &Production::Building(BuildingKind::Sanctuary)
        )
        .is_err()
    );
    adopt(&mut s, GovernmentKind::Theocracy);
    complete(&mut s, city, Production::Building(BuildingKind::Sanctuary));
    assert!(cards(&s).contains(&PolicyKind::GovCommunism));
    assert_roundtrip(&s);

    let (mut s, city, plot) = fixture(Ruleset::stock());
    s.game.players.get_mut(ACTOR).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Sweden));
    s.game.players.get_mut(ACTOR).unwrap().leader = Some(LeaderKind::Kristina);
    adopt(&mut s, GovernmentKind::MerchantRepublic);
    plaza(&mut s, city, plot);
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::AncestralHall),
    );
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::QueensBibliotheque),
    );
    assert_eq!(cards(&s), [PolicyKind::GovMerchantRepublic]);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, 3);

    for recipient in [PlayerId(1), ACTOR] {
        engine::transfer_city(&s.rules, &mut s.game, city, recipient).unwrap();
    }
    assert!(cards(&s).is_empty());
    flush(&mut s, city);
    plaza(&mut s, city, plot);
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::AncestralHall),
    );
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::ForeignMinistry),
    );
    assert_eq!(cards(&s), [PolicyKind::GovMerchantRepublic]);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, 4);
    assert_roundtrip(&s);
}

#[test]
fn transfer_destroys_plaza_sites_buildings_work_slots_and_pending_investments() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, GovernmentKind::Monarchy);
    let id = plaza(&mut s, city, plot);
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::AncestralHall),
    );
    assert!(
        engine::grant_building(
            &s.rules,
            &mut s.game,
            city,
            BuildingKind::QueensBibliotheque
        )
        .unwrap()
    );
    flush(&mut s, city);
    let theatre_plot = s
        .game
        .board
        .neighbors(s.game.cities.get(city).unwrap().plot)[1];
    unlock(&mut s, CivicId::DramaAndPoetry);
    complete(
        &mut s,
        city,
        Production::District {
            kind: DistrictKind::TheaterSquare,
            plot: theatre_plot,
            layout: Default::default(),
        },
    );
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::Amphitheater),
    );
    let work = |building: c6_sim::culture::SlotOwner| Work {
        name: "fixture work".into(),
        creator: "test".into(),
        kind: WorkKind::Writing,
        era: Era::Classical,
        origin: ACTOR,
        location: Slot {
            city,
            owner: building,
            index: 0,
        }
        .into(),
    };
    s.game.systems.culture.works.extend([
        work(BuildingKind::QueensBibliotheque.into()),
        work(BuildingKind::Amphitheater.into()),
    ]);
    // A paused investment also belongs to the removed physical building site.
    adopt(&mut s, GovernmentKind::Democracy);
    production::select(
        &s.rules,
        &mut s.game,
        city,
        Production::Building(BuildingKind::RoyalSociety),
    )
    .unwrap();
    flush(&mut s, city);
    let rng = serde_json::to_value(&s.game.rng).unwrap();
    let titles = s.game.players.get(ACTOR).unwrap().governor_titles;
    assert_eq!(cards(&s), [PolicyKind::GovMonarchy]);
    engine::transfer_city(&s.rules, &mut s.game, city, PlayerId(1)).unwrap();
    assert!(!s.game.districts.contains(id));
    assert_eq!(s.game.board.get(plot).unwrap().district, None);
    assert!(!s.game.cities.get(city).unwrap().districts.contains(&id));
    assert!(
        !s.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .investments
            .iter()
            .any(|e| matches!(&e.item, Production::Building(_)))
    );
    assert_eq!(s.game.systems.culture.works.len(), 2);
    assert!(s.game.systems.culture.destroyed_works.contains(&0));
    assert!(!s.game.systems.culture.destroyed_works.contains(&1));
    assert_eq!(s.game.systems.culture.works[0].origin, ACTOR);
    assert!(cards(&s).is_empty());
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, titles);
    assert_eq!(s.game.players.get(PlayerId(1)).unwrap().governor_titles, 0);
    assert_eq!(serde_json::to_value(&s.game.rng).unwrap(), rng);
    engine::transfer_city(&s.rules, &mut s.game, city, ACTOR).unwrap();
    // Trusted transfer helpers leave knowledge refresh to the next checked command.
    flush(&mut s, city);
    let next = plaza(&mut s, city, plot);
    assert_ne!(id, next);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, titles);
    assert!(s.game.systems.culture.destroyed_works.contains(&0)); // no resurrection
}

#[test]
fn agency_rebuild_grants_another_spy_and_repair_preserves_rewards() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, GovernmentKind::Monarchy);
    let id = plaza(&mut s, city, plot);
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::AncestralHall),
    );
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::IntelligenceAgency),
    );
    let spies = |s: &Simulator| {
        s.game
            .units
            .iter()
            .filter(|(_, u)| u.owner == ACTOR && u.kind == UnitKind::Spy)
            .count()
    };
    assert_eq!(spies(&s), 1);
    let titles = s.game.players.get(ACTOR).unwrap().governor_titles;
    let earned = cards(&s);
    s.game
        .districts
        .get_mut(id)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::IntelligenceAgency, true);
    complete(
        &mut s,
        city,
        Production::Repair(c6_sim::tactics::RepairTarget::Building {
            district: id,
            building: BuildingKind::IntelligenceAgency,
        }),
    );
    assert_eq!(spies(&s), 1);
    assert_eq!(cards(&s), earned);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, titles);
    // Simulate physical loss, then actual rebuilding through the production owner.
    s.game
        .districts
        .get_mut(id)
        .unwrap()
        .buildings
        .remove(BuildingKind::IntelligenceAgency);
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::IntelligenceAgency),
    );
    assert_eq!(spies(&s), 2);
    assert_eq!(cards(&s), earned);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, titles);
    assert!(
        !engine::grant_building(
            &s.rules,
            &mut s.game,
            city,
            BuildingKind::IntelligenceAgency
        )
        .unwrap()
    );
    flush(&mut s, city);
    assert_eq!(spies(&s), 2);
    assert_roundtrip(&s);
}

#[test]
fn actual_capture_removes_plaza_before_external_keep_and_liberation() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, GovernmentKind::Oligarchy);
    let id = plaza(&mut s, city, plot);
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::AncestralHall),
    );
    found_extra(&mut s, ACTOR);
    adopt(&mut s, GovernmentKind::Monarchy);
    unlock(&mut s, CivicId::Mysticism);
    configuration_fixture::select(
        &mut s,
        ACTOR,
        &[PolicyKind::GovOligarchy, PolicyKind::Inspiration],
    );
    let player = s.game.players.get_mut(ACTOR).unwrap();
    player.free_configuration = false;
    assert_eq!(player.last_policy_change_turn, Some(s.game.turn));
    let remaining = player
        .policies
        .iter()
        .filter(|&key| key != PolicyKind::GovOligarchy)
        .collect();
    let mut expected_layout = serde_json::to_value(&player.policies).unwrap();
    let slot = expected_layout["slots"][3]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|card| card.as_str() == Some("gov_oligarchy"))
        .unwrap();
    *slot = serde_json::Value::Null;
    let center = s.game.cities.get(city).unwrap().plot;
    s.game.cities.get_mut(city).unwrap().hp = 1;
    let from = s.game.board.neighbors(center)[2];
    let attacker = s.game.units.insert(Unit {
        owner: PlayerId(1),
        kind: UnitKind::Warrior,
        plot: from,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .units
        .push(attacker);
    s.game.diplomacy.relation_mut(ACTOR, PlayerId(1)).at_war = true;
    s.game.active_player = PlayerId(1);
    configuration_fixture::repair(&mut s, PlayerId(1));
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    s.execute(
        PlayerId(1),
        Command::Attack {
            mode: engine::AttackMode::Melee,
            attacker,
            target: engine::AttackTarget::City(city),
        },
    )
    .unwrap();
    assert_eq!(s.game.cities.get(city).unwrap().owner, PlayerId(1));
    assert!(!s.game.districts.contains(id));
    assert!(s.game.systems.pending_captures.contains_key(&city));
    assert!(cards(&s).is_empty());
    let former_owner = s.game.players.get(ACTOR).unwrap();
    assert_eq!(former_owner.policies, remaining);
    assert_eq!(
        serde_json::to_value(&former_owner.policies).unwrap(),
        expected_layout
    );
    assert_eq!(former_owner.last_policy_change_turn, None);
    assert!(!former_owner.free_configuration);
    let options = ordinary_content::policy_loadout(&s.rules, &s.game, ACTOR).unwrap();
    assert!(options.repair_required);
    assert_eq!(options.policy_quote.unwrap().gold_cost, 0);
    assert!(options.government_quote.is_none());
    assert!(
        ordinary_content::policy_allowed(&s.rules, &s.game, ACTOR, PolicyKind::GovOligarchy)
            .is_err()
    );
    let mut repaired = Simulator {
        rules: s.rules.clone(),
        game: s.game.clone(),
    };
    repaired.game.active_player = ACTOR;
    let policies = repaired
        .player_view()
        .unwrap()
        .policy_loadout_options()
        .unwrap()
        .unwrap()
        .first_change()
        .unwrap();
    repaired
        .execute(ACTOR, Command::SetPolicies { policies })
        .unwrap();
    assert!(
        !ordinary_content::policy_loadout(&repaired.rules, &repaired.game, ACTOR)
            .unwrap()
            .repair_required
    );
    let pending = s.snapshot_json().unwrap();
    let mut liberated = Simulator::from_snapshot_json(s.rules.clone(), &pending).unwrap();
    liberated
        .execute(
            PlayerId(1),
            Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
                city,
                disposition: c6_sim::systems::CaptureDisposition::Liberate,
            }),
        )
        .unwrap();
    assert_eq!(liberated.game.cities.get(city).unwrap().owner, ACTOR);
    assert!(!liberated.game.districts.contains(id));
    assert!(cards(&liberated).is_empty());
    assert_roundtrip(&liberated);
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &pending).unwrap();
    let command = Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
        city,
        disposition: c6_sim::systems::CaptureDisposition::Keep,
    });
    s.execute(PlayerId(1), command.clone()).unwrap();
    restored.execute(PlayerId(1), command).unwrap();
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert!(!s.game.districts.contains(id));
}

fn found_extra(s: &mut Simulator, owner: PlayerId) -> CityId {
    let plot = s
        .game
        .board
        .ids()
        .find(|p| {
            s.game
                .board
                .get(*p)
                .is_some_and(|t| t.owner.is_none() && t.city.is_none() && t.district.is_none())
                && s.game
                    .cities
                    .iter()
                    .all(|(_, c)| s.game.board.distance(c.plot, *p).is_some_and(|d| d >= 5))
                && !s.game.units.iter().any(|(_, u)| u.plot == *p)
        })
        .unwrap();
    for p in std::iter::once(plot).chain(s.game.board.neighbors(plot)) {
        let tile = s.game.board.get_mut(p).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.hills = false;
        tile.resource = None;
    }
    let settler = s.game.units.insert(Unit {
        owner,
        kind: UnitKind::Settler,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    s.game.players.get_mut(owner).unwrap().units.push(settler);
    s.game.active_player = owner;
    configuration_fixture::repair(s, owner);
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    s.execute(
        owner,
        Command::FoundCity {
            settler,
            name: "Additional".into(),
        },
    )
    .unwrap();
    s.game.board.get(plot).unwrap().city.unwrap()
}

#[test]
fn deferred_ancestral_hall_builder_uses_current_policy_on_snapshot_replay() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, GovernmentKind::ClassicalRepublic);
    plaza(&mut s, city, plot);
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::AncestralHall),
    );
    let territory = s.game.cities.get(city).unwrap().territory.clone();
    let mut blockers = Vec::new();
    for plot in territory {
        let blocker = s.game.units.insert(Unit {
            owner: ACTOR,
            kind: UnitKind::Builder,
            plot,
            hp: 100,
            charges: 3,
            movement: c6_sim::MovementPoints::from_whole(2),
            ..Default::default()
        });
        s.game.players.get_mut(ACTOR).unwrap().units.push(blocker);
        blockers.push(blocker);
    }
    ordinary_content::on_event(
        &s.rules,
        &mut s.game,
        &engine::GameEvent::CityFounded { actor: ACTOR, city },
    );
    let pending = ordinary_content::pending_unit_grants(&s.game, ACTOR);
    assert_eq!(pending.len(), 1);
    assert_eq!(
        pending[0].source,
        ordinary_content::UnitGrantSource::AncestralHall
    );
    let snapshot = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    let mut invalid = restored.game.clone();
    invalid.systems.ordinary_content.pending_units[0].order = UnitKind::Spy.into();
    assert!(matches!(
        Simulator::new(s.rules.clone(), invalid),
        Err(engine::Error::Snapshot(message)) if message.contains("pending Ancestral Hall Builder")
    ));

    for sim in [&mut s, &mut restored] {
        unlock(sim, CivicId::Feudalism);
        configuration_fixture::select(sim, ACTOR, &[PolicyKind::Serfdom]);
        sim.execute(ACTOR, Command::DisbandUnit { unit: blockers[0] })
            .unwrap();
        sim.execute(ACTOR, Command::EndTurn).unwrap();
        configuration_fixture::repair(sim, PlayerId(1));
        sim.execute(PlayerId(1), Command::EndTurn).unwrap();
        crate::end_free_cities_turn_if_active(sim);
        assert!(ordinary_content::pending_unit_grants(&sim.game, ACTOR).is_empty());
        let charges: Vec<_> = sim
            .game
            .units
            .iter()
            .filter(|(id, u)| {
                u.owner == ACTOR && u.kind == UnitKind::Builder && !blockers.contains(id)
            })
            .map(|(_, u)| u.charges)
            .collect();
        assert_eq!(charges, [5]);
    }
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
}

#[test]
fn agency_blocked_deployment_retries_and_imported_inventory_never_synthesizes_rewards() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, GovernmentKind::Monarchy);
    let id = plaza(&mut s, city, plot);
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::AncestralHall),
    );
    let mut blockers = Vec::new();
    for p in s.game.cities.get(city).unwrap().territory.clone() {
        let id = s.game.units.insert(Unit {
            owner: ACTOR,
            kind: UnitKind::Builder,
            plot: p,
            hp: 100,
            movement: c6_sim::MovementPoints::from_whole(2),
            ..Default::default()
        });
        s.game.players.get_mut(ACTOR).unwrap().units.push(id);
        blockers.push(id);
    }
    complete(
        &mut s,
        city,
        Production::Building(BuildingKind::IntelligenceAgency),
    );
    assert_eq!(
        ordinary_content::pending_unit_grants(&s.game, ACTOR).len(),
        1
    );
    assert_roundtrip(&s);
    let unblock = blockers[0];
    s.game.units.remove(unblock);
    s.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .units
        .retain(|id| *id != unblock);
    configuration_fixture::repair(&mut s, ACTOR);
    s.execute(ACTOR, Command::EndTurn).unwrap();
    configuration_fixture::repair(&mut s, PlayerId(1));
    s.execute(PlayerId(1), Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(&mut s);
    assert!(ordinary_content::pending_unit_grants(&s.game, ACTOR).is_empty());
    assert_eq!(
        s.game
            .units
            .iter()
            .filter(|(_, u)| u.owner == ACTOR && u.kind == UnitKind::Spy)
            .count(),
        1
    );
    assert!(
        s.game
            .districts
            .get(id)
            .unwrap()
            .buildings
            .is_installed(BuildingKind::IntelligenceAgency)
    );

    let (mut s, city, plot) = fixture(Ruleset::stock());
    let id = s.game.districts.insert(District {
        city,
        kind: DistrictKind::GovernmentPlaza,
        plot,
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().districts.push(id);
    s.game.board.get_mut(plot).unwrap().district = Some(id);
    s.game
        .districts
        .get_mut(id)
        .unwrap()
        .buildings
        .install(BuildingKind::IntelligenceAgency);
    c6_sim::city_economy::assign_citizens(&s.rules, &mut s.game, city);
    assert_roundtrip(&s);
    assert!(
        !engine::grant_building(
            &s.rules,
            &mut s.game,
            city,
            BuildingKind::IntelligenceAgency
        )
        .unwrap()
    );
    flush(&mut s, city);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, 0);
    assert!(cards(&s).is_empty());
    assert!(!s.game.units.iter().any(|(_, u)| u.kind == UnitKind::Spy));
}

#[test]
fn production_uses_government_at_completion_and_lower_tier_cannot_continue() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    plaza(&mut s, city, plot);
    adopt(&mut s, GovernmentKind::ClassicalRepublic);
    let item = Production::Building(BuildingKind::AncestralHall);
    order(&mut s, city, item.clone());
    adopt(&mut s, GovernmentKind::Oligarchy);
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut vec![]
    ));
    flush(&mut s, city);
    assert_eq!(cards(&s), [PolicyKind::GovOligarchy]);
    adopt(&mut s, GovernmentKind::Monarchy);
    let item = Production::Building(BuildingKind::ForeignMinistry);
    order(&mut s, city, item.clone());
    adopt(&mut s, GovernmentKind::Autocracy);
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    let before = s.snapshot_json().unwrap();
    assert!(!engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut vec![]
    ));
    assert_eq!(s.snapshot_json().unwrap(), before);
    assert_eq!(cards(&s), [PolicyKind::GovOligarchy]);
}

#[test]
fn queued_completion_keeps_recorded_actor_when_recipient_already_has_a_plaza() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, GovernmentKind::Oligarchy);
    let removed = plaza(&mut s, city, plot);
    let other = found_extra(&mut s, PlayerId(1));
    let other_plot = s
        .game
        .board
        .neighbors(s.game.cities.get(other).unwrap().plot)[0];
    s.game
        .cities
        .get_mut(other)
        .unwrap()
        .territory
        .insert(other_plot);
    s.game.board.get_mut(other_plot).unwrap().owner = Some(PlayerId(1));
    // Imported physical inventory has no historical completion reward.
    let retained = s.game.districts.insert(District {
        city: other,
        plot: other_plot,
        kind: DistrictKind::GovernmentPlaza,
        ..Default::default()
    });
    s.game
        .cities
        .get_mut(other)
        .unwrap()
        .districts
        .push(retained);
    s.game.board.get_mut(other_plot).unwrap().district = Some(retained);
    assert!(
        engine::grant_building(&s.rules, &mut s.game, city, BuildingKind::AncestralHall).unwrap()
    );
    assert_eq!(cards(&s), [PolicyKind::GovOligarchy]);
    engine::transfer_city(&s.rules, &mut s.game, city, PlayerId(1)).unwrap();
    assert!(!s.game.districts.contains(removed));
    assert!(s.game.districts.contains(retained));
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    s.execute(
        PlayerId(1),
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Scout.into()),
        },
    )
    .unwrap();
    assert!(cards(&s).is_empty());
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, 2);
    assert_eq!(s.game.players.get(PlayerId(1)).unwrap().governor_titles, 0);
    assert!(
        !s.game
            .systems
            .ordinary_content
            .legacy_cards
            .contains_key(&PlayerId(1))
    );
    assert_roundtrip(&s);
}
