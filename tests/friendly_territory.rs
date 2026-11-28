use c6_sim::tactics::PromotionId;
use c6_sim::diplomacy::GovernorKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::UnitKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::ResourceKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/city_state_opening.rs"]
mod city_state_opening;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use c6_sim::{
    Command, GameConfig, Simulator,
    diplomacy::{Alliance, AllianceKind},
    ids::{PlayerId, UnitId},
    model::{Diplomacy, Governor, PlayerKind, Terrain, UnitActivity},
    rules::Ruleset,
    setup::new_game,
    territory::{self, Territory},
    visibility::refresh_visibility,
};
use std::sync::Arc;

fn fixture() -> (Simulator, PlayerId, PlayerId, PlayerId, UnitId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 1,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let peer = sim
        .game
        .players
        .iter()
        .find(|(id, p)| *id != actor && p.kind == PlayerKind::Major)
        .unwrap()
        .0;
    let cs = sim
        .game
        .players
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::CityState)
        .unwrap()
        .0;
    city_state_opening::found_city_state_capital(&mut sim, cs);
    let unit = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == UnitKind::Warrior)
        .unwrap();
    let p = sim.game.players.get_mut(actor).unwrap();
    p.met.extend([peer, cs]);
    p.gold.set_cents(100_000);
    p.resources.insert(ResourceKind::Iron, 100);
    p.technologies.insert(TechnologyId::IronWorking);
    (sim, actor, peer, cs, unit)
}
fn alliance(sim: &mut Simulator, a: PlayerId, b: PlayerId) {
    sim.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(a, b),
        Alliance {
            a,
            b,
            kind: AllianceKind::Research,
            experience: 0,
            until: sim.game.turn + 30,
            boost_elapsed: 0,
        },
    );
    sim.game.diplomacy.relation_mut(a, b).alliance = true;
}
fn place(sim: &mut Simulator, unit: UnitId, owner: PlayerId) {
    let plot = sim.game.units.get(unit).unwrap().plot;
    sim.game.board.get_mut(plot).unwrap().owner = Some(owner);
    refresh_visibility(&sim.rules, &mut sim.game);
}
fn offered(sim: &Simulator, actor: PlayerId, unit: UnitId) -> bool {
    let before = sim.snapshot_json().unwrap();
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), actor);
    let result = view.upgrade_option(unit).is_some();
    assert_eq!(
        before,
        sim.snapshot_json().unwrap(),
        "query must not mutate state or RNG"
    );
    result
}
#[test]
fn classification_conflicts_and_unowned_capabilities_are_explicit() {
    let (a, b) = (PlayerId(0), PlayerId(1));
    assert_eq!(
        territory::classify(a, Some(a), true, true, true),
        Territory::Home
    );
    assert_eq!(
        territory::classify(a, Some(b), true, true, true),
        Territory::Hostile
    );
    assert_eq!(
        territory::classify(a, None, true, true, true),
        Territory::Neutral
    );
    assert_eq!(
        territory::classify(a, Some(b), false, false, false),
        Territory::Rival
    );
}
#[test]
fn alliance_upgrade_and_snapshot_use_active_timer_not_relationship_marker() {
    let (mut sim, a, b, _, u) = fixture();
    place(&mut sim, u, b);
    {
        let relation = sim.game.diplomacy.relation_mut(a, b);
        relation.friendship = true;
        relation.open_borders = true;
        relation.alliance = true;
    }
    assert!(!offered(&sim, a, u));
    alliance(&mut sim, a, b);
    assert!(offered(&sim, a, u));
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert!(offered(&restored, a, u));
    let upgraded = upgrade_replacement::upgrade(&mut restored, a, u);
    assert_eq!(
        restored.game.units.get(upgraded).unwrap().kind,
        UnitKind::Swordsman
    );
    sim.game
        .systems
        .diplomacy
        .alliances
        .get_mut(&Diplomacy::key(a, b))
        .unwrap()
        .until = sim.game.turn;
    assert!(!offered(&sim, a, u));
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(a, Command::UpgradeUnit { unit: u }).is_err());
    assert_eq!(before, sim.snapshot_json().unwrap());
}
#[test]
fn war_overrides_stale_alliance_in_truth_and_public_view() {
    let (mut sim, a, b, _, u) = fixture();
    place(&mut sim, u, b);
    alliance(&mut sim, a, b);
    sim.game.diplomacy.relation_mut(a, b).at_war = true;
    assert_eq!(
        territory::from_game(&sim.game, a, Some(b)),
        Territory::Hostile
    );
    assert!(!offered(&sim, a, u));
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(a, Command::UpgradeUnit { unit: u }).is_err());
    assert_eq!(before, sim.snapshot_json().unwrap());
}
#[test]
fn suzerainty_rechecks_threshold_tie_loss_and_virtual_envoys() {
    let (mut sim, a, b, cs, u) = fixture();
    place(&mut sim, u, cs);
    sim.game.players.get_mut(a).unwrap().envoys.insert(cs, 2);
    assert!(!offered(&sim, a, u));
    sim.game.players.get_mut(a).unwrap().envoys.insert(cs, 3);
    assert!(offered(&sim, a, u));
    sim.game.players.get_mut(b).unwrap().envoys.insert(cs, 3);
    assert!(!offered(&sim, a, u));
    sim.game.players.get_mut(b).unwrap().envoys.insert(cs, 4);
    assert!(!offered(&sim, a, u));
    // Established Amani contributes two virtual envoys at her city-state.
    let city = sim.game.players.get(cs).unwrap().cities[0];
    sim.game
        .players
        .get_mut(a)
        .unwrap()
        .governors
        .push(Governor {
            city: Some(city),
            established_turn: sim.game.turn,
            ..Governor::new(GovernorKind::Amani)
        });
    assert_eq!(c6_sim::diplomacy::effective_envoys(&sim.game, a, cs), 5);
    assert!(offered(&sim, a, u));
    sim.game.players.get_mut(a).unwrap().governors.clear();
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(a, Command::UpgradeUnit { unit: u }).is_err());
    assert_eq!(before, sim.snapshot_json().unwrap());
}
#[test]
fn upgrade_choices_use_the_current_alliance_without_exposing_foreign_units() {
    let (mut sim, a, b, _, u) = fixture();
    place(&mut sim, u, b);
    alliance(&mut sim, a, b);
    let foreign = sim.game.players.get(b).unwrap().units[0];
    let plot = sim.game.units.get(u).unwrap().plot;
    sim.game.units.get_mut(foreign).unwrap().plot = sim.game.board.neighbors(plot)[0];
    refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    let public = view
        .entity_knowledge()
        .unwrap()
        .units
        .current(foreign)
        .unwrap();
    assert_eq!(public.owner, b);
    assert!(view.owned_unit(foreign).is_none());
    assert!(view.upgrade_option(u).is_some());

    sim.game
        .systems
        .diplomacy
        .alliances
        .remove(&Diplomacy::key(a, b));
    sim.game.diplomacy.relation_mut(a, b).alliance = false;
    let view = sim.player_view().unwrap();
    assert!(view.upgrade_option(u).is_none());
}

#[test]
fn healing_profile_separates_friendly_city_centers_unowned_and_rival_sites() {
    let (mut sim, a, b, cs, u) = fixture();
    let plot = sim.game.units.get(u).unwrap().plot;
    place(&mut sim, u, a);
    assert_eq!(territory::healing_base(&sim.game, a, plot), 15);
    place(&mut sim, u, b);
    assert_eq!(territory::healing_base(&sim.game, a, plot), 5);
    alliance(&mut sim, a, b);
    assert_eq!(territory::healing_base(&sim.game, a, plot), 15);
    let district = sim.game.districts.insert(c6_sim::model::District {
        kind: DistrictKind::Campus,
        construction: c6_sim::production::ConstructionStatus::Placed,
        ..Default::default()
    });
    sim.game.board.get_mut(plot).unwrap().district = Some(district);
    assert_eq!(territory::healing_base(&sim.game, a, plot), 15);
    sim.game.districts.get_mut(district).unwrap().construction =
        c6_sim::production::ConstructionStatus::Complete;
    assert_eq!(territory::healing_base(&sim.game, a, plot), 15);
    sim.game.diplomacy.relation_mut(a, b).at_war = true;
    assert_eq!(territory::healing_base(&sim.game, a, plot), 5);
    sim.game.board.get_mut(plot).unwrap().owner = None;
    assert_eq!(territory::healing_base(&sim.game, a, plot), 10);
    sim.game.board.get_mut(plot).unwrap().district = None;
    place(&mut sim, u, cs);
    sim.game.players.get_mut(a).unwrap().envoys.insert(cs, 3);
    assert_eq!(territory::healing_base(&sim.game, a, plot), 15);
    let center = sim
        .game
        .cities
        .get(sim.game.players.get(cs).unwrap().cities[0])
        .unwrap()
        .plot;
    assert_eq!(territory::healing_base(&sim.game, a, center), 20);
    sim.game.players.get_mut(b).unwrap().envoys.insert(cs, 3);
    assert_eq!(territory::healing_base(&sim.game, a, center), 5);
}

fn recover_next_activation(sim: &mut Simulator, actor: PlayerId, cs: PlayerId) {
    sim.game.active_player = cs;
    let cities = sim.game.players.get(cs).unwrap().cities.clone();
    {
        let p = sim.game.players.get_mut(cs).unwrap();
        p.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        p.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    for city in cities {
        if sim.game.cities.get(city).unwrap().production.is_some() {
            continue;
        }
        sim.execute(
            cs,
            Command::SetProduction {
                city,
                production: c6_sim::model::Production::Unit(UnitKind::Scout.into()),
            },
        )
        .unwrap();
    }
    sim.execute(cs, Command::EndTurn).unwrap();
    let free_cities = sim
        .game
        .players
        .iter()
        .find_map(|(id, p)| (p.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap();
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, actor);
}

fn prepare_naval_recovery(
    sim: &mut Simulator,
    unit: UnitId,
    kind: UnitKind,
    terrain: Terrain,
    peer: PlayerId,
    territory: Territory,
) {
    let actor = sim.game.units.get(unit).unwrap().owner;
    let relation = sim.game.diplomacy.relation_mut(actor, peer);
    relation.open_borders = territory == Territory::Rival;
    relation.at_war = territory == Territory::Hostile;
    if territory == Territory::Friendly {
        alliance(sim, actor, peer);
    }
    let owner = match territory {
        Territory::Home => Some(actor),
        Territory::Neutral => None,
        Territory::Friendly | Territory::Rival | Territory::Hostile => Some(peer),
    };
    sim.game.systems.geography = Default::default();
    let ship = sim.game.units.get_mut(unit).unwrap();
    let plot = sim.game.board.get_mut(ship.plot).unwrap();
    plot.terrain = terrain;
    plot.owner = owner;
    ship.kind = kind.into();
    ship.hp = 40;
    let movement = c6_sim::query::unit_stats(&sim.rules, &sim.game, unit)
        .unwrap()
        .movement;
    let ship = sim.game.units.get_mut(unit).unwrap();
    ship.movement = movement;
    ship.movement_start = Some(movement);
}

#[test]
fn naval_territorial_promotions_grant_ordinary_recovery_in_neutral_and_foreign_waters() {
    for (unit, promotion) in [
        (UnitKind::Galley, PromotionId::AuxiliaryShips),
        (UnitKind::Quadrireme, PromotionId::SupplyFleet),
    ] {
        for (territory, expected) in [
            (Territory::Home, 60),
            (Territory::Friendly, 60),
            (Territory::Neutral, 50),
            (Territory::Rival, 45),
            (Territory::Hostile, 45),
        ] {
            let (mut sim, a, b, cs, u) = fixture();
            prepare_naval_recovery(&mut sim, u, unit, Terrain::Coast, b, territory);
            sim.game
                .units
                .get_mut(u)
                .unwrap()
                .promotions
                .insert_id(promotion);
            recover_next_activation(&mut sim, a, cs);
            assert_eq!(
                sim.game.units.get(u).unwrap().hp,
                expected,
                "{promotion} in {territory:?} waters"
            );
        }
    }
}

#[test]
fn knarr_grants_neutral_recovery_to_naval_melee_and_stacks_with_auxiliary_ships() {
    use Terrain::{Coast, Ocean};
    use Territory::{Home, Hostile, Neutral, Rival};

    for (kind, terrain, territory, auxiliary_ships, expected) in [
        (UnitKind::VikingLongship, Coast, Neutral, false, 50),
        (UnitKind::VikingLongship, Ocean, Neutral, false, 50),
        (UnitKind::VikingLongship, Coast, Neutral, true, 60),
        (UnitKind::VikingLongship, Ocean, Neutral, true, 60),
        (UnitKind::VikingLongship, Coast, Home, true, 60),
        (UnitKind::VikingLongship, Coast, Rival, false, 40),
        (UnitKind::VikingLongship, Coast, Hostile, false, 40),
        (UnitKind::VikingLongship, Coast, Hostile, true, 45),
        (UnitKind::Quadrireme, Coast, Neutral, false, 40),
        (UnitKind::Warrior, Coast, Neutral, false, 40),
    ] {
        let (mut sim, a, b, cs, u) = fixture();
        let player = sim.game.players.get_mut(a).unwrap();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Norway));
        player.leader = Some(LeaderKind::HaraldHardrada);
        if terrain == Ocean {
            player.technologies.insert(TechnologyId::Shipbuilding);
        }
        prepare_naval_recovery(&mut sim, u, kind, terrain, b, territory);
        let unit = sim.game.units.get_mut(u).unwrap();
        unit.embarked = kind == UnitKind::Warrior;
        if auxiliary_ships {
            unit.promotions.insert_id(PromotionId::AuxiliaryShips);
        }
        recover_next_activation(&mut sim, a, cs);
        assert_eq!(
            sim.game.units.get(u).unwrap().hp,
            expected,
            "{kind} in {territory:?} {terrain:?}, Auxiliary Ships={auxiliary_ships}"
        );
    }
}

#[test]
fn territorial_recovery_and_healing_after_attacking_require_separate_permissions() {
    for (eligible, promotions, expected) in [
        (false, &[PromotionId::AuxiliaryShips][..], 40),
        (
            false,
            &[PromotionId::AuxiliaryShips, PromotionId::DeckCrews][..],
            40,
        ),
        (true, &[PromotionId::Supercarrier][..], 40),
        (
            true,
            &[PromotionId::Supercarrier, PromotionId::DeckCrews][..],
            40,
        ),
        (true, &[PromotionId::DeckCrews][..], 40),
        (
            true,
            &[PromotionId::AuxiliaryShips, PromotionId::DeckCrews][..],
            45,
        ),
    ] {
        let (mut sim, a, b, cs, u) = fixture();
        prepare_naval_recovery(
            &mut sim,
            u,
            UnitKind::AircraftCarrier,
            Terrain::Coast,
            b,
            Territory::Hostile,
        );
        let ship = sim.game.units.get_mut(u).unwrap();
        ship.activity = UnitActivity::Attacked;
        ship.recovery_eligible = Some(eligible);
        ship.promotions.extend(promotions.iter().copied());
        recover_next_activation(&mut sim, a, cs);
        assert_eq!(
            sim.game.units.get(u).unwrap().hp,
            expected,
            "eligible={eligible} with {promotions:?}"
        );
    }
}

#[test]
fn ordinary_naval_recovery_accepts_allied_and_suzerain_water_not_open_borders() {
    for owner_cs in [false, true] {
        for friendly in [false, true] {
            let (mut sim, a, b, cs, u) = fixture();
            let owner = if owner_cs { cs } else { b };
            place(&mut sim, u, owner);
            let plot = sim.game.units.get(u).unwrap().plot;
            sim.game.board.get_mut(plot).unwrap().terrain = c6_sim::model::Terrain::Coast;
            let unit = sim.game.units.get_mut(u).unwrap();
            unit.kind = UnitKind::Galley;
            unit.hp = 40;
            unit.movement =
                c6_sim::MovementPoints::from_whole(sim.rules.units[UnitKind::Galley].movement);
            sim.game.diplomacy.relation_mut(a, owner).open_borders = true;
            if friendly {
                if owner_cs {
                    sim.game.players.get_mut(a).unwrap().envoys.insert(cs, 3);
                } else {
                    alliance(&mut sim, a, b);
                }
            }
            let movement = c6_sim::query::unit_stats(&sim.rules, &sim.game, u)
                .unwrap()
                .movement;
            sim.game.units.get_mut(u).unwrap().movement = movement;
            sim.game.units.get_mut(u).unwrap().movement_start = Some(movement);
            recover_next_activation(&mut sim, a, cs);
            assert_eq!(
                sim.game.units.get(u).unwrap().hp,
                if friendly { 60 } else { 40 },
                "citystate={owner_cs}, friendly={friendly}"
            );
        }
    }
}
#[test]
fn land_recovery_uses_current_diplomacy_and_new_numeric_profile() {
    for (owner_kind, expected) in [(0, 55), (1, 55), (2, 50), (3, 45)] {
        let (mut sim, a, b, cs, u) = fixture();
        let plot = sim.game.units.get(u).unwrap().plot;
        sim.game.units.get_mut(u).unwrap().hp = 40;
        match owner_kind {
            0 => place(&mut sim, u, a),
            1 => {
                place(&mut sim, u, b);
                alliance(&mut sim, a, b);
            }
            2 => sim.game.board.get_mut(plot).unwrap().owner = None,
            _ => {
                place(&mut sim, u, b);
                sim.game.diplomacy.relation_mut(a, b).open_borders = true;
            }
        }
        recover_next_activation(&mut sim, a, cs);
        assert_eq!(
            sim.game.units.get(u).unwrap().hp,
            expected,
            "case {owner_kind}"
        );
    }
}

#[test]
fn twilight_valor_allows_healing_in_friendly_territory() {
    for (territory, expected) in [
        (Territory::Home, 55),
        (Territory::Friendly, 55),
        (Territory::Neutral, 40),
        (Territory::Rival, 40),
        (Territory::Hostile, 40),
    ] {
        let (mut sim, a, b, cs, u) = fixture();
        let plot = sim.game.units.get(u).unwrap().plot;
        match territory {
            Territory::Home => place(&mut sim, u, a),
            Territory::Friendly => {
                place(&mut sim, u, b);
                alliance(&mut sim, a, b);
            }
            Territory::Neutral => sim.game.board.get_mut(plot).unwrap().owner = None,
            Territory::Rival => place(&mut sim, u, b),
            Territory::Hostile => {
                place(&mut sim, u, b);
                sim.game.diplomacy.relation_mut(a, b).at_war = true;
            }
        }
        sim.game
            .players
            .get_mut(a)
            .unwrap()
            .policies
            .insert(PolicyKind::TwilightValor);
        sim.game.world.era = c6_sim::model::Era::Classical;
        sim.game.systems.environment.eras.get_mut(&a).unwrap().age = c6_sim::environment::Age::Dark;
        configuration_fixture::neutral_government(
            Arc::make_mut(&mut sim.rules),
            &mut sim.game,
            a,
            [0, 0, 0, 1],
        );
        sim.game.units.get_mut(u).unwrap().hp = 40;
        recover_next_activation(&mut sim, a, cs);
        assert_eq!(sim.game.units.get(u).unwrap().hp, expected, "{territory:?}");
    }
}

#[test]
fn alliance_expiry_removes_naval_healing_after_the_closing_round() {
    let (mut sim, a, b, cs, u) = fixture();
    place(&mut sim, u, b);
    alliance(&mut sim, a, b);
    let plot = sim.game.units.get(u).unwrap().plot;
    sim.game.board.get_mut(plot).unwrap().terrain = c6_sim::model::Terrain::Coast;
    {
        let unit = sim.game.units.get_mut(u).unwrap();
        unit.kind = UnitKind::Galley;
        unit.hp = 40;
    }
    let movement = c6_sim::query::unit_stats(&sim.rules, &sim.game, u)
        .unwrap()
        .movement;
    sim.game.units.get_mut(u).unwrap().movement = movement;
    sim.game.units.get_mut(u).unwrap().movement_start = Some(movement);
    let expiration = sim.game.turn + 1;
    sim.game
        .systems
        .diplomacy
        .alliances
        .get_mut(&Diplomacy::key(a, b))
        .unwrap()
        .until = expiration;
    recover_next_activation(&mut sim, a, cs);
    assert_eq!(sim.game.turn, expiration);
    assert_eq!(sim.game.units.get(u).unwrap().hp, 60);
    recover_next_activation(&mut sim, a, cs);
    assert_eq!(sim.game.units.get(u).unwrap().hp, 60);
}
