//! External policies. Their private random stream never advances gameplay RNG.
//! NPC priorities are approximate strategies, not the original game's AI.
use crate::model::DistrictKind;
mod civilization;
mod families;
pub(crate) mod npc;
mod required;
#[cfg(test)]
mod tests;
pub use npc::NpcPolicy;

use crate::action_space::Availability;
use crate::engine::{Command, DecisionSession, Error, Simulator};
use crate::ids::{CityId, PlayerId};
use crate::model::{Phase, PlayerKind, Production};
use crate::player_view::{ConstructionMethod, PlayerView};
use crate::production::QueueEdit;
use crate::query::construction::dam_river_placement_denied;
use crate::rng::Rng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::ControlFlow;

pub trait Policy {
    /// Select an action from the current actor's borrowed knowledge.
    fn choose_view(&mut self, view: &PlayerView<'_>) -> Result<Option<Command>, Error>;
}

#[derive(Clone, Debug)]
struct Activation {
    current: Option<(u32, PlayerId)>,
    used: Vec<Command>,
    rejected_production: Vec<(CityId, Production)>,
    count: usize,
    budget: usize,
}
impl Activation {
    fn new(budget: usize) -> Self {
        Self {
            current: None,
            used: Vec::new(),
            rejected_production: Vec::new(),
            count: 0,
            budget: budget.max(1),
        }
    }
    fn begin(&mut self, turn: u32, player: PlayerId) {
        if self.current != Some((turn, player)) {
            self.current = Some((turn, player));
            self.used.clear();
            self.rejected_production.clear();
            self.count = 0;
        }
    }
    fn unused(&self, c: &Command) -> bool {
        !self.used.contains(c)
    }
    fn production_rejected(&self, city: CityId, item: &Production) -> bool {
        self.rejected_production
            .iter()
            .any(|(rejected_city, rejected_item)| *rejected_city == city && rejected_item == item)
    }
    fn can_attempt_production(&self, command: &Command) -> bool {
        self.rejected_production.is_empty()
            || production_order(command)
                .is_none_or(|(city, item, _)| !self.production_rejected(city, item))
    }
    fn can_choose_optional(&self, command: &Command) -> bool {
        self.unused(command)
            && !matches!(
                command,
                Command::ChooseResearch { .. }
                    | Command::ChooseCivic { .. }
                    | Command::ChooseResearchDestination { .. }
                    | Command::AppendResearchDestination { .. }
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
/// End Turn and Civilization abilities share one draw. End Turn is forced at
/// the action budget. This schedule is seeded and deterministic.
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
    fn choose_borrowed_priority(
        &mut self,
        view: &PlayerView<'_>,
    ) -> Result<ControlFlow<Option<Command>>, Error> {
        self.activation.begin(view.turn(), view.player());
        if !view.obligations().is_empty() {
            let required = self.choose_required(view)?;
            if let Some(command) = &required {
                self.activation.record(command);
            }
            return Ok(ControlFlow::Break(required));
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
}
impl Policy for RandomPolicy {
    fn choose_view(&mut self, view: &PlayerView<'_>) -> Result<Option<Command>, Error> {
        self.choose_stock_view(view)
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

    #[cfg(test)]
    fn choose_view(&mut self, view: &PlayerView<'_>) -> Result<Option<Command>, Error> {
        match self {
            Self::Random(policy) => policy.choose_view(view),
            Self::Npc(policy) => policy.choose_view(view),
        }
    }

    fn choose_stock_view(
        &mut self,
        view: &PlayerView<'_>,
        verify_npc: bool,
        actual_stats: Option<&mut npc::SelectionWork>,
        oracle_stats: Option<&mut npc::SelectionWork>,
    ) -> Result<Option<Command>, Error> {
        match self {
            Self::Random(policy) => policy.choose_view(view),
            Self::Npc(policy) => {
                policy.choose_stock_view(view, verify_npc, actual_stats, oracle_stats)
            }
        }
    }

    fn observed_unit(&self, command: &Command) -> Option<crate::ids::UnitId> {
        match self {
            Self::Npc(policy) => policy.observed_unit(command),
            Self::Random(_) => None,
        }
    }

    fn record_observed_writes(&mut self, writes: Option<crate::engine::NpcDecisionChanges>) {
        if let Self::Npc(policy) = self {
            policy.record_observed_writes(writes);
        }
    }

    fn activation_mut(&mut self) -> &mut Activation {
        match self {
            Self::Random(policy) => &mut policy.activation,
            Self::Npc(policy) => &mut policy.activation,
        }
    }
}

#[cfg(test)]
mod borrowed_research_tests {
    use super::*;
    use crate::{
        engine::Obligation,
        rules::Ruleset,
        setup::{GameConfig, new_game},
    };
    use std::sync::Arc;

    #[test]
    fn stock_policy_founds_then_resolves_required_research() {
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
        let actor = sim.game.active_player;
        let mut session = sim.decision_session();
        let mut borrowed = StockPolicy::Random(RandomPolicy::new(17));
        let view = session.player_view().unwrap();
        assert!(view.obligations().is_empty());
        let founding = borrowed.choose_view(&view).unwrap().unwrap();
        assert!(matches!(founding, Command::FoundCity { .. }));
        session.execute(actor, founding).unwrap();

        assert!(
            session
                .player_view()
                .unwrap()
                .obligations()
                .contains(&Obligation::Research)
        );
        for remaining in [2, 1] {
            let view = session.player_view().unwrap();
            let player = view.player();
            assert_eq!(view.obligations().len(), remaining);
            let command = borrowed.choose_view(&view).unwrap().unwrap();
            assert!(
                view.obligations()
                    .iter()
                    .any(|need| need.resolves(&command))
            );
            assert!(view.allows(&command).unwrap());
            session.execute(player, command).unwrap();
        }
        assert!(session.player_view().unwrap().obligations().is_empty());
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
    let verify_npc = std::env::var_os("C6_VERIFY_NPC_SELECTION").is_some_and(|value| value == "1");
    let record_npc = std::env::var_os("C6_NPC_SELECTION_STATS").is_some_and(|value| value == "1");
    let mut actual_stats = record_npc.then(npc::SelectionWork::default);
    let mut oracle_stats = (record_npc && verify_npc).then(npc::SelectionWork::default);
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
            // Commit the draw after the policy successfully queries the view.
            let seed = session.game().rng.policy.clone().next_u64();
            policies.insert(player, StockPolicy::new(view.kind(), seed));
        }
        let policy = policies.get_mut(&player).unwrap();
        let command = policy
            .choose_stock_view(
                &view,
                verify_npc,
                actual_stats.as_mut(),
                oracle_stats.as_mut(),
            )
            .map_err(|error| error.to_string())?;
        if starts_activation {
            session.next_policy_seed();
            activation = Some((turn, player));
        }
        let command = command.ok_or_else(|| {
            format!("policy has no legal action at turn {turn} player {player:?}")
        })?;
        let observed_unit = policy
            .observed_unit(&command)
            .filter(|_| session.begin_npc_policy_action(player));
        let executed =
            execute_policy_decision(&mut session, player, command, policy.activation_mut());
        let writes = observed_unit.and_then(|unit| session.npc_policy_action_changes(unit));
        policy.record_observed_writes(writes.filter(|_| {
            matches!(executed, Ok(true))
                && (turn, player) == (session.game().turn, session.game().active_player)
        }));
        if !executed.map_err(|e| e.to_string())? {
            // Selection uses the activation budget and the next choice excludes the failed order.
            continue;
        }
        actions += 1;
        if safety_limit.is_some_and(|limit| actions > limit) {
            return Err("self-play action safety limit reached".into());
        }
    }
    let game = session.game();
    if let Some(stats) = actual_stats {
        eprintln!("Incremental NPC selection: {stats:?}");
    }
    if let Some(stats) = oracle_stats {
        eprintln!("Rebuilt NPC selection: {stats:?}");
    }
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

fn execute_policy_decision(
    session: &mut DecisionSession<'_>,
    player: PlayerId,
    command: Command,
    activation: &mut Activation,
) -> Result<bool, Error> {
    let stock_unit_purchase = matches!(
        command,
        Command::Purchase {
            item: Production::Unit(_),
            ..
        }
    );
    let dam = production_order(&command)
        .filter(|(_, item, _)| {
            matches!(item, Production::District { kind, .. } if *kind == DistrictKind::Dam)
        })
        .map(|(city, item, method)| (city, item.clone(), method));
    match session.execute(player, command) {
        Ok(_) => Ok(true),
        Err(Error::Invalid(reason))
            if stock_unit_purchase && reason == "no room for purchased unit" =>
        {
            Ok(false)
        }
        Err(Error::Invalid(reason)) if dam_river_placement_denied(&reason) => {
            // Execution rejects invalid orders before mutating game state.
            if let Some((city, item, method)) = dam
                && session.player_view().is_ok_and(|view| {
                    view.assess_construction(city, &item, method)
                        .is_ok_and(|choice| {
                            matches!(choice.availability, Availability::Conditional { .. })
                        })
                })
            {
                activation.rejected_production.push((city, item));
                return Ok(false);
            }
            Err(Error::Invalid(reason))
        }
        Err(error) => Err(error),
    }
}

fn production_order(command: &Command) -> Option<(CityId, &Production, ConstructionMethod)> {
    match command {
        Command::SetProduction { city, production } => {
            Some((*city, production, ConstructionMethod::Select))
        }
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append { item },
        } => Some((*city, item, ConstructionMethod::Append)),
        _ => None,
    }
}
