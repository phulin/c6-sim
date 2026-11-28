use c6_sim::model::PlayerCivilization;
use c6_sim::research::membership::CivicId;
use c6_sim::research::{ResearchKey, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::model::PolicyKind;
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, MovementPoints as Mp, Simulator,
    content::stock_ruleset,
    ids::{PlayerId, PlotId, UnitId},
    model::{Feature, PlayerKind, Terrain, Unit},
    query, readiness,
    rules::{StartMovementBonus, StartMovementCondition},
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
    let id = s.game.units.insert(Unit {
        owner: A,
        kind,
        plot: PlotId(0),
        hp: 100,
        movement: Mp::ZERO,
        movement_start: Some(Mp::ZERO),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game.players.get_mut(A).unwrap().units.push(id);
    id
}
fn activate(s: &mut Simulator) {
    let free_cities = s
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    for actor in [A, B, free_cities] {
        s.execute(actor, Command::EndTurn).unwrap();
    }
    assert_eq!(s.game.active_player, A);
}
fn budget(s: &Simulator, id: UnitId) -> Mp {
    s.game.units.get(id).unwrap().movement
}
fn step(s: &mut Simulator, id: UnitId, to: PlotId) {
    visibility::refresh_visibility(&s.rules, &mut s.game);
    let cmd = Command::MoveUnit { unit: id, to };
    let view = s.player_view().unwrap();
    assert!(view.move_unit_destinations(id).contains(&to));
    assert!(view.allows(&cmd).unwrap());
    s.execute(A, cmd).unwrap();
}
fn no_step(s: &mut Simulator, id: UnitId, to: PlotId) {
    let cmd = Command::MoveUnit { unit: id, to };
    let view = s.player_view().unwrap();
    assert!(!view.move_unit_destinations(id).contains(&to));
    assert!(!view.allows(&cmd).unwrap());
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(A, cmd).is_err());
    assert_eq!(before, s.snapshot_json().unwrap());
}

#[test]
fn installed_chariots_receive_and_spend_conditional_budget_with_snapshot_and_rng() {
    for (kind, base) in [(UnitKind::HeavyChariot, 2), (UnitKind::WarCart, 3)] {
        let mut s = fixture();
        let id = add(&mut s, kind);
        let definition = &s.rules.units[kind];
        assert_eq!(definition.movement, base);
        assert_eq!(
            definition.start_movement_bonus,
            Some(StartMovementBonus {
                condition: StartMovementCondition::OpenTerrain,
                amount: 1,
            })
        );
        activate(&mut s);
        assert_eq!(budget(&s, id), Mp::from_whole(base + 1));
        assert_eq!(
            query::unit_stats(&s.rules, &s.game, id).unwrap().movement,
            Mp::from_whole(base)
        );
        step(&mut s, id, PlotId(1));
        // A changed current tile cannot revoke the historical activation grant.
        s.game.board.get_mut(PlotId(1)).unwrap().feature = Some(Feature::Woods);
        let json = s.snapshot_json().unwrap();
        let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
        let rng = s.game.rng.clone();
        for i in 2..=base + 1 {
            step(&mut s, id, PlotId(i as u32));
            step(&mut restored, id, PlotId(i as u32));
        }
        assert_eq!(
            s.snapshot_json().unwrap(),
            restored.snapshot_json().unwrap()
        );
        assert_eq!(
            s.game.units.get(id).unwrap().movement_start,
            Some(Mp::from_whole(base + 1))
        );
        no_step(&mut s, id, PlotId(base as u32 + 2));
        assert_eq!(s.game.rng, rng);
    }
}

#[test]
fn closed_starts_never_refund_on_entry_and_next_turn_reevaluates() {
    for (kind, base) in [(UnitKind::HeavyChariot, 2), (UnitKind::WarCart, 3)] {
        for (feature, hills) in [
            (Some(Feature::Woods), false),
            (Some(Feature::Rainforest), false),
            (Some(Feature::Marsh), false),
            (None, true),
        ] {
            let mut s = fixture();
            let id = add(&mut s, kind);
            let tile = s.game.board.get_mut(PlotId(0)).unwrap();
            tile.feature = feature;
            tile.hills = hills;
            activate(&mut s);
            assert_eq!(budget(&s, id), Mp::from_whole(base));
            for i in 1..=base {
                step(&mut s, id, PlotId(i as u32));
            }
            no_step(&mut s, id, PlotId(base as u32 + 1));
            activate(&mut s);
            assert_eq!(budget(&s, id), Mp::from_whole(base + 1));
        }
    }
}

#[test]
fn capabilities_are_authoritative_and_do_not_leak_to_other_template_uniques() {
    for (kind, base) in [(UnitKind::HeavyChariot, 2), (UnitKind::WarCart, 3)] {
        let mut s = fixture();
        let id = add(&mut s, kind);
        Arc::make_mut(&mut s.rules)
            .units
            .get_mut(kind)
            .unwrap()
            .start_movement_bonus = None;
        activate(&mut s);
        assert_eq!(budget(&s, id), Mp::from_whole(base));
        Arc::make_mut(&mut s.rules)
            .units
            .get_mut(kind)
            .unwrap()
            .start_movement_bonus = Some(StartMovementBonus {
            condition: StartMovementCondition::OpenTerrain,
            amount: 3,
        });
        activate(&mut s);
        assert_eq!(budget(&s, id), Mp::from_whole(base + 3));
    }
    let rules = stock_ruleset();
    assert_eq!(
        rules.units[UnitKind::MaryannuChariotArcher]
            .start_movement_bonus
            .unwrap()
            .amount,
        2
    );
    assert!(rules.units[UnitKind::Knight].start_movement_bonus.is_none());
    assert!(rules.units[UnitKind::Mamluk].start_movement_bonus.is_none());
}

#[test]
fn logistics_and_escorts_use_chariot_activation_budget() {
    for (kind, base) in [(UnitKind::HeavyChariot, 2), (UnitKind::WarCart, 3)] {
        for mobility in [None, Some(false), Some(true)] {
            let mut s = fixture();
            let id = add(&mut s, kind);
            s.game
                .players
                .get_mut(A)
                .unwrap()
                .policies
                .insert(PolicyKind::Logistics);
            s.game
                .players
                .get_mut(A)
                .unwrap()
                .civics
                .insert(CivicId::Mercantilism);
            configuration_fixture::repair(&mut s, A);
            s.game.board.get_mut(PlotId(0)).unwrap().owner = Some(A);
            let peer = mobility.map(|lend| {
                Arc::make_mut(&mut s.rules)
                    .units
                    .get_mut(kind)
                    .unwrap()
                    .escort_mobility = lend;
                let peer = add(&mut s, UnitKind::Builder);
                s.execute(
                    A,
                    Command::System(SystemCommand::Tactics(Tactical::LinkEscort {
                        military: id,
                        civilian: peer,
                    })),
                )
                .unwrap();
                peer
            });
            activate(&mut s);
            let expected = if mobility == Some(false) { 3 } else { base + 2 };
            assert_eq!(budget(&s, id), Mp::from_whole(base + 2));
            for i in 1..=expected {
                step(&mut s, id, PlotId(i as u32));
            }
            no_step(&mut s, id, PlotId(expected as u32 + 1));
            if let Some(peer) = peer {
                assert_eq!(budget(&s, peer), Mp::ZERO);
                assert_eq!(
                    s.game.units.get(peer).unwrap().plot,
                    PlotId(expected as u32)
                );
            }
        }
    }
}

#[test]
fn land_only_profile_and_feature_approximations_remain_shared() {
    for (kind, base) in [(UnitKind::HeavyChariot, 2), (UnitKind::WarCart, 3)] {
        let mut s = fixture();
        let id = add(&mut s, kind);
        let rng = s.game.rng.clone();
        for feature in [
            None,
            Some(Feature::Floodplains),
            Some(Feature::Oasis),
            Some(Feature::Geothermal),
        ] {
            s.game.board.get_mut(PlotId(0)).unwrap().feature = feature;
            assert_eq!(
                readiness::movement_allowance(&s.rules, &s.game, id),
                Mp::from_whole(base + 1)
            );
        }
        s.game.units.get_mut(id).unwrap().embarked = true;
        assert_eq!(
            readiness::movement_allowance(&s.rules, &s.game, id),
            Mp::from_whole(2)
        );
        s.game.units.get_mut(id).unwrap().embarked = false;
        for terrain in [Terrain::Coast, Terrain::Ocean, Terrain::Mountain] {
            s.game.board.get_mut(PlotId(0)).unwrap().terrain = terrain;
            assert_eq!(
                readiness::movement_allowance(&s.rules, &s.game, id),
                Mp::from_whole(base)
            );
        }
        assert_eq!(s.game.rng, rng);
    }
}

#[test]
fn generated_horse_camp_chariots_receive_same_deployment_readiness() {
    use c6_sim::{model::Player, npc, research::ResearchTrack};
    let mut s = fixture();
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .technologies
        .insert(TechnologyId::Wheel);
    let owner = s.game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        civilization: Some(PlayerCivilization::Barbarian),
        // Start with research synchronized to isolate the RNG use of camp deployment.
        technologies: [
            TechnologyId::Sailing,
            TechnologyId::BronzeWorking,
            TechnologyId::Shipbuilding,
            TechnologyId::Wheel,
        ]
        .into_iter()
        .collect(),
        research: ResearchTrack {
            selected: Some(ResearchKey::Technology(TechnologyId::Pottery)),
            ..Default::default()
        },
        ..Default::default()
    });
    let home = PlotId(50);
    npc::place_camp(&mut s.game, home).unwrap();
    let turn = s.game.turn;
    let camp = s.game.world.camps.get_mut(&home).unwrap();
    camp.kind = npc::CampKind::Horse;
    camp.next_spawn_turn = turn;
    let rng = s.game.rng.clone();
    npc::on_round(&s.rules, &mut s.game);
    let (id, unit) = s
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == owner && u.kind == UnitKind::HeavyChariot)
        .unwrap();
    assert_eq!(unit.movement, Mp::from_whole(3));
    assert_eq!(unit.movement_start, Some(Mp::from_whole(3)));
    assert_eq!(
        readiness::movement_allowance(&s.rules, &s.game, id),
        unit.movement
    );
    assert_eq!(s.game.rng, rng);
}
