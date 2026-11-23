use crate::{
    action_space::ActionSpace,
    engine::{Decision, Error, Obligation, Simulator},
    ids::PlayerId,
    model::Game,
    player_view::PlayerView,
    research::planning::Compiled,
    rules::{
        DecisionRules, Ruleset, compiled_construction::ConstructionCatalog,
        compiled_units::CompiledUnits,
    },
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

    pub(super) fn from_view(view: &PlayerView<'_>) -> Result<Self, Error> {
        view.export_frame()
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

    pub(super) fn to_legacy(&self) -> Decision {
        Self::legacy_decision(&self.observation, self.action_space.clone())
    }

    fn legacy_decision(observation: &Observation, action_space: ActionSpace) -> Decision {
        Decision {
            player: observation.player_id,
            turn: observation.turn,
            mandatory: action_space.obligations.clone(),
            legal_commands: action_space.representative_commands(),
            action_space,
        }
    }
}

impl From<DecisionFrame> for Decision {
    fn from(frame: DecisionFrame) -> Self {
        DecisionFrame::legacy_decision(&frame.observation, frame.action_space)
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
    pub(crate) construction: ConstructionCatalog<'a, 'r>,
}

impl<'a, 'r> DecisionIndexes<'a, 'r> {
    pub(crate) fn new(rules: &'a DecisionRules<'r>, research: &'a Compiled) -> Self {
        Self {
            research,
            unit_types: &rules.units,
            construction: ConstructionCatalog::new(rules),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DecisionInputMode {
    Full,
    Managed,
}

pub(crate) fn self_play_inputs(
    game: &Game,
    compiled_rules: &DecisionRules<'_>,
    research: &Compiled,
    mode: DecisionInputMode,
) -> Result<(Observation, ActionSpace), Error> {
    managed_decision_inputs(game, mode, compiled_rules, research)
}

fn managed_decision_inputs(
    game: &Game,
    mode: DecisionInputMode,
    compiled_rules: &DecisionRules<'_>,
    research: &Compiled,
) -> Result<(Observation, ActionSpace), Error> {
    let indexes = DecisionIndexes::new(compiled_rules, research);
    decision_inputs(compiled_rules.installed(), game, mode, Some(&indexes))
}

fn decision_inputs(
    rules: &Ruleset,
    game: &Game,
    mode: DecisionInputMode,
    indexes: Option<&DecisionIndexes<'_, '_>>,
) -> Result<(Observation, ActionSpace), Error> {
    PlayerView::new(rules, game)?.export_inputs(mode, indexes)
}

#[cfg(test)]
mod tests {
    use super::super::{Policy, StockPolicy, run_self_play_with_action_budget};
    use super::*;
    use crate::{
        action_space::ActionFamily,
        engine::Command,
        model::{Phase, PlayerKind, Victory, VictoryKind},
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
            serde_json::to_vec(&native[0].to_legacy()).unwrap()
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
    fn self_play_inputs_preserve_ordered_choices_and_replay_stock_policies() {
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
        let mut selective = Simulator::new(Arc::clone(&rules), game).unwrap();
        let mut session = oracle.decision_session();
        let mut policies = None;
        let mut saw_major = false;
        let mut saw_npc = false;
        let mut saw_obligation = false;
        let (mut borrowed, mut borrowed_optional, mut npc) = (0, 0, 0);
        for step in 0..BUDGET {
            let full = session.decision_frame().unwrap();
            let (observation, actions) = session
                .self_play_inputs(DecisionInputMode::Managed)
                .unwrap();
            assert_eq!(actions.obligations, full.obligations());
            let encoded_actions = serde_json::to_vec(&actions).unwrap();
            assert!(
                encoded_actions == serde_json::to_vec(full.action_space()).unwrap(),
                "action space changed at decision {step}"
            );
            let authored = crate::action_space::from_observation(&rules, &observation);
            assert!(
                encoded_actions == serde_json::to_vec(&authored).unwrap(),
                "compiled action discovery changed the authored action order at decision {step}"
            );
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
                let mut projected = full.observation().clone();
                let kind = projected.player.kind;
                assert!(projected.domains.research_layout.take().is_some());
                assert!(projected.domains.research_trees.is_some());
                let is_major = kind == PlayerKind::Major;
                assert_eq!(projected.domains.world_rankings.take().is_some(), is_major);
                let selective = observation.construction.as_ref().unwrap();
                for (city, facts) in &mut projected.construction.as_mut().unwrap().cities {
                    let selected = &selective.cities[city];
                    facts
                        .unit_recruitment
                        .retain(|order, _| selected.unit_recruitment.contains_key(order));
                    facts
                        .building_restrictions
                        .retain(|kind, _| selected.building_restrictions.contains_key(kind));
                    facts
                        .project_restrictions
                        .retain(|kind, _| selected.project_restrictions.contains_key(kind));
                    facts
                        .prices
                        .retain(|item, _| selected.prices.contains_key(item));
                }
                assert!(
                    serde_json::to_vec(&observation).unwrap()
                        == serde_json::to_vec(&projected).unwrap(),
                    "policy observation changed at activation {boundary:?}"
                );
                saw_major |= is_major;
                saw_npc |= !is_major;
                let seed = session.next_policy_seed();
                policies = Some((boundary, StockPolicy::new(kind, seed)));
            }
            let (_, selective_policy) = policies.as_mut().unwrap();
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
            let expected = match selective_policy {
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
                    Some((legacy.choose_frame(&full), legacy.rng.state))
                }
                StockPolicy::Random(_) => None,
                StockPolicy::Npc(policy) => {
                    let mut legacy = super::super::NpcPolicy {
                        rng: policy.rng.clone(),
                        activation: policy.activation.clone(),
                    };
                    Some((legacy.choose_frame(&full), legacy.rng.state))
                }
            };
            let actual = selective_policy
                .choose_view(&view, || {
                    assert_ne!(view.kind(), PlayerKind::Major);
                    npc += 1;
                    Ok((observation, actions))
                })
                .unwrap();
            if view.kind() == PlayerKind::Major {
                borrowed += 1;
                borrowed_optional += usize::from(view.obligations().is_empty());
            }
            if let Some((expected, expected_rng)) = expected {
                let actual_rng = match selective_policy {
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
        assert!(saw_major && saw_npc && saw_obligation);
        assert!(borrowed > 0 && borrowed_optional > 0 && npc > 0);
        eprintln!(
            "{BUDGET} decisions: {borrowed} borrowed major ({borrowed_optional} optional), {npc} projected NPC"
        );
        let summary = run_self_play_with_action_budget(&mut selective, BUDGET).unwrap();
        assert_eq!(summary.actions, BUDGET);
        assert_eq!(oracle.game.rng, selective.game.rng);
        assert!(oracle.snapshot_json().unwrap() == selective.snapshot_json().unwrap());
    }

    #[test]
    fn stock_founding_and_budget_end_turn_skip_legacy_inputs() {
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
        let expected = oracle.choose_frame(&frame);
        assert!(matches!(expected, Some(Command::FoundCity { .. })));
        let no_export = || panic!("stock policy requested eager decision inputs");
        assert_eq!(stock.choose_view(&view, no_export).unwrap(), expected);
        let StockPolicy::Random(policy) = &stock else {
            unreachable!();
        };
        assert_ne!(policy.rng.state, seed);
        assert_eq!(policy.rng, oracle.rng);

        let expected = oracle.choose_frame(&frame);
        assert_eq!(expected, Some(Command::EndTurn));
        assert_eq!(stock.choose_view(&view, no_export).unwrap(), expected);
        let StockPolicy::Random(policy) = &stock else {
            unreachable!();
        };
        assert_eq!(policy.rng, oracle.rng);
    }
}
