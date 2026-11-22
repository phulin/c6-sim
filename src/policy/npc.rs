use super::{Activation, DecisionFrame, Policy};
use crate::{
    action_space::{ActionSpace, resolves},
    engine::{AttackTarget, Command, Decision, Error, Obligation},
    fortifications::FortifiedSiteId,
    ids::UnitId,
    model::{PlayerKind, Production},
    npc::{PolicyFacts, ScoutRoutes, UnitMission},
    player_view::{PlayerView, TacticalAvailability},
    research::ResearchKind,
    rng::Rng,
    visibility::Observation,
};

/// Barbarian raiders and local development/defense for city states and free cities.
/// Camps and reinforcement spawning are gameplay rules, not policy side effects.
pub struct NpcPolicy {
    pub(super) rng: Rng,
    pub(super) activation: Activation,
}
impl NpcPolicy {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            activation: Activation::new(40),
        }
    }
    fn score(facts: &PolicyFacts<'_>, c: &Command, scout_routes: &ScoutRoutes) -> i64 {
        if let Some(score) = facts.score_mission(c, scout_routes) {
            return score;
        }
        match c {
            Command::FoundCity { .. } => {
                if facts.has_cities() {
                    -10000
                } else {
                    10000
                }
            }
            Command::Attack { target, .. } => {
                let hp = facts.attack_target_hp(*target).unwrap_or(200);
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
                    if facts.has_builder() {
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
                let Some((origin, kind)) = facts.unit_identity(*unit) else {
                    return -10000;
                };
                let geometry = facts.geometry();
                let separation = |a, b| {
                    geometry
                        .and_then(|geometry| geometry.distance(a, b))
                        .map(i64::from)
                        .unwrap_or(i64::MAX / 1024)
                };
                let enemies: Vec<_> = facts.foreign_plots().collect();
                let scout = kind.to_ascii_uppercase().contains("SCOUT");
                if facts.kind() == PlayerKind::Barbarian && !scout && !enemies.is_empty() {
                    let before = enemies
                        .iter()
                        .map(|p| separation(origin, *p))
                        .min()
                        .unwrap();
                    let after = enemies.iter().map(|p| separation(*to, *p)).min().unwrap();
                    4000 + (before - after) * 100
                } else if matches!(facts.kind(), PlayerKind::CityState | PlayerKind::FreeCities)
                    && !scout
                {
                    let home = facts.home_plots().min_by_key(|p| separation(*to, *p));
                    if let Some(home) = home {
                        let distance = separation(*to, home);
                        let threats: Vec<_> = enemies
                            .iter()
                            .filter(|p| separation(home, **p) <= 4)
                            .collect();
                        if !threats.is_empty() {
                            let before = threats
                                .iter()
                                .map(|p| separation(origin, **p))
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
                    1000 + facts.frontier(*to) * 100
                }
            }
            Command::DisbandUnit { .. } | Command::WakeUnit { .. } => -10000,
            Command::SleepUnit { .. } => -10,
            Command::AlertUnit { .. }
            | Command::FortifyUnit { .. }
            | Command::FortifyUntilHealed { .. }
            | Command::RestAndRepair { .. } => {
                if matches!(facts.kind(), PlayerKind::CityState | PlayerKind::FreeCities) {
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
    pub(super) fn choose_stock_view(
        &mut self,
        view: &PlayerView<'_>,
        legacy_inputs: impl FnOnce() -> Result<(Observation, ActionSpace), Error>,
    ) -> Result<Option<Command>, Error> {
        if let Some(choices) = self.borrowed_choices(view) {
            self.activation.begin(view.turn(), view.player());
            return Ok(self.choose_best(
                &view.npc_policy_facts(),
                choices.iter(),
                &ScoutRoutes::default(),
            ));
        }
        let (observation, actions) = legacy_inputs()?;
        self.activation.begin(view.turn(), view.player());
        Ok(self.choose_available(&observation, &actions, &actions.obligations))
    }

    fn borrowed_choices(&self, view: &PlayerView<'_>) -> Option<Vec<Command>> {
        if !view.is_alive() {
            return Some(Vec::new());
        }
        let obligations = view.obligations();
        if obligations.is_empty()
            && self.activation.current == Some((view.turn(), view.player()))
            && self.activation.count >= self.activation.budget
        {
            // Budgeted End Turn still enters the scoring and selection pass.
            return Some(view.end_turn_option().into_iter().collect());
        }
        if let Some(captures) = view.captured_city_options() {
            return Some(captures);
        }
        if obligations.is_empty() {
            return self.borrowed_defensive_strikes(view);
        }
        if obligations
            .iter()
            .any(|need| !matches!(need, Obligation::Research | Obligation::Civic))
        {
            return None;
        }
        let mut research = Vec::new();
        for kind in ResearchKind::ALL {
            let need = match kind {
                ResearchKind::Technology => Obligation::Research,
                ResearchKind::Civic => Obligation::Civic,
            };
            if obligations.contains(&need) {
                let commands = view.research_options(kind);
                // The first direct selection creates this track's family
                // before destination choices are appended to it.
                if !commands.first().is_some_and(|command| {
                    matches!(
                        command,
                        Command::ChooseResearch { .. } | Command::ChooseCivic { .. }
                    )
                }) {
                    return None;
                }
                research.extend(
                    commands
                        .into_iter()
                        .filter(|command| need.resolves(command)),
                );
            }
        }
        Some(research)
    }

    fn borrowed_defensive_strikes(&self, view: &PlayerView<'_>) -> Option<Vec<Command>> {
        if view.kind() == PlayerKind::Major || !view.has_published_sightings() {
            return None;
        }
        let facts = view.npc_policy_facts();
        if !facts.has_cities() {
            return None;
        }
        view.entity_knowledge()?.units.current_entries().next()?;
        // Valid games keep each owner's roster complete. The managed
        // publication gate also ensures current public sightings.
        if view
            .owned_units()
            .any(|(id, unit)| unit.hp > 0 && unit_ready(&facts, id))
        {
            return None;
        }
        // Ordinary NPCs have no Found City choices. With no ready unit, moves,
        // attacks, and captures are filtered, leaving strikes as the highest
        // scoring choice everywhere they are available.
        let current_activation = self.activation.current == Some((view.turn(), view.player()));
        let choices: Vec<_> = selectable_defensive_strikes(view)
            .filter(|command| !current_activation || self.activation.unused(command))
            .collect();
        (!choices.is_empty()).then_some(choices)
    }

    fn choose_available(
        &mut self,
        o: &Observation,
        space: &ActionSpace,
        obligations: &[Obligation],
    ) -> Option<Command> {
        let facts = PolicyFacts::Observed(o);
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
                    self.optional(&facts, c)
                }
            })
            .collect();
        let routes = ScoutRoutes::for_choices(o, choices.iter().copied());
        self.choose_best(&facts, choices, &routes)
    }

    fn optional(&self, facts: &PolicyFacts<'_>, command: &Command) -> bool {
        let useful = match command {
            Command::SetProduction { city, .. } => facts.needs_production(*city),
            Command::EditProductionQueue { .. } | Command::CancelResearchDestination { .. } => {
                false
            }
            Command::ChooseResearch { .. } => facts.needs_research(ResearchKind::Technology),
            Command::ChooseCivic { .. } => facts.needs_research(ResearchKind::Civic),
            Command::ChooseResearchDestination { kind, .. } => facts.needs_research(*kind),
            // City states defend their territory without conquering a second city.
            Command::Attack {
                target: AttackTarget::City(_),
                ..
            } if matches!(facts.kind(), PlayerKind::CityState | PlayerKind::FreeCities) => false,
            _ => true,
        };
        useful && npc_unit_ready(facts, command) && self.activation.unused(command)
    }

    fn choose_best<'a>(
        &mut self,
        facts: &PolicyFacts<'_>,
        choices: impl IntoIterator<Item = &'a Command>,
        routes: &ScoutRoutes,
    ) -> Option<Command> {
        let mut best_score = i64::MIN;
        let mut best = Vec::new();
        for command in choices {
            let score = Self::score(facts, command, routes);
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
    fn choose_view(&mut self, view: &PlayerView<'_>) -> Result<Option<Command>, Error> {
        self.choose_stock_view(view, || {
            let observation = view.export()?;
            let actions = view.action_space_for(&observation);
            Ok((observation, actions))
        })
    }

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

fn selectable_defensive_strikes<'a>(
    view: &'a PlayerView<'_>,
) -> impl Iterator<Item = Command> + 'a {
    use crate::{systems::SystemCommand, tactics::Command as Tactical};

    let mut sites: Vec<_> = view
        .owned_districts()
        .filter_map(|(id, district)| {
            district
                .fortification
                .is_some()
                .then_some(FortifiedSiteId::District(id))
        })
        .chain(view.owned_cities().map(|(id, _)| FortifiedSiteId::City(id)))
        .collect();
    // The tactical export appends selectable district strikes first, then
    // city strikes. Within each site, the targets are in ascending ID order.
    sites.sort_unstable_by_key(|site| match site {
        FortifiedSiteId::District(id) => (0, id.0),
        FortifiedSiteId::City(id) => (1, id.0),
    });
    sites.into_iter().flat_map(|site| {
        view.defensive_strike_options(site)
            .into_iter()
            .filter_map(move |choice| {
                if choice.availability != TacticalAvailability::Conditional {
                    return None;
                }
                let target = choice.target;
                let tactical = match site {
                    FortifiedSiteId::District(district) => {
                        Tactical::DistrictRangedAttack { district, target }
                    }
                    FortifiedSiteId::City(city) => Tactical::CityRangedAttack { city, target },
                };
                Some(Command::System(SystemCommand::Tactics(tactical)))
            })
    })
}

// NPCs alone suppress attention to waiting units. External policies retain all choices.
fn unit_ready(facts: &PolicyFacts<'_>, id: UnitId) -> bool {
    let captive = |id| matches!(facts.mission(id), Some(UnitMission::Captive { .. }));
    !captive(id)
        && facts.escort_group(id).map_or_else(
            || facts.owned_unit(id).is_none_or(|unit| unit.needs_orders()),
            |group| {
                group.members().all(|member| {
                    !captive(member)
                        && facts
                            .owned_unit(member)
                            .is_some_and(|unit| unit.needs_orders() && !unit.movement.is_empty())
                })
            },
        )
}

fn npc_unit_ready(facts: &PolicyFacts<'_>, command: &Command) -> bool {
    use crate::tactics::Command as T;
    let ready = |id| unit_ready(facts, id);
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

#[cfg(test)]
mod tests;
