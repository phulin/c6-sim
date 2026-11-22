use crate::{
    action_space::{ActionSpace, from_observation_with_indexes},
    engine::{Decision, Error, Obligation, Simulator},
    ids::PlayerId,
    model::{Game, Phase},
    player_view::PlayerView,
    research::planning::Compiled,
    rules::{
        DecisionRules, Ruleset, compiled_construction::ConstructionCatalog,
        compiled_units::CompiledUnits,
    },
    visibility::{Observation, observe_decision},
};

/// The active player's observation and choices at one decision boundary.
#[derive(Debug)]
pub struct DecisionFrame {
    observation: Observation,
    action_space: ActionSpace,
}

impl DecisionFrame {
    pub(super) fn from_view(view: &PlayerView<'_>) -> Result<Self, Error> {
        let observation = view.export()?;
        let action_space = view.action_space_for(&observation);
        Ok(Self {
            observation,
            action_space,
        })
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

    /// Build a decision for the active player from a single rules-aware observation.
    ///
    /// Returns `Error::GameOver` when play has ended and `Error::Invalid`
    /// if the active player's observation cannot be constructed.
    pub fn decision_frame(&self) -> Result<DecisionFrame, Error> {
        let (observation, action_space) =
            decision_inputs(&self.rules, &self.game, DecisionInputMode::Full, None)?;
        Ok(DecisionFrame {
            observation,
            action_space,
        })
    }
}

pub(crate) struct DecisionIndexes<'a, 'r> {
    pub(crate) research: &'a Compiled,
    pub(crate) unit_types: &'a CompiledUnits<'r>,
    pub(crate) construction: ConstructionCatalog<'a, 'r>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DecisionInputMode {
    Full,
    Managed,
    /// Stock major-player compatibility after borrowed mandatory checks.
    StockOptional,
}

pub(crate) fn managed_decision_frame(
    game: &Game,
    compiled_rules: &DecisionRules<'_>,
    research: &Compiled,
) -> Result<DecisionFrame, Error> {
    let (observation, action_space) =
        managed_decision_inputs(game, DecisionInputMode::Full, compiled_rules, research)?;
    Ok(DecisionFrame {
        observation,
        action_space,
    })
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
    let indexes = DecisionIndexes {
        research,
        unit_types: &compiled_rules.units,
        construction: ConstructionCatalog::new(compiled_rules),
    };
    decision_inputs(compiled_rules.installed(), game, mode, Some(&indexes))
}

fn decision_inputs(
    rules: &Ruleset,
    game: &Game,
    mode: DecisionInputMode,
    indexes: Option<&DecisionIndexes<'_, '_>>,
) -> Result<(Observation, ActionSpace), Error> {
    if game.phase == Phase::Finished || game.world.winner.is_some() {
        return Err(Error::GameOver);
    }
    let observation =
        observe_decision(rules, game, game.active_player, mode, indexes).map_err(Error::Invalid)?;
    let action_space = from_observation_with_indexes(rules, &observation, indexes, mode);
    Ok((observation, action_space))
}

#[cfg(test)]
mod tests {
    use super::super::{Policy, StockPolicy, run_self_play_with_action_budget};
    use super::*;
    use crate::{
        action_space::ActionFamily,
        engine::Command,
        model::PlayerKind,
        setup::{GameConfig, new_game},
    };
    use std::sync::Arc;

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
        let (mut borrowed, mut optional_compatibility, mut obligation_compatibility, mut npc) =
            (0, 0, 0, 0);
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
            let mut used_compatibility = false;
            let actual = selective_policy
                .choose_view(&view, |_| {
                    used_compatibility = true;
                    Ok((observation, actions))
                })
                .unwrap();
            match (
                view.kind(),
                used_compatibility,
                view.obligations().is_empty(),
            ) {
                (PlayerKind::Major, false, _) => borrowed += 1,
                (PlayerKind::Major, true, true) => optional_compatibility += 1,
                (PlayerKind::Major, true, false) => obligation_compatibility += 1,
                _ => npc += 1,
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
        assert!(borrowed > 0 && optional_compatibility > 0);
        eprintln!(
            "{BUDGET} decisions: {borrowed} borrowed, {optional_compatibility} optional compatibility, {obligation_compatibility} mandatory compatibility, {npc} NPC"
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
        let no_export = |_| panic!("stock policy requested eager decision inputs");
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
