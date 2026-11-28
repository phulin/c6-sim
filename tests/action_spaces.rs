use c6_sim::{action_space::*, engine::Command, ids::*, rng::Rng, rules::PolicySlot};
use std::collections::BTreeSet;

#[test]
fn six_card_loadouts_are_lazy_complete_subsets() {
    let cards = (0..120)
        .map(|i| PolicyOption {
            key: format!("card_{i:03}"),
            slot: match i % 3 {
                0 => PolicySlot::Military,
                1 => PolicySlot::Economic,
                _ => PolicySlot::Diplomatic,
            },
        })
        .collect();
    let options = PolicyLoadoutOptions {
        slots: [2, 2, 1, 1],
        maximum_cards: 6,
        quote: free_quote(),
        cards,
        current: BTreeSet::new(),
    };
    assert!(
        options.contains(
            &[
                "card_000", "card_003", "card_001", "card_004", "card_002", "card_005"
            ]
            .map(str::to_owned)
        )
    );
    assert!(
        !options.contains(&["card_000", "card_003", "card_006", "card_009"].map(str::to_owned))
    );
    assert!(!options.contains(&["card_000", "card_000"].map(str::to_owned)));
    let mut rng = Rng::new(19);
    let mut six = false;
    for _ in 0..1000 {
        let choice = options.sample(&mut rng).unwrap();
        assert!(options.contains(&choice));
        six |= choice.len() == 6;
    }
    assert!(six);
    // Storage follows card count, not choose(120,6).
    assert!(serde_json::to_vec(&options).unwrap().len() < 10_000);
}

#[test]
fn only_mandatory_families_are_sampled_when_a_decision_is_pending() {
    let mut space = ActionSpace::default();
    space.push(
        ActionFamily::Base(vec![Command::EndTurn]),
        Availability::Known,
        vec![],
    );
    space.push(
        ActionFamily::Base(vec![Command::ChooseResearch {
            technology: "pottery".into(),
        }]),
        Availability::Known,
        vec![c6_sim::engine::Obligation::Research],
    );
    for seed in 0..20 {
        assert!(matches!(
            space.sample(&mut Rng::new(seed)),
            Some(Command::ChooseResearch { .. })
        ));
    }
}

fn policy_fixture() -> c6_sim::Simulator {
    let rules = std::sync::Arc::new(c6_sim::content::stock_ruleset());
    let game = c6_sim::setup::new_game(
        &rules,
        c6_sim::GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    c6_sim::Simulator::new(rules, game).unwrap()
}

#[test]
fn promotion_families_require_xp_or_saved_credit_and_a_ready_owned_unit() {
    use c6_sim::{
        MovementPoints,
        systems::SystemCommand as S,
        tactics::{self, Command as T},
    };
    let mut sim = policy_fixture();
    let view = sim.player_view().unwrap();
    let (unit, promotion) = view
        .owned_units()
        .find_map(|(id, unit)| {
            tactics::promotion_choices(&sim.rules, unit)
                .first()
                .map(|&key| (id, key))
        })
        .unwrap();
    let command = Command::System(S::Tactics(T::Promote {
        unit,
        promotion: promotion.into(),
    }));
    let owned = sim.game.units.get_mut(unit).unwrap();
    owned.experience = 0;
    owned.movement = MovementPoints::from_whole(2);
    sim.game.systems.tactics.free_promotions.remove(&unit);
    let selectable = |sim: &c6_sim::Simulator| {
        let view = sim.player_view().unwrap();
        let allowed = view.allows(&command).unwrap();
        assert_eq!(view.can_promote(unit, promotion), allowed);
        assert_eq!(view.action_space().unwrap().contains(&command), allowed);
        allowed
    };
    assert!(!selectable(&sim));

    sim.game.units.get_mut(unit).unwrap().experience = 15;
    assert!(selectable(&sim));

    sim.game.units.get_mut(unit).unwrap().experience = 0;
    sim.game.systems.tactics.free_promotions.insert(unit, 1);
    assert!(selectable(&sim));

    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(0);
    assert!(!selectable(&sim));
}

#[test]
fn parameterized_congress_emergencies_and_unicode_band_names_are_complete() {
    use c6_sim::{
        congress::{Command as C, EmergencyCommand as E},
        rock_bands::Command as B,
        systems::SystemCommand as S,
    };
    let aid = ActionFamily::CongressAid(c6_sim::congress::AidOptions {
        competition: 3,
        min_gold: 1,
        max_gold: 1_000_000,
    });
    assert!(
        aid.contains(&Command::System(S::Congress(C::Emergency(E::SendAid {
            competition: 3,
            gold: 734_221
        }))))
    );
    let invitation = ActionFamily::CongressInvitation(c6_sim::congress::InvitationOptions {
        required_approval: None,
        competition: 4,
        max_votes: 100,
        price: Default::default(),
    });
    assert!(
        invitation.contains(&Command::System(S::Congress(C::Emergency(E::Vote {
            competition: 4,
            approve: false,
            votes: 73
        }))))
    );
    let naming = ActionFamily::RockBandName(RockBandNameOptions {
        unit: UnitId(2),
        name: BandNameConstraint { max_characters: 80 },
        suggested_name: "Example".into(),
    });
    assert!(naming.contains(&Command::System(S::RockBand(B::Name {
        unit: UnitId(2),
        name: "🎸".repeat(80)
    }))));
    assert!(!naming.contains(&Command::System(S::RockBand(B::Name {
        unit: UnitId(2),
        name: "🎸".repeat(81)
    }))));
    assert!(!naming.contains(&Command::System(S::RockBand(B::Name {
        unit: UnitId(2),
        name: "Control\n".into()
    }))));
}

#[test]
fn escort_orders_check_the_visible_stacking_layer_of_both_units() {
    use c6_sim::{
        GameConfig, Simulator,
        model::{Terrain, Unit},
        rules::Ruleset,
        systems::SystemCommand,
        tactics::Command as Tactics,
    };
    use std::sync::Arc;

    let rules = Arc::new(Ruleset::stock());
    let game = c6_sim::setup::new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let (civilian, settler) = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == "settler")
        .unwrap();
    let from = settler.plot;
    let military = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == "warrior")
        .unwrap()
        .0;
    sim.game.units.get_mut(military).unwrap().plot = from;
    let to = sim
        .game
        .board
        .neighbors(from)
        .into_iter()
        .find(|plot| {
            sim.game
                .board
                .get(*plot)
                .is_some_and(c6_sim::query::is_passable_land)
                && c6_sim::geography::passable(&sim.game, *plot)
                && !sim.game.units.iter().any(|(_, unit)| unit.plot == *plot)
        })
        .unwrap();
    sim.execute(
        actor,
        Command::System(SystemCommand::Tactics(Tactics::LinkEscort {
            military,
            civilian,
        })),
    )
    .unwrap();

    let order = Command::MoveUnit { unit: civilian, to };
    let blocker = sim.game.units.insert(Unit {
        owner: actor,
        kind: "slinger".into(),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(1),
        plot: to,
        ..Unit::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(blocker);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(c6_sim::query::can_enter(
        &sim.rules, &sim.game, civilian, to
    ));
    assert!(!c6_sim::query::can_enter(
        &sim.rules, &sim.game, military, to
    ));
    assert!(!sim.player_view().unwrap().allows(&order).unwrap());
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, order.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    sim.game.units.remove(blocker).unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .units
        .retain(|id| *id != blocker);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(sim.player_view().unwrap().allows(&order).unwrap());

    let player = sim.game.players.get_mut(actor).unwrap();
    player.visible.remove(&to);
    let mut mountain = player.known_plots.remove(&to).unwrap();
    mountain.terrain = Terrain::Mountain;
    player.known_plots.insert(to, mountain);
    assert!(!sim.player_view().unwrap().allows(&order).unwrap());

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .remove(&to);
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    sim.execute(actor, order).unwrap();
    assert_eq!(sim.game.units.get(civilian).unwrap().plot, to);
    assert_eq!(sim.game.units.get(military).unwrap().plot, to);
}

fn free_quote() -> c6_sim::government::ConfigurationQuote {
    c6_sim::government::ConfigurationQuote {
        gold_cost: 0,
        affordable: true,
        free_opportunity: true,
        repair_required: false,
    }
}
