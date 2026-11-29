use c6_sim::model::ImprovementKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::UnitKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use c6_sim::{
    Command, MovementPoints as Mp, Simulator,
    content::stock_ruleset,
    ids::{PlayerId, PlotId, UnitId},
    model::{Feature, PlayerKind, Terrain, Unit},
    readiness,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::Command as Tactical,
    visibility,
};
use std::sync::Arc;

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);

fn fixture() -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.npc.villages.clear();
    game.systems.geography = Default::default();
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.known_cliff_edges.clear();
        p.visible.extend(game.board.ids());
        p.discovered = (*p.visible).clone();
        p.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        p.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    for tile in &mut game.board.plots {
        *tile = Default::default();
    }
    Simulator {
        rules: Arc::new(rules),
        game,
    }
}
fn add(s: &mut Simulator, kind: UnitKind) -> UnitId {
    add_at(s, A, kind, PlotId(0))
}
fn add_at(s: &mut Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = s.game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: Mp::ZERO,
        movement_start: Some(Mp::ZERO),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn activate(s: &mut Simulator) {
    s.execute(A, Command::EndTurn).unwrap();
    finish_round(s);
}
fn finish_round(s: &mut Simulator) {
    let free_cities = s
        .game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap();
    s.execute(B, Command::EndTurn).unwrap();
    s.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(s.game.active_player, A);
}
fn budget(s: &Simulator, id: UnitId) -> Mp {
    s.game.units.get(id).unwrap().movement
}
fn step(s: &mut Simulator, id: UnitId, to: PlotId) {
    visibility::refresh_visibility(&s.rules, &mut s.game);
    let cmd = Command::MoveUnit { unit: id, to };
    assert!(
        s.player_view()
            .unwrap()
            .move_unit_destinations(id)
            .contains(&to)
    );
    s.execute(A, cmd).unwrap();
}
fn no_step(s: &mut Simulator, id: UnitId, to: PlotId) {
    let cmd = Command::MoveUnit { unit: id, to };
    assert!(
        !s.player_view()
            .unwrap()
            .move_unit_destinations(id)
            .contains(&to)
    );
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(A, cmd).is_err());
    assert_eq!(before, s.snapshot_json().unwrap());
}

#[test]
fn supply_convoy_movement_is_sampled_at_activation_and_survives_source_loss() {
    let mut s = fixture();
    let convoy = add(&mut s, UnitKind::SupplyConvoy);
    let early = add_at(&mut s, A, UnitKind::Warrior, PlotId(1));
    let late = add_at(&mut s, A, UnitKind::Warrior, PlotId(4));
    activate(&mut s);
    assert_eq!(budget(&s, early), Mp::from_whole(3));
    assert_eq!(budget(&s, late), Mp::from_whole(2));

    for to in [PlotId(1), PlotId(2), PlotId(3)] {
        step(&mut s, convoy, to);
    }
    assert_eq!(budget(&s, early), Mp::from_whole(3));
    assert_eq!(budget(&s, late), Mp::from_whole(2));

    activate(&mut s);
    assert_eq!(budget(&s, early), Mp::from_whole(2));
    assert_eq!(budget(&s, late), Mp::from_whole(3));
    s.execute(A, Command::DisbandUnit { unit: convoy }).unwrap();
    let saved = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &saved).unwrap();
    assert_eq!(budget(&restored, late), Mp::from_whole(3));
    assert_eq!(
        restored.game.units.get(late).unwrap().movement_start,
        Some(Mp::from_whole(3))
    );
    for to in [PlotId(5), PlotId(6), PlotId(7)] {
        step(&mut restored, late, to);
    }
    no_step(&mut restored, late, PlotId(8));
    activate(&mut restored);
    assert_eq!(budget(&restored, late), Mp::from_whole(2));
}

#[test]
fn embarked_supply_convoy_grants_naval_escort_movement_through_detachment() {
    let mut s = fixture();
    s.game.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Coast;
    let convoy = add(&mut s, UnitKind::SupplyConvoy);
    s.game.units.get_mut(convoy).unwrap().embarked = true;
    let ship = add(&mut s, UnitKind::Ironclad);
    let base_ship = readiness::movement_allowance(&s.rules, &s.game, ship);
    let base_convoy = readiness::movement_allowance(&s.rules, &s.game, convoy);
    let link = Tactical::LinkEscort {
        military: ship,
        civilian: convoy,
    };
    s.execute(A, Command::System(SystemCommand::Tactics(link)))
        .unwrap();

    activate(&mut s);
    assert_eq!(budget(&s, ship), base_ship.with_whole_bonus(1));
    assert_eq!(budget(&s, convoy), base_convoy.with_whole_bonus(1));
    let unlink = Tactical::UnlinkEscort { unit: ship };
    s.execute(A, Command::System(SystemCommand::Tactics(unlink)))
        .unwrap();
    for (id, base) in [(ship, base_ship), (convoy, base_convoy)] {
        let boosted = base.with_whole_bonus(1);
        assert_eq!(budget(&s, id), boosted);
        assert_eq!(s.game.units.get(id).unwrap().movement_start, Some(boosted));
    }
}

#[test]
fn maryannu_four_actual_steps_then_exhaustion_and_snapshot_continuation() {
    let mut s = fixture();
    let id = add(&mut s, UnitKind::MaryannuChariotArcher);
    assert_eq!(s.rules.units[UnitKind::MaryannuChariotArcher].movement, 2);
    activate(&mut s);
    assert_eq!(budget(&s, id), Mp::from_whole(4));
    // Leaving open land never retracts the assigned allowance.
    s.game.board.get_mut(PlotId(1)).unwrap().feature = Some(Feature::Floodplains);
    step(&mut s, id, PlotId(1));
    s.game.board.get_mut(PlotId(1)).unwrap().feature = Some(Feature::Woods);
    let json = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    let rng = s.game.rng.clone();
    for to in [PlotId(2), PlotId(3), PlotId(4)] {
        step(&mut s, id, to);
        step(&mut restored, id, to);
    }
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(budget(&s, id), Mp::ZERO);
    no_step(&mut s, id, PlotId(5));
    assert_eq!(s.game.rng, rng);
}

#[test]
fn maryannu_closed_starts_do_not_gain_budget_on_entering_open_land() {
    for (feature, hills) in [
        (Some(Feature::Woods), false),
        (Some(Feature::Rainforest), false),
        (Some(Feature::Marsh), false),
        (None, true),
    ] {
        let mut s = fixture();
        let id = add(&mut s, UnitKind::MaryannuChariotArcher);
        let tile = s.game.board.get_mut(PlotId(0)).unwrap();
        tile.feature = feature;
        tile.hills = hills;
        activate(&mut s);
        assert_eq!(budget(&s, id), Mp::from_whole(2));
        step(&mut s, id, PlotId(1));
        step(&mut s, id, PlotId(2));
        no_step(&mut s, id, PlotId(3));
    }
}

#[test]
fn berserker_enemy_start_four_steps_and_no_bonus_for_own_neutral_or_peace() {
    for (owner, war, expected) in [
        (Some(B), true, 4),
        (Some(A), true, 2),
        (None, true, 2),
        (Some(B), false, 2),
    ] {
        let mut s = fixture();
        let id = add(&mut s, UnitKind::Berserker);
        s.game.board.get_mut(PlotId(0)).unwrap().owner = owner;
        s.game.diplomacy.relation_mut(A, B).at_war = war;
        s.game.diplomacy.relation_mut(A, B).open_borders = true;
        activate(&mut s);
        assert_eq!(budget(&s, id), Mp::from_whole(expected));
        for i in 1..=expected {
            step(&mut s, id, PlotId(i as u32));
        }
        no_step(&mut s, id, PlotId(expected as u32 + 1));
    }
    let mut s = fixture();
    let id = add(&mut s, UnitKind::Berserker);
    s.game.diplomacy.relation_mut(A, B).at_war = true;
    s.game.board.get_mut(PlotId(1)).unwrap().owner = Some(B);
    activate(&mut s);
    step(&mut s, id, PlotId(1));
    assert_eq!(budget(&s, id), Mp::from_whole(1));
    step(&mut s, id, PlotId(2));
    no_step(&mut s, id, PlotId(3));
}

fn slot_territory_policy(s: &mut Simulator, policy: PolicyKind) {
    let rules = Arc::make_mut(&mut s.rules);
    configuration_fixture::neutral_government(rules, &mut s.game, A, [1, 0, 0, 1]);
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .civics
        .insert(rules.policies[policy].requirements.civic.clone().unwrap());
    configuration_fixture::select(s, A, &[policy]);
}

#[test]
fn conditional_readiness_stacks_with_friendly_and_enemy_policy_bonuses() {
    for (kind, policy, owner, war, expected) in [
        (
            UnitKind::MaryannuChariotArcher,
            PolicyKind::Logistics,
            A,
            true,
            5,
        ),
        (
            UnitKind::Berserker,
            PolicyKind::FutureVictoryDomination,
            B,
            true,
            5,
        ),
        (
            UnitKind::Berserker,
            PolicyKind::FutureVictoryDomination,
            B,
            false,
            3,
        ),
    ] {
        let mut s = fixture();
        let id = add(&mut s, kind);
        slot_territory_policy(&mut s, policy);
        s.game.board.get_mut(PlotId(0)).unwrap().owner = Some(owner);
        s.game.diplomacy.relation_mut(A, B).at_war = war;
        activate(&mut s);
        assert_eq!(budget(&s, id), Mp::from_whole(expected));
    }
}

#[test]
fn typed_policy_movement_separates_normal_allowance_from_activation() {
    use c6_sim::{
        culture::{self, Person, PersonDefId, PersonLocation},
        modifier::recipient::{
            ActivationMovementCondition, Adjustment, Modifier, PlayerCondition, UnitCondition,
            UnitDefinitionCondition, UnitModifier,
        },
        ordinary_content,
    };

    let mut s = fixture();
    let warrior = add(&mut s, UnitKind::Warrior);
    let builder = add_at(&mut s, A, UnitKind::Builder, PlotId(1));
    let definition = PersonDefId::from_key("boudica").unwrap().definition();
    s.game.systems.culture.people.push(Person {
        definition: definition.id,
        owner: A,
        charges: culture::definition_charges(definition),
        location: PersonLocation::OnMap {
            embarked: false,
            plot: PlotId(0),
            movement: Mp::ZERO,
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    for plot in [PlotId(0), PlotId(1)] {
        s.game.board.get_mut(plot).unwrap().owner = Some(A);
    }
    let policy = PolicyKind::Logistics;
    let logistics = Arc::make_mut(&mut s.rules)
        .policies
        .get_mut(policy)
        .unwrap();
    assert_eq!(
        logistics.modifiers,
        [Modifier::Unit(UnitModifier::ActivationMovement(
            Adjustment {
                conditions: vec![ActivationMovementCondition::FriendlyTerritory],
                value: 1,
            }
        ))]
    );
    let warrior_condition =
        UnitCondition::Definition(UnitDefinitionCondition::Kind(UnitKind::Warrior));
    logistics.modifiers.extend([
        Modifier::Unit(UnitModifier::Movement(Adjustment {
            conditions: vec![
                warrior_condition,
                UnitCondition::Owner(PlayerCondition::HasTechnology(TechnologyId::Mining)),
            ],
            value: 2,
        })),
        Modifier::Unit(UnitModifier::ActivationMovement(Adjustment {
            conditions: vec![
                ActivationMovementCondition::Unit(warrior_condition),
                ActivationMovementCondition::FriendlyTerritory,
            ],
            value: 3,
        })),
    ]);

    slot_territory_policy(&mut s, policy);
    assert_eq!(
        ordinary_content::unit_movement_bonus(&s.rules, &s.game, warrior),
        0
    );
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .technologies
        .insert(TechnologyId::Mining);
    assert_eq!(
        ordinary_content::unit_movement_bonus(&s.rules, &s.game, warrior),
        2
    );
    assert_eq!(
        ordinary_content::unit_movement_bonus(&s.rules, &s.game, builder),
        0
    );
    assert_eq!(
        c6_sim::query::unit_stats(&s.rules, &s.game, warrior)
            .unwrap()
            .movement,
        Mp::from_whole(4)
    );
    assert_eq!(budget(&s, warrior), Mp::ZERO);
    activate(&mut s);
    assert_eq!(budget(&s, warrior), Mp::from_whole(8));
    assert_eq!(budget(&s, builder), Mp::from_whole(3));
    assert!(matches!(
        s.game.systems.culture.people[0].location,
        PersonLocation::OnMap { movement, .. } if movement == Mp::from_whole(5)
    ));
}

#[test]
fn retired_policy_movement_formats_are_rejected() {
    use c6_sim::rules::PolicyDef;
    use serde_json::json;

    let logistics = &fixture().rules.policies[PolicyKind::Logistics];
    let encoded = serde_json::to_value(logistics).unwrap();
    let decoded: PolicyDef = serde_json::from_value(encoded.clone()).unwrap();
    assert_eq!(decoded.modifiers, logistics.modifiers);

    for effect in [
        json!({"MovementFriendly": 1}),
        json!({"MovementEnemy": 1}),
        json!({"MovementClass": ["Religious", 2]}),
        json!({"MovementUnit": [UnitKind::Builder, 2]}),
        json!({"UnitMovementModifier": {
            "recipient": "Unit",
            "conditions": ["SameOwner", {"UnitClass": "Religious"}],
            "operations": [{"Add": {"Movement": 2}}],
        }}),
    ] {
        let mut policy = encoded.clone();
        policy["effects"] = json!([effect]);
        assert!(serde_json::from_value::<PolicyDef>(policy).is_err());
    }
}

#[test]
fn normal_policy_movement_rejects_conditions_that_need_a_plot() {
    use c6_sim::modifier::recipient::{Adjustment, Modifier, UnitCondition, UnitModifier};

    let mut s = fixture();
    let logistics = Arc::make_mut(&mut s.rules)
        .policies
        .get_mut(PolicyKind::Logistics)
        .unwrap();
    logistics
        .modifiers
        .push(Modifier::Unit(UnitModifier::Movement(Adjustment {
            conditions: vec![UnitCondition::Terrain(Terrain::Grassland)],
            value: 1,
        })));
    let reason = c6_sim::validation::validate_game(&s.rules, &s.game).unwrap_err();
    assert!(
        reason.contains("invalid or unsupported recipient modifier"),
        "{reason}"
    );
}

#[test]
fn escorts_limit_readiness_and_mobility_provider_lends_conditional_budget() {
    for mobility in [false, true] {
        let mut s = fixture();
        Arc::make_mut(&mut s.rules)
            .units
            .get_mut(UnitKind::MaryannuChariotArcher)
            .unwrap()
            .escort_mobility = mobility;
        let id = add(&mut s, UnitKind::MaryannuChariotArcher);
        let peer = add(&mut s, UnitKind::Builder);
        s.execute(
            A,
            Command::System(SystemCommand::Tactics(Tactical::LinkEscort {
                military: id,
                civilian: peer,
            })),
        )
        .unwrap();
        activate(&mut s);
        let expected = if mobility { 4 } else { 2 };
        assert_eq!(budget(&s, id), Mp::from_whole(4));
        assert_eq!(budget(&s, peer), Mp::from_whole(2));
        for i in 1..=expected {
            step(&mut s, id, PlotId(i as u32));
        }
        assert_eq!(budget(&s, peer), Mp::ZERO);
        assert_eq!(
            s.game.units.get(peer).unwrap().plot,
            PlotId(expected as u32)
        );
        no_step(&mut s, id, PlotId(expected as u32 + 1));
        let unlink = Tactical::UnlinkEscort { unit: peer };
        s.execute(A, Command::System(SystemCommand::Tactics(unlink)))
            .unwrap();
        assert_eq!(budget(&s, id), Mp::from_whole(4 - expected));
        assert_eq!(budget(&s, peer), Mp::ZERO);
        if !mobility {
            step(&mut s, id, PlotId(expected as u32 + 1));
        }
    }
}
