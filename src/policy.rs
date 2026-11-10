//! External policies. Their private random stream never advances gameplay RNG.
//! NPC priorities are approximate strategies, not the original game's AI.
use crate::engine::{AttackTarget, Command, Decision, Simulator};
use crate::ids::PlayerId;
use crate::model::{Phase, PlayerKind, Production};
use crate::rng::Rng;
use crate::visibility::{Observation, observe_with_rules};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub trait Policy {
    /// Select from the structured action space using only actor knowledge.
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
    fn begin(&mut self, d: &Decision) {
        if self.current != Some((d.turn, d.player)) {
            self.current = Some((d.turn, d.player));
            self.used.clear();
            self.count = 0;
        }
    }
    fn unused(&self, c: &Command) -> bool {
        !self.used.contains(c)
    }
    fn record(&mut self, c: &Command) {
        self.used.push(c.clone());
        self.count += 1;
    }
}
/// Placeholder major-player AI: random action families, then random members.
/// Mandatory decisions precede optional actions. Activations always end explicitly.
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
}
impl Policy for RandomPolicy {
    fn choose(&mut self, _: &Observation, decision: &Decision) -> Option<Command> {
        self.activation.begin(decision);
        let mut space = decision.action_space.clone();
        space.obligations = decision.mandatory.clone();
        if decision.mandatory.is_empty() && self.activation.count >= self.activation.budget {
            return space
                .contains(&Command::EndTurn)
                .then_some(Command::EndTurn);
        }
        if decision.mandatory.is_empty() {
            for family in &mut space.families {
                if let crate::action_space::ActionFamily::Base(commands) = &mut family.choices {
                    commands.retain(|c| {
                        self.activation.unused(c)
                            && !matches!(
                                c,
                                Command::ChooseResearch { .. }
                                    | Command::ChooseCivic { .. }
                                    | Command::SetProduction { .. }
                            )
                    });
                }
            }
            let founding: Vec<_> = space
                .families
                .iter()
                .filter(|f| matches!(f.choices, crate::action_space::ActionFamily::FoundCity(_)))
                .cloned()
                .collect();
            if !founding.is_empty() {
                let founding = crate::action_space::ActionSpace {
                    families: founding,
                    ..Default::default()
                };
                if let Some(command) = founding.sample(&mut self.rng) {
                    self.activation.record(&command);
                    return Some(command);
                }
            }
        }
        for _ in 0..32 {
            let Some(command) = space.sample(&mut self.rng) else {
                break;
            };
            if !decision.mandatory.is_empty() || self.activation.unused(&command) {
                self.activation.record(&command);
                return Some(command);
            }
        }
        space
            .contains(&Command::EndTurn)
            .then_some(Command::EndTurn)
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
    fn score(o: &Observation, c: &Command) -> i64 {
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
                    Tactical::CityRangedAttack { .. } | Tactical::CaptureCivilian { .. } => 9000,
                    Tactical::Promote { .. } => 8500,
                    Tactical::Pillage { .. } | Tactical::Repair { .. } => 8000,
                    Tactical::FormFormation { .. } => 5500,
                    Tactical::LinkEscort { .. } => 1500,
                    Tactical::UnlinkEscort { .. } => -200,
                    Tactical::ResolveCivilian { .. } => 9500,
                    Tactical::CoastalRaid { .. } => 8000,
                    Tactical::Engineer { .. } => 6000,
                    Tactical::Jump { .. } => 4000,
                    Tactical::PlunderTradeRoute { .. } => 8000,
                }
            }
            Command::System(crate::systems::SystemCommand::Diplomacy(
                crate::diplomacy::Command::IssueQuest { .. },
            )) => 2000,
            Command::PromoteUnit { .. } => 8500,
            Command::RepairTile { .. } | Command::ImproveTile { .. } => 8000,
            Command::SetProduction { production, .. } => match production {
                Production::Unit(key) if key.to_ascii_uppercase().contains("SETTLER") => -10000,
                Production::Unit(key) if key.to_ascii_uppercase().contains("BUILDER") => {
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
            Command::ChooseResearch { .. } | Command::ChooseCivic { .. } => 7500,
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
            Command::FortifyUnit { .. } => {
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
            } if key.to_ascii_uppercase().contains("SETTLER") => -10000,
            _ => 0,
        }
    }
}
impl Policy for NpcPolicy {
    fn choose(&mut self, o: &Observation, d: &Decision) -> Option<Command> {
        self.activation.begin(d);
        let representatives = d.action_space.representative_commands();
        let has_mandatory = representatives.iter().any(|c| d.is_required_command(c));
        let choices: Vec<_> = representatives
            .iter()
            .filter(|c| {
                if has_mandatory {
                    d.is_required_command(c)
                } else if self.activation.count >= self.activation.budget {
                    matches!(c, Command::EndTurn)
                } else {
                    let useful = match c {
                        Command::SetProduction { city, .. } => o.cities.iter().any(|(id, c)| {
                            id == city && c.owned.as_ref().is_some_and(|c| c.production.is_none())
                        }),
                        Command::ChooseResearch { .. } => o.player.researching.is_none(),
                        Command::ChooseCivic { .. } => o.player.civic.is_none(),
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
                    useful && self.activation.unused(c)
                }
            })
            .collect();
        let best = choices.iter().map(|c| Self::score(o, c)).max()?;
        let best: Vec<_> = choices
            .into_iter()
            .filter(|c| Self::score(o, c) == best)
            .collect();
        let selected = best[self.rng.below(best.len() as u32)? as usize].clone();
        self.activation.record(&selected);
        Some(selected)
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
/// Self-play orchestration may inspect public game state; policy objects receive only observations.
/// Seeds come from the persisted policy stream at each activation; activation-boundary resumes reproduce.
/// Mid-activation snapshots preserve gameplay, but not an external policy's private history.
pub fn run_self_play(sim: &mut Simulator) -> Result<ArenaSummary, String> {
    let mut policies: BTreeMap<PlayerId, Box<dyn Policy>> = BTreeMap::new();
    let mut activation = None;
    let mut actions = 0u64;
    while sim.game.phase != Phase::Finished && sim.game.world.winner.is_none() {
        let d = sim.decision();
        if activation != Some((d.turn, d.player)) {
            let kind = sim
                .game
                .players
                .get(d.player)
                .ok_or("active player missing")?
                .kind;
            // Only the persisted policy stream advances; gameplay and map streams stay independent.
            let seed = sim.game.rng.policy.next_u64();
            let policy: Box<dyn Policy> = if kind == PlayerKind::Major {
                Box::new(RandomPolicy::new(seed))
            } else {
                Box::new(NpcPolicy::new(seed))
            };
            policies.insert(d.player, policy);
            activation = Some((d.turn, d.player));
        }
        let o = observe_with_rules(&sim.rules, &sim.game, d.player)?;
        let command = policies
            .get_mut(&d.player)
            .unwrap()
            .choose(&o, &d)
            .ok_or_else(|| {
                format!(
                    "policy has no legal action at turn {} player {:?}",
                    d.turn, d.player
                )
            })?;
        sim.execute(d.player, command).map_err(|e| e.to_string())?;
        actions += 1;
        if actions
            > u64::from(sim.game.world.turn_limit)
                .saturating_add(1)
                .saturating_mul(sim.game.players.len() as u64)
                .saturating_mul(512)
        {
            return Err("self-play action safety limit reached".into());
        }
    }
    Ok(ArenaSummary {
        seed: sim.game.seed,
        turn: sim.game.turn,
        actions,
        finished: sim.game.phase == Phase::Finished,
        winner: sim.game.world.winner.clone(),
        players: sim.game.players.len(),
        cities: sim.game.cities.len(),
        units: sim.game.units.len(),
    })
}
