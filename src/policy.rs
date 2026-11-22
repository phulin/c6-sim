//! External policies. Their private random stream never advances gameplay RNG.
//! NPC priorities are approximate strategies, not the original game's AI.
mod families;
mod frame;
mod npc;
mod required;
pub use frame::DecisionFrame;
pub(crate) use frame::{
    DecisionIndexes, DecisionInputMode, managed_decision_frame, self_play_inputs,
};
pub use npc::NpcPolicy;

use crate::action_space::{ActionFamily, ActionSpace};
use crate::engine::{Command, Decision, Error, Simulator};
use crate::ids::PlayerId;
use crate::model::{Phase, PlayerKind};
use crate::player_view::PlayerView;
use crate::rng::Rng;
use crate::visibility::Observation;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::ControlFlow;

pub trait Policy {
    /// Select an action from the current actor's borrowed knowledge.
    fn choose_view(&mut self, view: &PlayerView<'_>) -> Result<Option<Command>, Error> {
        Ok(self.choose_frame(&DecisionFrame::from_view(view)?))
    }

    /// Select from the structured action space using only actor knowledge.
    fn choose_frame(&mut self, frame: &DecisionFrame) -> Option<Command> {
        self.choose(frame.observation(), &frame.to_legacy())
    }

    /// Compatibility entry point for policies taking separate observation and decision values.
    fn choose(&mut self, observation: &Observation, decision: &Decision) -> Option<Command>;
}

#[derive(Clone, Debug)]
struct Activation {
    current: Option<(u32, PlayerId)>,
    used: Vec<Command>,
    count: usize,
    budget: usize,
}
impl Activation {
    fn new(budget: usize) -> Self {
        Self {
            current: None,
            used: Vec::new(),
            count: 0,
            budget: budget.max(1),
        }
    }
    fn begin(&mut self, turn: u32, player: PlayerId) {
        if self.current != Some((turn, player)) {
            self.current = Some((turn, player));
            self.used.clear();
            self.count = 0;
        }
    }
    fn unused(&self, c: &Command) -> bool {
        !self.used.contains(c)
    }
    fn can_choose_optional(&self, command: &Command) -> bool {
        self.unused(command)
            && !matches!(
                command,
                Command::ChooseResearch { .. }
                    | Command::ChooseCivic { .. }
                    | Command::ChooseResearchDestination { .. }
                    | Command::CancelResearchDestination { .. }
                    | Command::SetProduction { .. }
                    | Command::EditProductionQueue { .. }
                    | Command::AutomateExploration { .. }
            )
    }
    fn record(&mut self, c: &Command) {
        self.used.push(c.clone());
        self.count += 1;
    }
}
/// Placeholder major-player AI. Mandatory decisions precede optional actions.
///
/// With mandatory Production pending, the borrowed policy draws a city or
/// research track, then a construction category for the chosen city. Within
/// that category it draws an item, then chooses between its admitted ways to
/// start production. Empty choices are skipped deterministically. This gives
/// cities, tracks, and categories their own weights independent of item count.
///
/// For optional actions from a borrowed view, the policy draws an action kind,
/// then an owned unit, city, or purchase group, then a selectable order.
/// Empty choices are removed from subsequent draws for that decision. The
/// compatibility kind covers remaining advertised families, including End Turn,
/// which is forced at the action budget. This schedule is seeded and deterministic.
/// The frame and legacy entry points sample the exported action families.
pub struct RandomPolicy {
    rng: Rng,
    activation: Activation,
}
impl RandomPolicy {
    pub fn new(seed: u64) -> Self {
        Self::with_budget(seed, 48)
    }
    pub fn with_budget(seed: u64, budget: usize) -> Self {
        Self {
            rng: Rng::new(seed),
            activation: Activation::new(budget),
        }
    }
    fn choose_available(&mut self, space: &ActionSpace) -> Option<Command> {
        let mandatory = !space.obligations.is_empty();
        if !mandatory && self.activation.count >= self.activation.budget {
            return space
                .contains(&Command::EndTurn)
                .then_some(Command::EndTurn);
        }
        if !mandatory {
            let founding = space
                .families
                .iter()
                .filter(|f| matches!(f.choices, ActionFamily::FoundCity(_)));
            if let Some(command) =
                ActionSpace::sample_families(&mut self.rng, founding, &[], ActionFamily::sample)
            {
                self.activation.record(&command);
                return Some(command);
            }
        }
        self.choose_remaining(space)
    }

    fn choose_borrowed_priority(
        &mut self,
        view: &PlayerView<'_>,
    ) -> Result<ControlFlow<Option<Command>>, Error> {
        self.activation.begin(view.turn(), view.player());
        if !view.obligations().is_empty() {
            let required = self.choose_required(view)?;
            if let ControlFlow::Break(Some(command)) = &required {
                self.activation.record(command);
            }
            return Ok(required);
        }
        if self.activation.count >= self.activation.budget {
            return Ok(ControlFlow::Break(view.end_turn_option()));
        }
        let founders = view.eligible_founders();
        if let Ok(count) = u32::try_from(founders.len())
            && let Some(index) = self.rng.below(count)
        {
            let settler = founders[index as usize];
            let command = Command::FoundCity {
                settler,
                name: view.founding_option(settler).suggested_name,
            };
            self.activation.record(&command);
            return Ok(ControlFlow::Break(Some(command)));
        }
        Ok(ControlFlow::Continue(()))
    }

    fn choose_remaining(&mut self, space: &ActionSpace) -> Option<Command> {
        let mandatory = !space.obligations.is_empty();
        let sample = |family: &ActionFamily, rng: &mut Rng| {
            if mandatory {
                family.sample(rng)
            } else {
                family.sample_with_base_filter(rng, |c| self.activation.can_choose_optional(c))
            }
        };
        for _ in 0..32 {
            let Some(command) = ActionSpace::sample_families(
                &mut self.rng,
                space
                    .families
                    .iter()
                    .filter(|family| !matches!(family.choices, ActionFamily::MoveTo(_))),
                &space.obligations,
                sample,
            ) else {
                break;
            };
            if mandatory || self.activation.unused(&command) {
                self.activation.record(&command);
                return Some(command);
            }
        }
        ((mandatory || self.activation.unused(&Command::EndTurn))
            && space.contains(&Command::EndTurn))
        .then_some(Command::EndTurn)
    }
}
impl Policy for RandomPolicy {
    fn choose_view(&mut self, view: &PlayerView<'_>) -> Result<Option<Command>, Error> {
        self.choose_stock_view(view, || {
            if view.obligations().is_empty() {
                view.stock_optional_actions()
            } else {
                view.action_space()
            }
        })
    }

    fn choose_frame(&mut self, frame: &DecisionFrame) -> Option<Command> {
        self.activation.begin(frame.turn(), frame.player());
        self.choose_available(frame.action_space())
    }

    fn choose(&mut self, _: &Observation, decision: &Decision) -> Option<Command> {
        self.activation.begin(decision.turn, decision.player);
        let mut space = Cow::Borrowed(&decision.action_space);
        if space.obligations != decision.mandatory {
            space.to_mut().obligations.clone_from(&decision.mandatory);
        }
        self.choose_available(&space)
    }
}

enum StockPolicy {
    Random(RandomPolicy),
    Npc(NpcPolicy),
}

impl StockPolicy {
    fn new(kind: PlayerKind, seed: u64) -> Self {
        if kind == PlayerKind::Major {
            Self::Random(RandomPolicy::new(seed))
        } else {
            Self::Npc(NpcPolicy::new(seed))
        }
    }

    fn choose_view(
        &mut self,
        view: &PlayerView<'_>,
        legacy_inputs: impl FnOnce(DecisionInputMode) -> Result<(Observation, ActionSpace), Error>,
    ) -> Result<Option<Command>, Error> {
        match self {
            Self::Random(policy) => policy.choose_stock_view(view, || {
                let mode = if view.obligations().is_empty() {
                    DecisionInputMode::StockOptional
                } else {
                    DecisionInputMode::Managed
                };
                legacy_inputs(mode).map(|(_, actions)| actions)
            }),
            Self::Npc(policy) => {
                policy.choose_stock_view(view, || legacy_inputs(DecisionInputMode::Managed))
            }
        }
    }
}

#[cfg(test)]
mod borrowed_research_tests {
    use super::*;
    use crate::{
        rules::Ruleset,
        setup::{GameConfig, new_game},
    };
    use std::sync::Arc;

    #[test]
    fn stock_policy_resolves_research_without_legacy_inputs() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                width: 24,
                height: 16,
                seed: 37,
                major_players: 2,
                city_states: 0,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let mut sim = Simulator::new(rules, game).unwrap();
        let mut session = sim.decision_session();
        let mut borrowed = StockPolicy::Random(RandomPolicy::new(17));
        let mut legacy = RandomPolicy::new(17);
        for remaining in [2, 1] {
            let frame = session.decision_frame().unwrap();
            let view = session.player_view().unwrap();
            assert_eq!(view.obligations().len(), remaining);
            let command = borrowed
                .choose_view(&view, |_| {
                    panic!("research requested a compatibility export")
                })
                .unwrap()
                .unwrap();
            assert_eq!(Some(&command), legacy.choose_frame(&frame).as_ref());
            assert!(view.allows(&command).unwrap());
            let StockPolicy::Random(borrowed) = &borrowed else {
                unreachable!()
            };
            assert_eq!(borrowed.rng, legacy.rng);
            assert_eq!(borrowed.activation.used, legacy.activation.used);
            session.execute(frame.player(), command).unwrap();
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArenaSummary {
    pub seed: u64,
    pub turn: u32,
    pub actions: u64,
    pub finished: bool,
    pub winner: Option<crate::model::Victory>,
    pub players: usize,
    pub cities: usize,
    pub units: usize,
}
/// Stock policies receive the active player's borrowed knowledge at each decision.
/// Seeds come from the persisted policy stream at each activation; activation-boundary resumes reproduce.
/// Mid-activation snapshots preserve gameplay, but not an external policy's private history.
pub fn run_self_play(sim: &mut Simulator) -> Result<ArenaSummary, String> {
    run_self_play_inner(sim, None)
}

/// Run at most `action_budget` actions without changing the match's turn limit or victory rules.
pub fn run_self_play_with_action_budget(
    sim: &mut Simulator,
    action_budget: u64,
) -> Result<ArenaSummary, String> {
    run_self_play_inner(sim, Some(action_budget))
}

fn run_self_play_inner(
    sim: &mut Simulator,
    action_budget: Option<u64>,
) -> Result<ArenaSummary, String> {
    let safety_limit = sim.game.world.finite_turn_limit().map(|limit| {
        u64::from(limit.get())
            .saturating_add(1)
            .saturating_mul(sim.game.players.len() as u64)
            .saturating_mul(512)
    });
    let mut policies = BTreeMap::new();
    let mut activation = None;
    let mut actions = 0u64;
    let mut session = sim.decision_session();
    while action_budget.is_none_or(|budget| actions < budget) {
        let view = match session.player_view() {
            Ok(view) => view,
            Err(Error::GameOver) => break,
            Err(error) => return Err(error.to_string()),
        };
        let (turn, player) = (view.turn(), view.player());
        let starts_activation = activation != Some((turn, player));
        if starts_activation {
            // Commit the draw after discovery succeeds, as with an exported decision.
            let seed = session.game().rng.policy.clone().next_u64();
            policies.insert(player, StockPolicy::new(view.kind(), seed));
        }
        let command = policies
            .get_mut(&player)
            .unwrap()
            .choose_view(&view, |mode| session.self_play_inputs(mode))
            .map_err(|error| error.to_string())?;
        if starts_activation {
            session.next_policy_seed();
            activation = Some((turn, player));
        }
        let command = command.ok_or_else(|| {
            format!("policy has no legal action at turn {turn} player {player:?}")
        })?;
        session
            .execute(player, command)
            .map_err(|e| e.to_string())?;
        actions += 1;
        if safety_limit.is_some_and(|limit| actions > limit) {
            return Err("self-play action safety limit reached".into());
        }
    }
    let game = session.game();
    if std::env::var_os("C6_PUBLICATION_STATS").is_some_and(|value| value == "1") {
        let (scoped, full) = session.publication_counts();
        eprintln!("Published {scoped} scoped and {full} full decision passes");
    }
    Ok(ArenaSummary {
        seed: game.seed,
        turn: game.turn,
        actions,
        finished: game.phase == Phase::Finished,
        winner: game.world.winner.clone(),
        players: game.players.len(),
        cities: game.cities.len(),
        units: game.units.len(),
    })
}
