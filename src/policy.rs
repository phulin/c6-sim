//! External policies. Their private random stream never advances gameplay RNG.
//! NPC priorities are approximate strategies, not the original game's AI.
use crate::engine::{AttackTarget, Command, Decision, Simulator};
use crate::ids::{PlayerId, PlotId};
use crate::model::{Phase, PlayerKind, Production};
use crate::rng::Rng;
use crate::visibility::{Observation, observe_with_rules};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub trait Policy {
    /// Select only from the supplied legal commands, using the actor's observation.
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
fn kind(c: &Command) -> &'static str {
    match c {
        Command::MoveUnit { .. } => "move",
        Command::Attack { .. } => "attack",
        Command::FoundCity { .. } => "settle",
        Command::SkipUnit { .. } => "skip",
        Command::FortifyUnit { .. } => "fortify",
        Command::PromoteUnit { .. } => "promote",
        Command::UpgradeUnit { .. } => "upgrade",
        Command::ImproveTile { .. } => "improve",
        Command::RepairTile { .. } => "repair",
        Command::RemoveFeature { .. } => "remove",
        Command::SetProduction { .. } => "production",
        Command::Purchase { .. } => "purchase",
        Command::ChooseResearch { .. } => "research",
        Command::ChooseCivic { .. } => "civic",
        Command::AssignCitizen { .. } => "citizen",
        Command::SetCitizenFocus { .. } => "focus",
        Command::SetGovernment { .. } => "government",
        Command::SetPolicies { .. } => "policies",
        Command::System(system) => match system {
            crate::systems::SystemCommand::Religion(_) => "religion",
            crate::systems::SystemCommand::Culture(_) => "culture",
            crate::systems::SystemCommand::Diplomacy(_) => "diplomacy",
            crate::systems::SystemCommand::Environment(_) => "environment",
            crate::systems::SystemCommand::Tactics(_) => "tactics",
            _ => "system",
        },
        Command::EndTurn => "end",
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
    fn sample<'a>(&mut self, commands: &[&'a Command]) -> Option<&'a Command> {
        self.rng
            .below(commands.len() as u32)
            .map(|i| commands[i as usize])
    }
}
impl Policy for RandomPolicy {
    fn choose(&mut self, _: &Observation, decision: &Decision) -> Option<Command> {
        self.activation.begin(decision);
        let required: Vec<_> = decision
            .legal_commands
            .iter()
            .filter(|c| decision.is_required_command(c))
            .collect();
        let selected = if !required.is_empty() {
            self.sample(&required).cloned()
        } else if self.activation.count >= self.activation.budget {
            decision
                .legal_commands
                .iter()
                .find(|c| matches!(c, Command::EndTurn))
                .cloned()
        } else {
            let mut groups: BTreeMap<&str, Vec<&Command>> = BTreeMap::new();
            for c in &decision.legal_commands {
                if !matches!(
                    c,
                    Command::EndTurn
                        | Command::SetProduction { .. }
                        | Command::ChooseResearch { .. }
                        | Command::ChooseCivic { .. }
                ) && self.activation.unused(c)
                {
                    groups.entry(kind(c)).or_default().push(c);
                }
            }
            // Founding is a one-time structural action rather than one of many moves.
            if let Some(settle) = groups.get("settle") {
                self.sample(settle).cloned()
            } else if groups.is_empty() {
                decision
                    .legal_commands
                    .iter()
                    .find(|c| matches!(c, Command::EndTurn))
                    .cloned()
            } else {
                let index = self.rng.below(groups.len() as u32).unwrap() as usize;
                let commands = groups.values().nth(index).unwrap();
                self.sample(commands).cloned()
            }
        };
        if let Some(c) = &selected {
            self.activation.record(c);
        }
        selected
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
    fn distance(o: &Observation, a: PlotId, b: PlotId) -> i64 {
        let coord = |p: PlotId| {
            let r = i64::from(p.0 / o.width);
            (i64::from(p.0 % o.width) - (r - (r & 1)) / 2, r)
        };
        let (aq, ar) = coord(a);
        let (bq, br) = coord(b);
        let shifts = if o.wrap_x {
            [-i64::from(o.width), 0, i64::from(o.width)]
        } else {
            [0; 3]
        };
        shifts
            .into_iter()
            .map(|s| {
                let q = aq - bq + s;
                let r = ar - br;
                (q.abs() + r.abs() + (q + r).abs()) / 2
            })
            .min()
            .unwrap()
    }
    fn score(o: &Observation, c: &Command) -> i64 {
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
                        .map(|p| Self::distance(o, own.plot, *p))
                        .min()
                        .unwrap();
                    let after = enemies
                        .iter()
                        .map(|p| Self::distance(o, *to, *p))
                        .min()
                        .unwrap();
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
                        .min_by_key(|p| Self::distance(o, *to, *p));
                    if let Some(home) = home {
                        let distance = Self::distance(o, *to, home);
                        let threats: Vec<_> = enemies
                            .iter()
                            .filter(|p| Self::distance(o, home, **p) <= 4)
                            .collect();
                        if !threats.is_empty() {
                            let before = threats
                                .iter()
                                .map(|p| Self::distance(o, own.plot, **p))
                                .min()
                                .unwrap();
                            let after = threats
                                .iter()
                                .map(|p| Self::distance(o, *to, **p))
                                .min()
                                .unwrap();
                            3000 + (before - after) * 100 - distance * 10
                        } else {
                            500 - distance * 100
                        }
                    } else {
                        1000
                    }
                } else {
                    // Reward expanding explored territory; public geometry is sufficient.
                    let r = (to.0 / o.width) as i32;
                    let q = (to.0 % o.width) as i32 - (r - (r & 1)) / 2;
                    let frontier = crate::hex::Hex::DIRECTIONS
                        .into_iter()
                        .filter_map(|d| {
                            let nr = r + d.r;
                            if nr < 0 || nr >= o.height as i32 {
                                return None;
                            }
                            let mut col = q + d.q + (nr - (nr & 1)) / 2;
                            if o.wrap_x {
                                col = col.rem_euclid(o.width as i32);
                            }
                            (col >= 0 && col < o.width as i32)
                                .then_some(PlotId(nr as u32 * o.width + col as u32))
                        })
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
        let has_mandatory = d.legal_commands.iter().any(|c| d.is_required_command(c));
        let choices: Vec<_> = d
            .legal_commands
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
