use crate::{
    action_space::ActionSpace,
    engine::{Decision, Error, Obligation, Simulator},
    ids::PlayerId,
    player_view::PlayerView,
    research::planning::Compiled,
    rules::{DecisionRules, compiled_units::CompiledUnits},
    visibility::Observation,
};

/// An owned export of a player's observation and choices at one decision boundary.
#[derive(Debug)]
pub struct DecisionFrame {
    observation: Observation,
    action_space: ActionSpace,
}

impl DecisionFrame {
    pub(crate) fn new(observation: Observation, action_space: ActionSpace) -> Self {
        Self {
            observation,
            action_space,
        }
    }

    pub fn player(&self) -> PlayerId {
        self.observation.player_id
    }

    pub fn turn(&self) -> u32 {
        self.observation.turn
    }

    pub fn observation(&self) -> &Observation {
        &self.observation
    }

    pub fn action_space(&self) -> &ActionSpace {
        &self.action_space
    }

    pub fn obligations(&self) -> &[Obligation] {
        &self.action_space.obligations
    }
}

impl From<DecisionFrame> for Decision {
    fn from(frame: DecisionFrame) -> Self {
        Decision::from_action_space(frame.player(), frame.turn(), frame.action_space)
    }
}

impl Simulator {
    /// Borrow the current actor's knowledge at this decision boundary.
    pub fn player_view(&self) -> Result<PlayerView<'_>, Error> {
        PlayerView::new(&self.rules, &self.game)
    }

    /// Export the active player's observation and structured choices.
    ///
    /// Returns `Error::GameOver` when play has ended and `Error::Invalid`
    /// if the active player's observation cannot be constructed.
    pub fn decision_frame(&self) -> Result<DecisionFrame, Error> {
        self.player_view()?.export_frame()
    }
}

pub(crate) struct DecisionIndexes<'a, 'r> {
    pub(crate) research: &'a Compiled,
    pub(crate) unit_types: &'a CompiledUnits<'r>,
}

impl<'a, 'r> DecisionIndexes<'a, 'r> {
    pub(crate) fn new(rules: &'a DecisionRules<'r>, research: &'a Compiled) -> Self {
        Self {
            research,
            unit_types: &rules.units,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{StockPolicy, run_self_play_with_action_budget};
    use super::*;
    use crate::{
        action_space::ActionFamily,
        engine::Command,
        model::{Phase, PlayerKind, Victory, VictoryKind},
        rules::Ruleset,
        setup::{GameConfig, new_game},
        visibility::{observe, observe_with_rules},
    };
    use std::sync::Arc;

    #[test]
    fn explicit_player_view_exports_match_compatibility_frames() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let mut simulator = Simulator::new(Arc::clone(&rules), game).unwrap();
        let view = simulator.player_view().unwrap();
        let authored_observation =
            observe_with_rules(&rules, &simulator.game, view.player()).unwrap();
        let encoded_observation = serde_json::to_vec(&authored_observation).unwrap();
        let encoded_choices = serde_json::to_vec(&crate::action_space::from_observation(
            &rules,
            &authored_observation,
        ))
        .unwrap();
        assert!(authored_observation.domains.world_rankings.is_some());
        assert_eq!(
            serde_json::to_vec(&view.export().unwrap()).unwrap(),
            encoded_observation
        );
        assert_eq!(
            serde_json::to_vec(&view.action_space().unwrap()).unwrap(),
            encoded_choices
        );
        let native = [
            view.export_frame().unwrap(),
            simulator.decision_frame().unwrap(),
        ];
        assert_eq!(
            serde_json::to_vec(&simulator.decision()).unwrap(),
            serde_json::to_vec(&Decision::from(view.export_frame().unwrap())).unwrap()
        );

        let session = simulator.decision_session();
        let compiled = [
            session.player_view().unwrap().export_frame().unwrap(),
            session.decision_frame().unwrap(),
        ];
        for frame in native.into_iter().chain(compiled) {
            assert_eq!(
                serde_json::to_vec(frame.observation()).unwrap(),
                encoded_observation
            );
            assert_eq!(
                serde_json::to_vec(frame.action_space()).unwrap(),
                encoded_choices
            );
        }
    }

    #[test]
    fn compatibility_observations_allow_inactive_and_finished_actors() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let mut simulator = Simulator::new(Arc::clone(&rules), game).unwrap();
        let active = simulator.game.active_player;
        let inactive = simulator
            .game
            .players
            .iter()
            .find(|(id, _)| *id != active)
            .unwrap()
            .0;
        let invalid = PlayerId(u32::MAX);
        let full = observe_with_rules(&rules, &simulator.game, inactive).unwrap();
        let basic = observe(&rules, &simulator.game, inactive).unwrap();
        assert_eq!(full.player_id, inactive);
        assert_eq!(basic.player_id, inactive);
        assert!(full.domains.world_rankings.is_some());
        assert!(basic.domains.world_rankings.is_none());
        assert!(basic.action_choices.is_none());

        simulator.game.active_player = invalid;
        assert_eq!(
            simulator.decision_frame().unwrap_err(),
            Error::Invalid("unknown player".into())
        );
        simulator.game.phase = Phase::Finished;
        assert_eq!(simulator.decision_frame().unwrap_err(), Error::GameOver);
        assert_eq!(
            observe(&rules, &simulator.game, invalid).unwrap_err(),
            "unknown player"
        );
        assert_eq!(
            observe_with_rules(&rules, &simulator.game, invalid).unwrap_err(),
            "unknown player"
        );
        simulator.game.active_player = active;
        assert_eq!(
            serde_json::to_vec(&observe(&rules, &simulator.game, inactive).unwrap()).unwrap(),
            serde_json::to_vec(&basic).unwrap()
        );
        let finished = observe_with_rules(&rules, &simulator.game, inactive).unwrap();
        assert_eq!(finished.player_id, inactive);
        assert!(finished.domains.world_rankings.is_some());
        assert!(finished.pending_obligations.is_empty());
        assert_eq!(finished.action_choices, Some(Vec::new()));

        simulator.game.phase = Phase::Decisions;
        simulator.game.world.winner = Some(Victory {
            player: active,
            kind: VictoryKind::Score,
            turn: simulator.game.turn,
        });
        assert_eq!(simulator.decision_frame().unwrap_err(), Error::GameOver);
        let legacy = simulator.decision();
        assert_eq!((legacy.player, legacy.turn), (active, simulator.game.turn));
        assert!(legacy.mandatory.is_empty());
        assert!(legacy.legal_commands.is_empty());
        assert_eq!(
            simulator.decision_session().decision_frame().unwrap_err(),
            Error::GameOver
        );
    }

    #[test]
    fn borrowed_stock_choices_match_explicit_frames_and_replay_self_play() {
        const BUDGET: u64 = 128;
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                seed: 42,
                major_players: 2,
                city_states: 1,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let mut oracle = Simulator::new(Arc::clone(&rules), game.clone()).unwrap();
        let mut replay = Simulator::new(Arc::clone(&rules), game).unwrap();
        let mut session = oracle.decision_session();
        let mut policies = None;
        let mut saw_major = false;
        let mut saw_npc = false;
        let mut saw_obligation = false;
        let mut saw_optional_major = false;
        for step in 0..BUDGET {
            let full = session.decision_frame().unwrap();
            let actions = full.action_space();
            let encoded_actions = serde_json::to_vec(actions).unwrap();
            let authored = crate::action_space::from_observation(&rules, full.observation());
            assert_eq!(actions.obligations, authored.obligations);
            assert_eq!(actions.unavailable_domains, authored.unavailable_domains);
            let barrier = actions
                .obligations
                .iter()
                .map(Obligation::priority)
                .max()
                .filter(|priority| priority.blocking_message().is_some());
            let active_families = |space: &ActionSpace| {
                space
                    .families
                    .iter()
                    .filter(|family| {
                        barrier.is_none_or(|priority| {
                            family
                                .resolves
                                .iter()
                                .any(|need| need.priority() == priority)
                        })
                    })
                    .map(|family| serde_json::to_value(family).unwrap())
                    .collect::<Vec<_>>()
            };
            let actual_families = active_families(actions);
            let expected_families = active_families(&authored);
            for (index, (actual, expected)) in
                actual_families.iter().zip(&expected_families).enumerate()
            {
                assert_eq!(
                    actual,
                    expected,
                    "family {index} changed at decision {step}, turn {}, player {:?}",
                    full.turn(),
                    full.player()
                );
            }
            assert_eq!(
                actual_families.len(),
                expected_families.len(),
                "family count changed at decision {step}, turn {}, player {:?}",
                full.turn(),
                full.player()
            );
            let authored = DecisionFrame::new(full.observation().clone(), authored);
            saw_obligation |= !full.obligations().is_empty();

            let view = session.player_view().unwrap();
            assert_eq!(view.obligations(), full.obligations());
            assert_eq!(view.can_end_turn(), actions.contains(&Command::EndTurn));
            assert_eq!(
                view.allows(&Command::EndTurn).unwrap(),
                actions.contains(&Command::EndTurn)
            );
            let expected_founders = actions.families.iter().filter_map(|family| {
                let ActionFamily::FoundCity(options) = &family.choices else {
                    return None;
                };
                let command = Command::FoundCity {
                    settler: options.settler,
                    name: options.suggested_name.clone(),
                };
                assert_eq!(view.allows(&command).unwrap(), actions.contains(&command));
                actions.contains(&command).then_some(options)
            });
            assert_eq!(
                serde_json::to_vec(&view.founding_options().collect::<Vec<_>>()).unwrap(),
                serde_json::to_vec(&expected_founders.collect::<Vec<_>>()).unwrap(),
                "founding families changed at decision {step}"
            );

            let boundary = (full.turn(), full.player());
            if policies
                .as_ref()
                .is_none_or(|(previous, _)| *previous != boundary)
            {
                assert_eq!(
                    serde_json::to_vec(&view.export().unwrap()).unwrap(),
                    serde_json::to_vec(full.observation()).unwrap(),
                    "borrowed export changed at activation {boundary:?}"
                );
                assert_eq!(
                    serde_json::to_vec(&view.action_space().unwrap()).unwrap(),
                    encoded_actions
                );
                let kind = view.kind();
                let is_major = kind == PlayerKind::Major;
                assert!(full.observation().domains.research_layout.is_some());
                assert!(full.observation().domains.research_trees.is_some());
                assert_eq!(
                    full.observation().domains.world_rankings.is_some(),
                    is_major
                );
                saw_major |= is_major;
                saw_npc |= !is_major;
                let seed = session.next_policy_seed();
                policies = Some((boundary, StockPolicy::new(kind, seed)));
            }
            let (_, policy) = policies.as_mut().unwrap();
            let view = session.player_view().unwrap();
            let obligations = view.obligations();
            let borrowed_production = obligations
                .iter()
                .any(|need| matches!(need, Obligation::Production(_)))
                && obligations.iter().all(|need| {
                    matches!(
                        need,
                        Obligation::Research | Obligation::Civic | Obligation::Production(_)
                    )
                });
            let expected = match policy {
                StockPolicy::Random(policy)
                    if !borrowed_production
                        && (!obligations.is_empty()
                            || !view.eligible_founders().is_empty()
                            || policy.activation.count >= policy.activation.budget) =>
                {
                    let mut legacy = super::super::RandomPolicy {
                        rng: policy.rng.clone(),
                        activation: policy.activation.clone(),
                    };
                    Some((legacy.choose_from_snapshot(&authored), legacy.rng.state))
                }
                StockPolicy::Random(_) => None,
                StockPolicy::Npc(policy) => {
                    let mut legacy = super::super::NpcPolicy {
                        rng: policy.rng.clone(),
                        activation: policy.activation.clone(),
                    };
                    Some((legacy.choose_from_snapshot(&authored), legacy.rng.state))
                }
            };
            let actual = policy.choose_view(&view).unwrap();
            saw_optional_major |= view.kind() == PlayerKind::Major && obligations.is_empty();
            if let Some((expected, expected_rng)) = expected {
                let actual_rng = match policy {
                    StockPolicy::Random(policy) => policy.rng.state,
                    StockPolicy::Npc(policy) => policy.rng.state,
                };
                assert_eq!(
                    actual, expected,
                    "priority choice changed at decision {step}"
                );
                assert_eq!(
                    actual_rng, expected_rng,
                    "priority RNG changed at decision {step}"
                );
            }
            let command = actual.unwrap();
            assert!(full.action_space().contains(&command), "{command:?}");
            session.execute(full.player(), command).unwrap();
        }
        drop(session);
        assert!(saw_major && saw_npc && saw_obligation && saw_optional_major);
        let summary = run_self_play_with_action_budget(&mut replay, BUDGET).unwrap();
        assert_eq!(summary.actions, BUDGET);
        assert_eq!(oracle.game.rng, replay.game.rng);
        assert_eq!(
            oracle.snapshot_json().unwrap(),
            replay.snapshot_json().unwrap()
        );
    }

    #[test]
    fn borrowed_founding_and_budget_end_turn_match_explicit_choices() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let mut sim = Simulator::new(rules, game).unwrap();
        let mut session = sim.decision_session();
        for _ in 0..8 {
            if session.player_view().unwrap().obligations().is_empty() {
                break;
            }
            let frame = session.decision_frame().unwrap();
            let command = frame
                .action_space()
                .sample(&mut crate::rng::Rng::new(17))
                .unwrap();
            session.execute(frame.player(), command).unwrap();
        }
        let view = session.player_view().unwrap();
        assert!(view.obligations().is_empty());
        let founders: Vec<_> = view.founding_options().collect();
        assert_eq!(founders.len(), 1);
        let frame = session.decision_frame().unwrap();
        for name in [" ".into(), "é".repeat(65), "é".repeat(64)] {
            let command = Command::FoundCity {
                settler: founders[0].settler,
                name,
            };
            assert_eq!(
                view.allows(&command).unwrap(),
                frame.action_space().contains(&command)
            );
        }

        let seed = 42;
        let mut oracle = super::super::RandomPolicy::with_budget(seed, 1);
        let mut stock = StockPolicy::Random(super::super::RandomPolicy::with_budget(seed, 1));
        let expected = oracle.choose_from_snapshot(&frame);
        assert!(matches!(expected, Some(Command::FoundCity { .. })));
        assert_eq!(stock.choose_view(&view).unwrap(), expected);
        let StockPolicy::Random(policy) = &stock else {
            unreachable!();
        };
        assert_ne!(policy.rng.state, seed);
        assert_eq!(policy.rng, oracle.rng);

        let expected = oracle.choose_from_snapshot(&frame);
        assert_eq!(expected, Some(Command::EndTurn));
        assert_eq!(stock.choose_view(&view).unwrap(), expected);
        let StockPolicy::Random(policy) = &stock else {
            unreachable!();
        };
        assert_eq!(policy.rng, oracle.rng);
    }
}
