//! External policies. Their private random stream never advances gameplay RNG.
//! NPC priorities are approximate strategies, not the original game's AI.
mod families;
mod frame;
pub use frame::DecisionFrame;
pub(crate) use frame::{DecisionIndexes, managed_decision_frame, self_play_inputs};

use crate::action_space::{ActionFamily, ActionSpace, resolves};
use crate::engine::{AttackTarget, Command, Decision, Error, Obligation, Simulator};
use crate::ids::PlayerId;
use crate::model::{Phase, PlayerKind, Production};
use crate::npc::ScoutRoutes;
use crate::player_view::PlayerView;
use crate::research::ResearchKind;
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
/// For optional actions from a borrowed view, the policy draws an action kind,
/// then an owned unit or a city and purchase group, then a selectable order.
/// Empty choices are removed from subsequent draws for that decision. The compatibility kind
/// covers remaining advertised families, including End Turn; the action budget
/// still forces End Turn. This schedule is seeded and deterministic. The frame
/// and legacy entry points continue to sample the exported action families.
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

    fn choose_borrowed_priority(&mut self, view: &PlayerView<'_>) -> ControlFlow<Option<Command>> {
        self.activation.begin(view.turn(), view.player());
        if !view.obligations().is_empty() {
            if view
                .obligations()
                .iter()
                .all(|need| matches!(need, Obligation::Research | Obligation::Civic))
                && let Some(command) = self.choose_required_research(view)
            {
                self.activation.record(&command);
                return ControlFlow::Break(Some(command));
            }
            return ControlFlow::Continue(());
        }
        if self.activation.count >= self.activation.budget {
            return ControlFlow::Break(view.end_turn_option());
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
            return ControlFlow::Break(Some(command));
        }
        ControlFlow::Continue(())
    }

    fn choose_required_research(&mut self, view: &PlayerView<'_>) -> Option<Command> {
        if !view.is_alive() {
            return None;
        }
        let obligations = view.obligations();
        // Each required track has a direct choice, which sets its family order
        // in the compatibility export. Destination choices follow direct ones.
        let mut required = [
            (ResearchKind::Technology, Obligation::Research),
            (ResearchKind::Civic, Obligation::Civic),
        ]
        .into_iter()
        .filter(|(_, need)| obligations.contains(need));
        let family = self.rng.below(required.clone().count() as u32)? as usize;
        let (kind, need) = required.nth(family)?;
        let mut commands = view.research_options(kind);
        commands.retain(|command| need.resolves(command));
        let member = self.rng.below(u32::try_from(commands.len()).ok()?)? as usize;
        Some(commands.swap_remove(member))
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
        self.choose_stock_view(view, || view.action_space())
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

/// Barbarian raiders and local development/defense for city states and free cities.
/// Camps and reinforcement spawning are gameplay rules, not policy side effects.
pub struct NpcPolicy {
    rng: Rng,
    activation: Activation,
}
impl NpcPolicy {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            activation: Activation::new(40),
        }
    }
    fn score(o: &Observation, c: &Command, scout_routes: &ScoutRoutes) -> i64 {
        if let Some(npc) = &o.domains.npc
            && let Some(score) = crate::npc::policy_score_with_routes(o, npc, c, scout_routes)
        {
            return score;
        }
        let separation = |a, b| {
            crate::action_space::distance(o, a, b)
                .map(i64::from)
                .unwrap_or(i64::MAX / 1024)
        };
        match c {
            Command::FoundCity { .. } => {
                if o.player.cities.is_empty() {
                    10000
                } else {
                    -10000
                }
            }
            Command::Attack { target, .. } => {
                let hp = match target {
                    AttackTarget::Unit(id) => {
                        o.units.iter().find(|(u, _)| u == id).map(|(_, u)| u.hp)
                    }
                    AttackTarget::District(id) => o
                        .domains
                        .tactics
                        .as_ref()
                        .and_then(|t| t.fortified_sites.get(id))
                        .map(|s| s.inner_hp),
                    AttackTarget::City(id) => {
                        o.cities.iter().find(|(i, _)| i == id).map(|(_, c)| c.hp)
                    }
                }
                .unwrap_or(200);
                9000 - i64::from(hp)
            }
            Command::System(crate::systems::SystemCommand::Tactics(command)) => {
                use crate::tactics::Command as Tactical;
                match command {
                    Tactical::DistrictRangedAttack { .. }
                    | Tactical::CityRangedAttack { .. }
                    | Tactical::CaptureCivilian { .. } => 9000,
                    Tactical::Promote { .. } => 8500,
                    Tactical::Pillage { .. } | Tactical::Repair { .. } => 8000,
                    Tactical::FormFormation { .. } => 5500,
                    Tactical::LinkEscort { .. } | Tactical::LinkEscortFrom { .. } => 1500,
                    Tactical::UnlinkEscort { .. } => -200,
                    Tactical::CoastalRaid { .. } => 8000,
                    Tactical::Engineer { .. } => 6000,
                    Tactical::Jump { .. } | Tactical::Paradrop { .. } => 4000,
                    Tactical::PlunderTradeRoute { .. } => 8000,
                }
            }
            Command::System(crate::systems::SystemCommand::Diplomacy(
                crate::diplomacy::Command::IssueQuest { .. },
            )) => 2000,
            Command::PromoteUnit { .. } => 8500,
            Command::RepairTile { .. } | Command::ImproveTile { .. } => 8000,
            Command::SetProduction { production, .. } => match production {
                Production::Unit(key) if key.kind.to_ascii_uppercase().contains("SETTLER") => {
                    -10000
                }
                Production::Unit(key) if key.kind.to_ascii_uppercase().contains("BUILDER") => {
                    if o.units.iter().any(|(_, u)| {
                        u.owner == o.player_id && u.kind.to_ascii_uppercase().contains("BUILDER")
                    }) {
                        100
                    } else {
                        7100
                    }
                }
                Production::Building(_) | Production::District { .. } => 7000,
                Production::Unit(_) => 6500,
                _ => 5000,
            },
            Command::ChooseResearch { .. }
            | Command::ChooseCivic { .. }
            | Command::ChooseResearchDestination { .. } => 7500,
            Command::MoveUnit { unit, to } => {
                let Some((_, own)) = o.units.iter().find(|(id, _)| id == unit) else {
                    return -10000;
                };
                let enemies: Vec<_> = o
                    .units
                    .iter()
                    .filter(|(_, u)| u.owner != o.player_id)
                    .map(|(_, u)| u.plot)
                    .chain(
                        o.cities
                            .iter()
                            .filter(|(_, c)| c.owner != o.player_id)
                            .map(|(_, c)| c.plot),
                    )
                    .collect();
                let scout = own.kind.to_ascii_uppercase().contains("SCOUT");
                if o.player.kind == PlayerKind::Barbarian && !scout && !enemies.is_empty() {
                    let before = enemies
                        .iter()
                        .map(|p| separation(own.plot, *p))
                        .min()
                        .unwrap();
                    let after = enemies.iter().map(|p| separation(*to, *p)).min().unwrap();
                    4000 + (before - after) * 100
                } else if matches!(
                    o.player.kind,
                    PlayerKind::CityState | PlayerKind::FreeCities
                ) && !scout
                {
                    let home = o
                        .cities
                        .iter()
                        .filter(|(_, c)| c.owner == o.player_id)
                        .map(|(_, c)| c.plot)
                        .min_by_key(|p| separation(*to, *p));
                    if let Some(home) = home {
                        let distance = separation(*to, home);
                        let threats: Vec<_> = enemies
                            .iter()
                            .filter(|p| separation(home, **p) <= 4)
                            .collect();
                        if !threats.is_empty() {
                            let before = threats
                                .iter()
                                .map(|p| separation(own.plot, **p))
                                .min()
                                .unwrap();
                            let after = threats.iter().map(|p| separation(*to, **p)).min().unwrap();
                            3000 + (before - after) * 100 - distance * 10
                        } else {
                            500 - distance * 100
                        }
                    } else {
                        1000
                    }
                } else {
                    // Reward expanding explored territory; public geometry is sufficient.
                    let frontier = crate::action_space::neighbors(o, *to)
                        .into_iter()
                        .filter(|p| !o.known_tiles.contains_key(p))
                        .count();
                    1000 + frontier as i64 * 100
                }
            }
            Command::DisbandUnit { .. } | Command::WakeUnit { .. } => -10000,
            Command::SleepUnit { .. } => -10,
            Command::AlertUnit { .. }
            | Command::FortifyUnit { .. }
            | Command::FortifyUntilHealed { .. }
            | Command::RestAndRepair { .. } => {
                if matches!(
                    o.player.kind,
                    PlayerKind::CityState | PlayerKind::FreeCities
                ) {
                    600
                } else {
                    100
                }
            }
            Command::EndTurn => -100,
            Command::Purchase {
                item: Production::Unit(key),
                ..
            } if key.kind.to_ascii_uppercase().contains("SETTLER") => -10000,
            _ => 0,
        }
    }
    fn choose_available(
        &mut self,
        o: &Observation,
        space: &ActionSpace,
        obligations: &[Obligation],
    ) -> Option<Command> {
        let representatives = space.representative_commands();
        let is_required = |command: &Command| obligations.iter().any(|o| resolves(o, command));
        let has_mandatory = representatives.iter().any(is_required);
        let choices: Vec<_> = representatives
            .iter()
            .filter(|c| {
                if has_mandatory {
                    is_required(c)
                } else if self.activation.count >= self.activation.budget {
                    matches!(c, Command::EndTurn)
                } else {
                    let useful = match c {
                        Command::SetProduction { city, .. } => o.cities.iter().any(|(id, c)| {
                            id == city && c.owned.as_ref().is_some_and(|c| c.production.is_none())
                        }),
                        Command::EditProductionQueue { .. } => false,
                        Command::ChooseResearch { .. } => o.player.research.selected.is_none(),
                        Command::ChooseCivic { .. } => o.player.civic_research.selected.is_none(),
                        Command::ChooseResearchDestination { kind, .. } => {
                            kind.track(&o.player).selected.is_none()
                        }
                        Command::CancelResearchDestination { .. } => false,
                        // City states defend their territory without conquering a second city.
                        Command::Attack {
                            target: AttackTarget::City(_),
                            ..
                        } if matches!(
                            o.player.kind,
                            PlayerKind::CityState | PlayerKind::FreeCities
                        ) =>
                        {
                            false
                        }
                        _ => true,
                    };
                    useful && npc_unit_ready(o, c) && self.activation.unused(c)
                }
            })
            .collect();
        let routes = ScoutRoutes::for_choices(o, choices.iter().copied());
        let mut best_score = i64::MIN;
        let mut best = Vec::new();
        for command in choices {
            let score = Self::score(o, command, &routes);
            if score > best_score {
                best_score = score;
                best.clear();
            }
            if score == best_score {
                best.push(command);
            }
        }
        let selected = best[self.rng.below(best.len() as u32)? as usize].clone();
        self.activation.record(&selected);
        Some(selected)
    }
}
impl Policy for NpcPolicy {
    fn choose_frame(&mut self, frame: &DecisionFrame) -> Option<Command> {
        self.activation.begin(frame.turn(), frame.player());
        self.choose_available(
            frame.observation(),
            frame.action_space(),
            frame.obligations(),
        )
    }

    fn choose(&mut self, observation: &Observation, decision: &Decision) -> Option<Command> {
        self.activation.begin(decision.turn, decision.player);
        self.choose_available(observation, &decision.action_space, &decision.mandatory)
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
        legacy_inputs: impl FnOnce() -> Result<(Observation, ActionSpace), Error>,
    ) -> Result<Option<Command>, Error> {
        match self {
            Self::Random(policy) => {
                policy.choose_stock_view(view, || legacy_inputs().map(|(_, actions)| actions))
            }
            Self::Npc(policy) => {
                let (observation, actions) = legacy_inputs()?;
                policy.activation.begin(view.turn(), view.player());
                Ok(policy.choose_available(&observation, &actions, &actions.obligations))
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
                .choose_view(&view, || {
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
            .choose_view(&view, || session.self_play_inputs())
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

// NPCs alone suppress attention to waiting units. External policies retain all choices.
fn npc_unit_ready(o: &Observation, command: &Command) -> bool {
    use crate::tactics::Command as T;
    let captive = |id| {
        o.domains.npc.as_ref().is_some_and(|npc| {
            matches!(
                npc.missions.get(&id),
                Some(crate::npc::UnitMission::Captive { .. })
            )
        })
    };
    let owned_unit = |id| {
        o.units
            .iter()
            .find(|(unit, _)| *unit == id)
            .and_then(|(_, unit)| unit.owned.as_ref())
    };
    let ready = |id| {
        if captive(id) {
            return false;
        }
        let group = o.domains.tactics.as_ref().and_then(|tactics| {
            crate::tactics::escort_group_from(&tactics.units, id)
                .ok()
                .flatten()
        });
        group.map_or_else(
            || owned_unit(id).is_none_or(|unit| unit.needs_orders()),
            |group| {
                group.members().all(|member| {
                    !captive(member)
                        && owned_unit(member)
                            .is_some_and(|unit| unit.needs_orders() && !unit.movement.is_empty())
                })
            },
        )
    };
    match command {
        Command::DisbandUnit { .. }
        | Command::AutomateExploration { .. }
        | Command::MoveTo { .. } => false,
        Command::MoveUnit { unit, .. }
        | Command::SkipUnit { unit }
        | Command::FortifyUnit { unit }
        | Command::FortifyUntilHealed { unit }
        | Command::RestAndRepair { unit }
        | Command::AlertUnit { unit }
        | Command::SleepUnit { unit }
        | Command::WakeUnit { unit }
        | Command::PromoteUnit { unit }
        | Command::UpgradeUnit { unit } => ready(*unit),
        Command::Attack { attacker, .. } => ready(*attacker),
        Command::FoundCity { settler, .. } => ready(*settler),
        Command::ImproveTile { builder, .. }
        | Command::RepairTile { builder }
        | Command::RemoveFeature { builder }
        | Command::HarvestResource { builder, .. }
        | Command::RemoveImprovement { builder } => ready(*builder),
        Command::System(crate::systems::SystemCommand::Tactics(t)) => match t {
            T::LinkEscort { military, civilian } => ready(*military) && ready(*civilian),
            T::LinkEscortFrom { unit, target } => ready(*unit) && ready(*target),
            T::UnlinkEscort { unit } => ready(*unit),
            T::FormFormation { unit, other } => ready(*unit) && ready(*other),
            T::PlunderTradeRoute { unit, .. }
            | T::Jump { unit, .. }
            | T::Paradrop { unit, .. }
            | T::Pillage { unit, .. }
            | T::Repair { unit, .. }
            | T::CaptureCivilian { unit, .. }
            | T::Promote { unit, .. }
            | T::CoastalRaid { unit, .. }
            | T::Engineer { unit, .. } => ready(*unit),
            T::CityRangedAttack { .. } | T::DistrictRangedAttack { .. } => true,
        },
        _ => true,
    }
}
