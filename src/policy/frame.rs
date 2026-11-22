use crate::{
    action_space::{ActionSpace, from_observation_with_indexes},
    engine::{Decision, Error, Obligation, Simulator},
    ids::PlayerId,
    model::{Game, Phase},
    research::planning::Compiled,
    rules::{
        DecisionRules, Ruleset,
        compiled_units::{CompiledUnits, ConstructionUnitCatalog},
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
    /// Build a decision for the active player from a single rules-aware observation.
    ///
    /// Returns `Error::GameOver` when play has ended and `Error::Invalid`
    /// if the active player's observation cannot be constructed.
    pub fn decision_frame(&self) -> Result<DecisionFrame, Error> {
        let (observation, action_space) = decision_inputs(&self.rules, &self.game, true, None)?;
        Ok(DecisionFrame {
            observation,
            action_space,
        })
    }
}

pub(crate) struct DecisionIndexes<'a, 'r> {
    pub(crate) research: &'a Compiled,
    pub(crate) unit_types: &'a CompiledUnits<'r>,
    pub(crate) construction_units: ConstructionUnitCatalog<'a, 'r>,
}

pub(crate) fn managed_decision_frame(
    game: &Game,
    compiled_rules: &DecisionRules<'_>,
    research: &Compiled,
) -> Result<DecisionFrame, Error> {
    let (observation, action_space) =
        managed_decision_inputs(game, true, compiled_rules, research)?;
    Ok(DecisionFrame {
        observation,
        action_space,
    })
}

pub(crate) fn self_play_inputs(
    game: &Game,
    compiled_rules: &DecisionRules<'_>,
    research: &Compiled,
) -> Result<(Observation, ActionSpace), Error> {
    managed_decision_inputs(game, false, compiled_rules, research)
}

fn managed_decision_inputs(
    game: &Game,
    include_display_fields: bool,
    compiled_rules: &DecisionRules<'_>,
    research: &Compiled,
) -> Result<(Observation, ActionSpace), Error> {
    let indexes = DecisionIndexes {
        research,
        unit_types: &compiled_rules.units,
        construction_units: ConstructionUnitCatalog::new(&compiled_rules.units),
    };
    decision_inputs(
        compiled_rules.installed(),
        game,
        include_display_fields,
        Some(&indexes),
    )
}

fn decision_inputs(
    rules: &Ruleset,
    game: &Game,
    include_display_fields: bool,
    indexes: Option<&DecisionIndexes<'_, '_>>,
) -> Result<(Observation, ActionSpace), Error> {
    if game.phase == Phase::Finished || game.world.winner.is_some() {
        return Err(Error::GameOver);
    }
    let observation = observe_decision(
        rules,
        game,
        game.active_player,
        include_display_fields,
        indexes,
    )
    .map_err(Error::Invalid)?;
    let action_space = from_observation_with_indexes(rules, &observation, indexes);
    Ok((observation, action_space))
}

#[cfg(test)]
mod tests {
    use super::super::{Policy, StockPolicy, run_self_play_with_action_budget};
    use super::*;
    use crate::{
        model::PlayerKind,
        setup::{GameConfig, new_game},
    };
    use std::sync::Arc;

    #[test]
    fn self_play_inputs_preserve_ordered_choices_and_seeded_stock_policies() {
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
        for step in 0..BUDGET {
            let full = session.decision_frame().unwrap();
            let (observation, actions) = session.self_play_inputs().unwrap();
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

            let boundary = (full.turn(), full.player());
            if policies
                .as_ref()
                .is_none_or(|(previous, _, _)| *previous != boundary)
            {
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
                policies = Some((
                    boundary,
                    StockPolicy::new(kind, seed),
                    StockPolicy::new(kind, seed),
                ));
            }
            let (_, full_policy, selective_policy) = policies.as_mut().unwrap();
            let (expected, expected_rng) = match full_policy {
                StockPolicy::Random(policy) => (policy.choose_frame(&full), policy.rng.state),
                StockPolicy::Npc(policy) => (policy.choose_frame(&full), policy.rng.state),
            };
            let actual = selective_policy.choose(&observation, &actions);
            let actual_rng = match selective_policy {
                StockPolicy::Random(policy) => policy.rng.state,
                StockPolicy::Npc(policy) => policy.rng.state,
            };
            assert_eq!(actual, expected, "stock choice changed at decision {step}");
            assert_eq!(
                actual_rng, expected_rng,
                "policy RNG changed at decision {step}"
            );
            session.execute(full.player(), expected.unwrap()).unwrap();
        }
        drop(session);
        assert!(saw_major && saw_npc && saw_obligation);
        let summary = run_self_play_with_action_budget(&mut selective, BUDGET).unwrap();
        assert_eq!(summary.actions, BUDGET);
        assert_eq!(oracle.game.rng, selective.game.rng);
        assert!(oracle.snapshot_json().unwrap() == selective.snapshot_json().unwrap());
    }
}
