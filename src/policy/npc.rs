mod borrowed;
pub(crate) mod production;
mod tournament;
pub(super) use tournament::SelectionWork;

use super::{Activation, Policy};
use crate::model::UnitKind;
use crate::{
    engine::{AttackTarget, Command, Error, NpcDecisionChanges},
    fortifications::FortifiedSiteId,
    hex::{HexDistancePoint, HexGeometry},
    ids::{PlotId, UnitId},
    model::{PlayerKind, Production},
    npc::{PolicyFacts, ScoutRoutes},
    player_view::{PlayerView, TacticalAvailability},
    research::ResearchKind,
    rng::Rng,
    unit_orders::policy::{Kind as UnitOrderKind, Order as UnitOrder},
};
use std::cell::OnceCell;

const UNREACHABLE_PLOT: i64 = i64::MAX / 1024;

#[derive(Default)]
struct MovementScorePlots {
    barbarian: OnceCell<Option<ObservedEnemyPlots>>,
    local: OnceCell<LocalMovementPlots>,
}

struct LocalMovementPlots {
    foreign: Vec<PlotId>,
    home: Vec<PlotId>,
}

struct ObservedEnemyPlots {
    geometry: Option<HexGeometry>,
    points: Vec<HexDistancePoint>,
}

impl ObservedEnemyPlots {
    fn new(geometry: Option<HexGeometry>, mut plots: impl Iterator<Item = PlotId>) -> Option<Self> {
        // A nonempty source set still selects the pursuit score if all plots are invalid.
        let first = plots.next()?;
        let points = geometry.map_or_else(Vec::new, |geometry| {
            std::iter::once(first)
                .chain(plots)
                .filter_map(|plot| geometry.distance_point(plot))
                .collect()
        });
        Some(Self { geometry, points })
    }

    fn separations(&self, origin: PlotId, destination: PlotId) -> (i64, i64) {
        let Some(geometry) = self.geometry else {
            return (UNREACHABLE_PLOT, UNREACHABLE_PLOT);
        };
        let origin = geometry.distance_point(origin);
        let destination = geometry.distance_point(destination);
        let separation = |distance| {
            if distance == u32::MAX {
                UNREACHABLE_PLOT
            } else {
                i64::from(distance)
            }
        };
        if let (Some(origin), Some(destination)) = (origin, destination) {
            let mut before = u32::MAX;
            let mut after = u32::MAX;
            for &enemy in &self.points {
                before = before.min(geometry.distance_between_points(origin, enemy));
                after = after.min(geometry.distance_between_points(destination, enemy));
            }
            return (separation(before), separation(after));
        }

        let Some(point) = origin.or(destination) else {
            return (UNREACHABLE_PLOT, UNREACHABLE_PLOT);
        };
        let nearest = separation(
            self.points
                .iter()
                .map(|&enemy| geometry.distance_between_points(point, enemy))
                .min()
                .unwrap_or(u32::MAX),
        );
        if origin.is_some() {
            (nearest, UNREACHABLE_PLOT)
        } else {
            (UNREACHABLE_PLOT, nearest)
        }
    }
}

/// Barbarian raiders and local development/defense for city states and free cities.
/// Camps and reinforcement spawning are gameplay rules, not policy side effects.
pub struct NpcPolicy {
    pub(super) rng: Rng,
    pub(super) activation: Activation,
    tournament: Option<tournament::Tournament>,
    observed_writes: Option<NpcDecisionChanges>,
}
impl NpcPolicy {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            activation: Activation::new(40),
            tournament: None,
            observed_writes: None,
        }
    }
    fn score(
        facts: &PolicyFacts<'_>,
        c: &Command,
        scout_routes: &ScoutRoutes,
        plots: &MovementScorePlots,
    ) -> i64 {
        if !matches!(c, Command::MoveUnit { .. })
            && let Some(score) = facts.score_mission(c, scout_routes)
        {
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
            Command::Attack {
                attacker,
                mode,
                target,
            } => {
                let hp = match target {
                    AttackTarget::Plot(plot) => facts
                        .plot_defender(*attacker, *mode, *plot)
                        .and_then(|defender| defender.hp),
                    target => facts.attack_target_hp(*target),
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
            Command::SetProduction { production, .. } => {
                Self::score_production(production, || facts.has_builder())
            }
            Command::ChooseResearch { .. }
            | Command::ChooseCivic { .. }
            | Command::ChooseResearchDestination { .. }
            | Command::AppendResearchDestination { .. } => 7500,
            Command::MoveUnit { unit, to } => {
                Self::score_move(facts, *unit, *to, scout_routes, plots)
            }
            Command::System(crate::systems::SystemCommand::Culture(
                crate::culture::Command::WakePerson { .. },
            )) => -10000,
            Command::System(crate::systems::SystemCommand::Culture(
                crate::culture::Command::SleepPerson { .. },
            )) => -10,
            Command::EndTurn => -100,
            Command::Purchase {
                item: Production::Unit(key),
                ..
            } if key.kind == UnitKind::Settler => -10000,
            _ => UnitOrder::from_command(c)
                .map_or(0, |order| Self::score_unit_order(facts.kind(), order.kind)),
        }
    }

    fn score_unit_order(actor: PlayerKind, kind: UnitOrderKind) -> i64 {
        match kind {
            UnitOrderKind::Skip | UnitOrderKind::AutomateExploration => 0,
            UnitOrderKind::Disband | UnitOrderKind::Wake => -10000,
            UnitOrderKind::Sleep => -10,
            UnitOrderKind::Alert
            | UnitOrderKind::Fortify
            | UnitOrderKind::FortifyUntilHealed
            | UnitOrderKind::RestAndRepair => {
                if matches!(actor, PlayerKind::CityState | PlayerKind::FreeCities) {
                    600
                } else {
                    100
                }
            }
        }
    }

    fn score_production(production: &Production, has_builder: impl FnOnce() -> bool) -> i64 {
        match production {
            Production::Unit(order) if order.kind == UnitKind::Settler => -10000,
            Production::Unit(order) if order.kind == UnitKind::Builder => {
                if has_builder() {
                    100
                } else {
                    7100
                }
            }
            Production::Building(_) | Production::District { .. } => 7000,
            Production::Unit(_) => 6500,
            _ => 5000,
        }
    }

    fn score_move(
        facts: &PolicyFacts<'_>,
        unit: UnitId,
        to: PlotId,
        routes: &ScoutRoutes,
        plots: &MovementScorePlots,
    ) -> i64 {
        if let Some(score) = facts.movement_mission_score(unit, to, routes) {
            return score;
        }
        let Some((origin, kind)) = facts.unit_identity(unit) else {
            return -10000;
        };
        let scout = kind == UnitKind::Scout;
        if facts.kind() == PlayerKind::Barbarian
            && !scout
            && let Some(enemies) = plots
                .barbarian
                .get_or_init(|| ObservedEnemyPlots::new(facts.geometry(), facts.foreign_plots()))
        {
            let (before, after) = enemies.separations(origin, to);
            4000 + (before - after) * 100
        } else if matches!(facts.kind(), PlayerKind::CityState | PlayerKind::FreeCities) && !scout {
            let geometry = facts.geometry();
            let separation = |a, b| {
                geometry
                    .and_then(|geometry| geometry.distance(a, b))
                    .map(i64::from)
                    .unwrap_or(UNREACHABLE_PLOT)
            };
            let local = plots.local.get_or_init(|| LocalMovementPlots {
                foreign: facts.foreign_plots().collect(),
                home: facts.home_plots().collect(),
            });
            let home = local
                .home
                .iter()
                .copied()
                .min_by_key(|p| separation(to, *p));
            if let Some(home) = home {
                let distance = separation(to, home);
                let threats: Vec<_> = local
                    .foreign
                    .iter()
                    .filter(|p| separation(home, **p) <= 4)
                    .collect();
                if !threats.is_empty() {
                    let before = threats
                        .iter()
                        .map(|p| separation(origin, **p))
                        .min()
                        .unwrap();
                    let after = threats.iter().map(|p| separation(to, **p)).min().unwrap();
                    3000 + (before - after) * 100 - distance * 10
                } else {
                    500 - distance * 100
                }
            } else {
                1000
            }
        } else {
            // Reward expanding explored territory; public geometry is sufficient.
            1000 + facts.frontier(to) * 100
        }
    }

    fn optional_useful(facts: &PolicyFacts<'_>, command: &Command) -> bool {
        match command {
            Command::SetProduction { city, .. } => facts.needs_production(*city),
            Command::EditProductionQueue { .. }
            | Command::AppendResearchDestination { .. }
            | Command::CancelResearchDestination { .. } => false,
            Command::ChooseResearch { .. } => facts.needs_research(ResearchKind::Technology),
            Command::ChooseCivic { .. } => facts.needs_research(ResearchKind::Civic),
            Command::ChooseResearchDestination { kind, .. } => facts.needs_research(*kind),
            // City states defend their territory without conquering a second city.
            Command::Attack {
                attacker,
                mode,
                target,
            } if matches!(facts.kind(), PlayerKind::CityState | PlayerKind::FreeCities)
                && facts.attacks_city(*attacker, *mode, *target) =>
            {
                false
            }
            _ => true,
        }
    }

    fn choose_best<'a>(
        &mut self,
        facts: &PolicyFacts<'_>,
        choices: impl IntoIterator<Item = &'a Command>,
        routes: &ScoutRoutes,
    ) -> Option<Command> {
        let mut best_score = i64::MIN;
        let mut best = Vec::new();
        let movement_plots = MovementScorePlots::default();
        for command in choices {
            let score = Self::score(facts, command, routes, &movement_plots);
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
impl NpcPolicy {
    pub(super) fn observe_unit(command: &Command) -> Option<UnitId> {
        match *command {
            Command::MoveUnit { unit, .. }
            | Command::Attack { attacker: unit, .. }
            | Command::SkipUnit { unit }
            | Command::FortifyUnit { unit }
            | Command::FortifyUntilHealed { unit }
            | Command::RestAndRepair { unit }
            | Command::SleepUnit { unit }
            | Command::AlertUnit { unit } => Some(unit),
            _ => None,
        }
    }

    pub(super) fn observed_unit(&self, command: &Command) -> Option<UnitId> {
        self.tournament.as_ref()?;
        Self::observe_unit(command)
    }

    pub(super) fn record_observed_writes(&mut self, writes: Option<NpcDecisionChanges>) {
        self.observed_writes = writes;
    }

    pub(super) fn choose_stock_view(
        &mut self,
        view: &PlayerView<'_>,
        verify: bool,
        actual_stats: Option<&mut SelectionWork>,
        oracle_stats: Option<&mut SelectionWork>,
    ) -> Result<Option<Command>, Error> {
        self.choose(view, verify, true, actual_stats, oracle_stats)
    }

    fn choose(
        &mut self,
        view: &PlayerView<'_>,
        verify: bool,
        observed: bool,
        mut actual_stats: Option<&mut SelectionWork>,
        oracle_stats: Option<&mut SelectionWork>,
    ) -> Result<Option<Command>, Error> {
        let current = self.activation.current == Some((view.turn(), view.player()));
        if (!current || self.activation.count < self.activation.budget)
            && let Some(command) = view.npc_improvement_order()
            && (!current || self.activation.unused(&command))
        {
            self.tournament = None;
            self.activation.begin(view.turn(), view.player());
            self.activation.record(&command);
            return Ok(Some(command));
        }
        if let Some(command) = production::opening_order(self, view) {
            self.tournament = None;
            self.activation.begin(view.turn(), view.player());
            self.activation.record(&command);
            return Ok(Some(command));
        }
        if let Some(choices) = self.borrowed_required(view)? {
            self.tournament = None;
            self.activation.begin(view.turn(), view.player());
            if let [command @ Command::WanderNearCamp { .. }] = choices.commands.as_slice() {
                self.activation.record(command);
                return Ok(Some(command.clone()));
            }
            return Ok(self.choose_best(
                &view.npc_policy_facts(),
                choices.commands.iter(),
                &ScoutRoutes::default(),
            ));
        }
        let mut tournament = self.tournament.take();
        if !current
            || !observed
            || !tournament.as_mut().is_some_and(|tree| {
                self.observed_writes.take().is_some_and(|writes| {
                    tree.apply_writes(view, writes, actual_stats.as_deref_mut())
                })
            })
        {
            tournament = None;
        }
        let choice = self.borrowed_optional(view, &mut tournament, !observed, actual_stats);
        let count = choice.count(&tournament);
        let draw = !matches!(choice, borrowed::OptionalChoice::Forced(_, false));
        let expected = verify.then(|| {
            let mut eager_tree = None;
            let eager = self.borrowed_optional(view, &mut eager_tree, true, oracle_stats);
            assert_eq!(
                count,
                eager.count(&eager_tree),
                "NPC selected a different number of ties at turn {} player {:?}",
                view.turn(),
                view.player()
            );
            assert_eq!(
                draw,
                !matches!(eager, borrowed::OptionalChoice::Forced(_, false))
            );
            for index in 0..count {
                assert_eq!(
                    choice.command(index, &tournament),
                    eager.command(index, &eager_tree),
                    "NPC reordered ties at turn {} player {:?}",
                    view.turn(),
                    view.player()
                );
            }
            let mut rng = self.rng.clone();
            let index = if draw {
                rng.below(count as u32)
            } else {
                Some(0)
            };
            (
                index.map(|index| eager.command(index as usize, &eager_tree)),
                rng,
            )
        });
        let index = if draw {
            self.rng.below(count as u32)
        } else {
            Some(0)
        };
        let selected = index.map(|index| choice.command(index as usize, &tournament));
        if let Some((command, rng)) = expected {
            assert_eq!(selected, command);
            assert_eq!(self.rng, rng);
        }
        self.activation.begin(view.turn(), view.player());
        if let Some(command) = &selected {
            self.activation.record(command);
        }
        self.tournament = tournament.filter(|tree| {
            observed
                && !tree.units.is_empty()
                && self.activation.count < self.activation.budget
                && selected.as_ref().and_then(Self::observe_unit).is_some()
        });
        Ok(selected)
    }
}

impl Policy for NpcPolicy {
    fn choose_view(&mut self, view: &PlayerView<'_>) -> Result<Option<Command>, Error> {
        self.choose(view, false, false, None, None)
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
    // Order selectable district strikes first, then
    // city strikes. Within each site, the targets are in ascending ID order.
    sites.sort_unstable_by_key(|site| match site {
        FortifiedSiteId::District(id) => (0, id.0),
        FortifiedSiteId::City(id) => (1, id.0),
    });
    sites.into_iter().flat_map(|site| {
        view.npc_strike_options(site)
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
    !facts.is_captive(id)
        && facts.escort_group(id).map_or_else(
            || facts.owned_unit(id).is_none_or(|unit| unit.needs_orders()),
            |group| {
                group.members().all(|member| {
                    !facts.is_captive(member)
                        && facts
                            .owned_unit(member)
                            .is_some_and(|unit| unit.needs_orders() && !unit.movement.is_empty())
                })
            },
        )
}

fn npc_unit_order_selectable(kind: UnitOrderKind) -> bool {
    !matches!(
        kind,
        UnitOrderKind::Disband | UnitOrderKind::AutomateExploration
    )
}

fn npc_unit_ready(command: &Command, ready: impl Fn(UnitId) -> bool) -> bool {
    use crate::tactics::Command as T;
    match command {
        Command::System(crate::systems::SystemCommand::Culture(
            crate::culture::Command::DisbandPerson { .. },
        ))
        | Command::MoveTo { .. } => false,
        Command::MoveUnit { unit, .. }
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
        _ => UnitOrder::from_command(command)
            .is_none_or(|order| npc_unit_order_selectable(order.kind) && ready(order.unit)),
    }
}

#[cfg(test)]
mod tests;
