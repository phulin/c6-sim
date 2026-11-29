//! Semantic effects emitted once by authoritative transitions and resolved in a fixed order.

use crate::model::ImprovementKind;
use crate::research::ResearchKey;
use crate::{
    ids::*,
    model::{Era, Game, Phase, PlayerKind, Production, UnitKind},
    rules::{Ruleset, compiled_resources::ResourceRevealRequirements},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use super::Command;

/// Immutable killer facts needed after reciprocal damage removes its entity.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CombatKiller {
    pub kind: UnitKind,
    pub levied: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProductionSource {
    Production,
    Purchase,
    Grant,
    /// A free unit supplied by completing a district; movement instruction only.
    DistrictGrant,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum GameEvent {
    GreatPersonRecruited {
        actor: PlayerId,
        person: crate::culture::PersonDefId,
        class: crate::culture::Class,
        points_cost: i32,
        /// Shared candidates absent when the stock recruitment was recorded.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stock_closed_classes: Option<Vec<crate::culture::Class>>,
    },
    ReligionConverted {
        /// Owner of the action causing this transition; passive pressure has none.
        actor: Option<PlayerId>,
        source: crate::religion::ConversionSource,
        city: CityId,
        /// City owner at the conversion, before any later ownership change.
        city_owner: PlayerId,
        religion: ReligionId,
    },
    PantheonFounded {
        actor: PlayerId,
    },
    ReligionFounded {
        actor: PlayerId,
        religion: ReligionId,
        city: CityId,
    },
    ReligionCompleted {
        actor: PlayerId,
        religion: ReligionId,
    },
    TheologicalCombat {
        actor: PlayerId,
        attacker: UnitId,
        defender: UnitId,
        defender_owner: PlayerId,
        defender_killed: bool,
        plot: PlotId,
    },
    CityFounded {
        actor: PlayerId,
        city: CityId,
    },
    /// Apply the religion sampled before founding after City Built effects.
    FoundingReligion {
        actor: PlayerId,
        city: CityId,
        religion: ReligionId,
    },
    ProductionCompleted {
        actor: PlayerId,
        city: CityId,
        item: Production,
        source: ProductionSource,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        plaza_legacy_resolved: bool,
    },
    ResearchCompleted {
        actor: PlayerId,
        key: ResearchKey,
        civic: bool,
    },
    UnitCreated {
        actor: PlayerId,
        kind: UnitKind,
    },
    UnitKilled {
        actor: PlayerId,
        attacker: Option<UnitId>,
        #[serde(default)]
        killer: Option<CombatKiller>,
        victim_owner: PlayerId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        participant_eras: Option<[Era; 2]>,
        victim_kind: UnitKind,
        victim_strength: i32,
        plot: PlotId,
    },
    CityCaptured {
        actor: PlayerId,
        city: CityId,
        previous_owner: PlayerId,
    },
    TradeEstablished {
        actor: PlayerId,
        origin: CityId,
        destination: CityId,
    },
    TurnStarted {
        actor: PlayerId,
    },
    EraChanged {
        actor: PlayerId,
        era: Era,
    },
    ImprovementBuilt {
        actor: PlayerId,
        plot: PlotId,
        kind: ImprovementKind,
    },
    WarDeclared {
        actor: PlayerId,
        target: PlayerId,
    },
    UnitMoved {
        actor: PlayerId,
        unit: UnitId,
        from: PlotId,
        to: PlotId,
    },
    OutpostCleared {
        actor: PlayerId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        actor_era: Option<Era>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        archaeology_recorded: bool,
        plot: PlotId,
        unit: UnitId,
        /// Position of the clearing unit, which can differ from the outpost plot.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit_plot: Option<PlotId>,
    },
    CityLiberated {
        actor: PlayerId,
        city: CityId,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolutionPhase {
    #[default]
    Decisions,
    SemanticEffects,
    EntityReconciliation,
    Visibility,
    ResearchTriggers,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Flow {
    pub phase: ResolutionPhase,
    pub pending_events: std::collections::VecDeque<GameEvent>,
    /// Stock players revived by liberation after their turn was marked complete.
    #[serde(
        default,
        alias = "revived_city_states",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub(crate) revived_players: BTreeSet<PlayerId>,
    /// Reports for boosts already credited by synchronous callbacks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) pending_research_boosts: Vec<ResearchKey>,
}

pub fn emit_game_event(game: &mut Game, event: GameEvent) {
    crate::research_boosts::on_event(game, &event);
    game.flow.pending_events.push_back(event);
}

pub(super) fn settle_semantic_effects(rules: &Ruleset, game: &mut Game, trace: &mut Vec<String>) {
    settle_semantic_effects_with_changes(rules, game, trace, &mut PublicationChanges::full());
}

fn settle_semantic_effects_with_changes(
    rules: &Ruleset,
    game: &mut Game,
    trace: &mut Vec<String>,
    changes: &mut PublicationChanges,
) {
    game.flow.phase = ResolutionPhase::SemanticEffects;
    crate::resources::reconcile_luxury_amenities(rules, game);
    report_pending_research_boosts(game, trace);
    while let Some(event) = game.flow.pending_events.pop_front() {
        changes.event(&event);
        if let GameEvent::ResearchCompleted { key, civic, .. } = &event {
            trace.push(if *civic {
                format!("Completed civic {key}")
            } else {
                format!("Researched {key}")
            });
        }
        dispatch_event(rules, game, event, trace);
        report_pending_research_boosts(game, trace);
        crate::resources::reconcile_luxury_amenities(rules, game);
    }
}

fn report_pending_research_boosts(game: &mut Game, trace: &mut Vec<String>) {
    trace.extend(
        game.flow
            .pending_research_boosts
            .drain(..)
            .map(|key| format!("Research boost: {key}")),
    );
}

/// Run one semantic event; combat deaths supply immutable participant facts.
pub(super) fn dispatch_event(
    rules: &Ruleset,
    game: &mut Game,
    event: GameEvent,
    trace: &mut Vec<String>,
) {
    if let GameEvent::FoundingReligion {
        actor,
        city,
        religion,
    } = event
    {
        if game
            .cities
            .get(city)
            .is_some_and(|state| state.owner == actor)
        {
            crate::religion::apply_founding_religion(game, city, religion);
        }
        return;
    }
    if let GameEvent::WarDeclared { actor, target } = &event {
        crate::npc::free_cities::note_war(game, *actor, *target);
    }
    let _research_actor = if let GameEvent::ResearchCompleted { actor, key, civic } = &event {
        crate::research::catch_up_minor_research(
            rules,
            game,
            *actor,
            crate::research::ResearchKind::from_civic(*civic),
            key,
        );
        if let ResearchKey::Technology(id) = key {
            crate::resources::reveal_technology_resources(rules, game, *actor, *id);
            crate::resources::note_luxury_revelation(rules, game, *id);
        }
        Some(*actor)
    } else {
        None
    };
    for boost in crate::research_boosts::apply_completion_triggers(rules, game, &event) {
        trace.push(format!("Research boost: {}", boost.key));
    }
    trace.extend(crate::congress::on_event(rules, game, &event));
    trace.extend(crate::ordinary_content::on_event(rules, game, &event));
    trace.extend(crate::culture::on_great_people_event_with_reports(
        rules, game, &event,
    ));
    crate::culture::on_archaeology_event(rules, game, &event);
    crate::geography::on_event(rules, game, &event);
    crate::environment::on_event(rules, game, &event);
    trace.extend(crate::diplomacy::on_game_event(rules, game, &event));
    trace.extend(crate::diplomacy::on_citystate_event(rules, game, &event));
    trace.extend(crate::civilization::traits::on_event(rules, game, event));
}

fn reconcile_entities(
    rules: &Ruleset,
    game: &mut Game,
    trace: &mut Vec<String>,
    changes: &mut PublicationChanges,
) {
    game.flow.phase = ResolutionPhase::EntityReconciliation;
    crate::environment::reconcile_barriers(game);
    let levies_changed = crate::diplomacy::advance_levies_with_changes(rules, game, trace);
    let air_changed = crate::air::reconcile_with_changes(rules, game, trace);
    if levies_changed || air_changed {
        changes.policy_local = false;
        changes.require_full();
    }
    crate::resources::reconcile_luxury_amenities(rules, game);
    if changes.full {
        // Citizen assignments are updated at their action or city settlement.
        crate::city_economy::initialize_workforces(rules, game);
    }
    let entities = (
        game.units.len(),
        game.trade_routes.len(),
        game.world.camps.len(),
    );
    crate::espionage::reconcile(rules, game);
    if !changes.trusted_lifecycle {
        crate::tactics::cleanup(game);
    }
    let mission_validation = if changes.trusted_lifecycle {
        crate::npc::CampMissionValidation::Scoped
    } else {
        crate::npc::CampMissionValidation::Full
    };
    crate::npc::reconcile_with_mission_validation(game, mission_validation);
    let follower_counts_change = if changes.managed_religion {
        crate::religion::reconcile_session(game)
    } else {
        crate::religion::reconcile_full(game)
    };
    crate::civilization::complete::reconcile(game);
    crate::culture::reconcile_people(rules, game);
    crate::culture::reconcile_archaeologists(rules, game);
    crate::trade::reconcile(game);
    let leases = crate::diplomacy::reconcile_luxury_leases(rules, game);
    crate::resources::reconcile_luxury_amenities(rules, game);
    if !leases.is_empty()
        || follower_counts_change
        || entities
            != (
                game.units.len(),
                game.trade_routes.len(),
                game.world.camps.len(),
            )
    {
        // These effects can leave changed assignment inputs after the city pass.
        changes.require_full();
        changes.followup_full = true;
    }
    trace.extend(leases);
}

fn settle_effects(
    rules: &Ruleset,
    game: &mut Game,
    trace: &mut Vec<String>,
    changes: &mut PublicationChanges,
) {
    loop {
        settle_semantic_effects_with_changes(rules, game, trace, changes);
        reconcile_entities(rules, game, trace, changes);
        if game.flow.pending_events.is_empty() {
            break;
        }
    }
}

/// Provenance scoped to one exclusive simulator session.
#[derive(Default)]
pub(super) struct PublicationState {
    managed: bool,
    incremental_sight: bool,
    sight_initialized: bool,
    tracking: bool,
    settled: bool,
    full_count: u64,
    scoped_count: u64,
    policy_local: bool,
    policy_sight: Option<crate::visibility::NpcSightChanges>,
    boost_catalog: Option<crate::research_boosts::IndexedTriggers>,
    resource_reveals: Option<ResourceRevealRequirements>,
}

#[derive(Default)]
pub(super) struct PublicationChanges {
    full: bool,
    policy_local: bool,
    followup_full: bool,
    managed_religion: bool,
    managed_exploration: bool,
    trusted_lifecycle: bool,
    moved_units: Vec<UnitId>,
    ordinary_move: Option<UnitId>,
    changed_plot: Option<PlotId>,
}

impl PublicationChanges {
    pub(super) fn full() -> Self {
        Self {
            full: true,
            ..Self::default()
        }
    }

    fn require_full(&mut self) {
        self.full = true;
    }

    fn event(&mut self, event: &GameEvent) {
        match *event {
            GameEvent::UnitMoved { unit, .. } => self.moved_units.push(unit),
            // Semantic listeners can mutate remote actors and plots.
            _ => {
                self.policy_local = false;
                self.require_full();
            }
        }
    }

    pub(super) fn mark_unit_attack(&mut self, publication: &PublicationState) {
        self.policy_local = publication.settled;
    }
}

impl PublicationState {
    pub(super) fn managed(managed: bool) -> Self {
        Self {
            managed,
            incremental_sight: managed,
            ..Self::default()
        }
    }

    pub(super) fn standalone() -> Self {
        Self {
            incremental_sight: true,
            ..Self::default()
        }
    }

    pub(super) fn with_boost_catalog(
        mut self,
        catalog: crate::research_boosts::IndexedTriggers,
    ) -> Self {
        self.boost_catalog = Some(catalog);
        self
    }

    pub(super) fn with_resource_reveals(
        mut self,
        requirements: ResourceRevealRequirements,
    ) -> Self {
        self.resource_reveals = Some(requirements);
        self
    }

    pub(super) fn has_published_sightings(&self) -> bool {
        self.settled
    }

    pub(super) fn counts(&self) -> (u64, u64) {
        (self.scoped_count, self.full_count)
    }

    pub(super) fn begin_policy_observation(&mut self, actor: PlayerId) -> bool {
        self.policy_local = self.settled;
        self.policy_sight = self.settled.then(|| crate::visibility::NpcSightChanges::new(actor));
        self.policy_local
    }

    pub(super) fn finish_policy_observation(
        &mut self,
    ) -> Option<crate::visibility::NpcSightChanges> {
        self.policy_sight
            .take()
            .filter(|sight| self.policy_local && !sight.reset)
    }

    pub(super) fn start(&mut self, game: &mut Game, changes: &PublicationChanges) {
        if self.incremental_sight && !self.sight_initialized {
            // Game is publicly mutable between standalone calls and decision sessions.
            crate::visibility::invalidate_sight_sources(game);
            self.sight_initialized = true;
        }
        if self.managed && !self.tracking {
            crate::research_boosts::track(game);
            self.tracking = true;
        }
        if changes.full && self.tracking {
            crate::research_boosts::require_standing_pass(game);
        }
    }

    pub(super) fn stop(&mut self, game: &mut Game) {
        if self.policy_sight.take().is_some() {
            game.units.stop_policy_changes();
        }
        if self.managed {
            game.cities.stop_secondary_changes();
            game.bookkeeping.sight_relationship_changes = None;
        }
        if self.tracking {
            crate::research_boosts::untrack(game);
        }
    }

    pub(super) fn command(
        &self,
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        command: &Command,
    ) -> PublicationChanges {
        if let Command::MoveUnit { unit, to } = *command {
            return self.movement(game, actor, unit, &[to]);
        }
        if !self.settled {
            return PublicationChanges::full();
        }
        use crate::{city_economy::Command as City, production::QueueEdit, systems::SystemCommand};
        use Command::*;
        let mut changes = PublicationChanges::default();
        match command {
            MoveUnit { .. } => unreachable!(),
            MoveTo { .. }
            | WanderNearCamp { .. }
            | AutomateExploration { .. }
            | SkipUnit { .. }
            | SleepUnit { .. }
            | AlertUnit { .. }
            | WakeUnit { .. }
            | FortifyUnit { .. }
            | FortifyUntilHealed { .. }
            | RestAndRepair { .. } => {
                changes.policy_local = !matches!(
                    command, MoveTo { .. } | WanderNearCamp { .. } | AutomateExploration { .. }
                );
            }
            ChooseResearch { .. }
            | ChooseCivic { .. }
            | ChooseResearchDestination { .. }
            | AppendResearchDestination { .. }
            | CancelResearchDestination { .. } => {}
            // Only Gold and permission to edit the loadout change here.
            UnlockPolicies => {}
            EditProductionQueue {
                city,
                edit: QueueEdit::Append { item },
            } if matches!(
                item,
                Production::Unit(_)
                    | Production::Building(_)
                    | Production::Project(_)
                    | Production::Repair(_)
            ) && game.cities.get(*city).is_some_and(|city| {
                city.production.is_some() || !city.production_bank.queue.is_empty()
            }) =>
            {
                // The queue is already running or waiting. This adds a tail
                // entry without placing it or changing the active order.
            }
            SetProduction { city, production }
                if !matches!(
                    game.cities
                        .get(*city)
                        .and_then(|city| city.production.as_ref()),
                    Some(Production::Project(_))
                ) =>
            {
                match production {
                    Production::Unit(unit)
                        if rules
                            .units
                            .get(unit.kind)
                            .is_some_and(|definition| definition.resource_cost.is_none()) => {}
                    Production::Building(_) | Production::Repair(_) => {}
                    _ => changes.require_full(),
                }
            }
            AssignCitizen { .. }
            | SetCitizenFocus { .. }
            | System(SystemCommand::CityEconomy(
                City::LockTile { .. }
                | City::AssignSpecialists { .. }
                | City::ClearSpecialistAssignment { .. },
            )) => {}
            RepairTile { builder } | RemoveImprovement { builder }
                if game.systems.air.aircraft.is_empty() =>
            {
                let Some(plot) = game.units.get(*builder).map(|unit| unit.plot) else {
                    return PublicationChanges::full();
                };
                changes.changed_plot = Some(plot);
            }
            _ => changes.require_full(),
        }
        changes
    }

    pub(super) fn movement(
        &self,
        game: &Game,
        actor: PlayerId,
        unit: UnitId,
        segment: &[PlotId],
    ) -> PublicationChanges {
        let mut changes = PublicationChanges {
            ordinary_move: Some(unit),
            ..PublicationChanges::default()
        };
        if !self.managed || !self.settled {
            changes.require_full();
            return changes;
        }
        let camp_mission = crate::tactics::movement_participants(game, unit)
            .any(|id| game.systems.npc.units.contains_key(&id));
        if camp_mission && self.policy_sight.is_none() {
            changes.require_full();
            return changes;
        }
        if !game.systems.air.aircraft.is_empty()
            || segment.iter().any(|plot| {
                game.world.camps.contains_key(plot)
                    || game.systems.npc.villages.contains(plot)
                    || crate::environment::has_meteor_site(game, *plot)
                    || game
                        .units
                        .units_at(*plot)
                        .any(|(_, unit)| crate::systems::is_at_war(game, actor, unit.owner))
            })
            || crate::culture::all_people_sight_sources(game).any(|(owner, plot)| {
                segment.contains(&plot) && crate::systems::is_at_war(game, actor, owner)
            })
        {
            changes.require_full();
            return changes;
        }
        changes.policy_local = true;
        if camp_mission {
            changes.require_full();
        }
        changes
    }

    pub(super) fn route_return(
        &self,
        game: &Game,
        actor: PlayerId,
        unit: UnitId,
        to: PlotId,
    ) -> PublicationChanges {
        let mut changes = self.movement(game, actor, unit, &[to]);
        changes.ordinary_move = None;
        changes
            .moved_units
            .extend(crate::tactics::movement_participants(game, unit));
        changes
    }

    pub(super) fn publish(
        &mut self,
        rules: &Ruleset,
        game: &mut Game,
        trace: &mut Vec<String>,
        passage: Option<&crate::visibility::PassageSight>,
        mut changes: PublicationChanges,
    ) {
        if !self.settled {
            changes.require_full();
        }
        changes.managed_religion = self.managed;
        changes.managed_exploration = self.managed;
        // After the first publication, the exclusive session's unit and city
        // lifecycles keep tactical records and outpost references current.
        changes.trusted_lifecycle = self.managed && self.full_count != 0;
        if self.managed && self.full_count == 0 {
            // A Game cloned out of another session may carry its derived cursor.
            game.cities.stop_secondary_changes();
            game.bookkeeping.sight_relationship_changes = None;
            // Public Game edits can add orders between exclusive sessions.
            game.bookkeeping.exploring_units = crate::unit_orders::exploring_units(game);
        }
        let (full, followup_full, policy_local) = publish(
            rules,
            game,
            trace,
            passage,
            changes,
            self.incremental_sight || game.bookkeeping.sight_sites.is_some(),
            self.managed,
            self.boost_catalog.as_ref(),
            self.resource_reveals.as_ref(),
            self.policy_sight.as_mut(),
        );
        self.settled = self.managed && !followup_full;
        self.policy_local &= policy_local;
        if full {
            self.full_count += 1;
        } else {
            self.scoped_count += 1;
        }
    }
}

fn boost_quest_can_change_improvement_sources(game: &Game) -> bool {
    use crate::diplomacy::Quest;
    game.systems.diplomacy.city_states.values().any(|state| {
        state
            .quests
            .values()
            .any(|quest| matches!(quest, Quest::BoostCivic(_) | Quest::BoostTechnology(_)))
    })
}

/// Reconcile and refresh knowledge before evaluating research triggers. Any
/// effects from the refresh or triggers settle before publishing the decision.
pub(super) fn publish_decisions(rules: &Ruleset, game: &mut Game, trace: &mut Vec<String>) {
    publish(
        rules,
        game,
        trace,
        None,
        PublicationChanges::full(),
        false,
        false,
        None,
        None,
        None,
    );
}

fn publish(
    rules: &Ruleset,
    game: &mut Game,
    trace: &mut Vec<String>,
    mut passage: Option<&crate::visibility::PassageSight>,
    mut changes: PublicationChanges,
    incremental_sight: bool,
    managed_relationships: bool,
    boost_catalog: Option<&crate::research_boosts::IndexedTriggers>,
    resource_reveals: Option<&ResourceRevealRequirements>,
    mut policy_sight: Option<&mut crate::visibility::NpcSightChanges>,
) -> (bool, bool, bool) {
    if let Some(plot) = changes.changed_plot {
        crate::research_boosts::plot_changed(game, plot);
    }
    settle_effects(rules, game, trace, &mut changes);
    // Each city-state awards its first-meet envoys once. Each successful
    // research trigger consumes one boost for a player and catalog entry.
    loop {
        game.flow.phase = ResolutionPhase::Visibility;
        let first_meets = game.systems.diplomacy.first_meet_envoys.len();
        let ordinary_move = changes
            .ordinary_move
            .take()
            .filter(|unit| changes.moved_units.contains(unit));
        let moved_units = std::mem::take(&mut changes.moved_units);
        if incremental_sight {
            crate::visibility::publish_incremental_observing_npc(
                rules,
                game,
                passage.take(),
                None,
                &moved_units,
                resource_reveals,
                managed_relationships,
                policy_sight.as_deref_mut().filter(|_| changes.policy_local),
            );
        } else if changes.full {
            crate::visibility::refresh_visibility_with_passage(
                rules,
                game,
                passage.take(),
                &moved_units,
            );
        }
        if let Some(unit) = ordinary_move {
            crate::query::movement::settle_zone_of_control_after_move(rules, game, unit);
        }
        crate::unit_orders::reconcile(rules, game, trace, changes.managed_exploration);
        let awarded_envoy = game.systems.diplomacy.first_meet_envoys.len() > first_meets;
        if awarded_envoy {
            changes.require_full();
            changes.followup_full = true;
        }
        if !game.flow.pending_events.is_empty() {
            settle_effects(rules, game, trace, &mut changes);
            continue;
        }
        // A contact can change suzerainty without queuing another event.
        if awarded_envoy {
            continue;
        }

        game.flow.phase = ResolutionPhase::ResearchTriggers;
        crate::research_boosts::reconcile_buildings(game);
        let mut changed = false;
        if changes.full
            || crate::research_boosts::needs_standing_pass(game)
            || crate::research_boosts::next_dirty_actor(game, None).is_some()
                && boost_quest_can_change_improvement_sources(game)
        {
            // The full pass freezes its improvement candidates when it first
            // reads them. A quest can expand borders while granting a boost.
            let anchor = crate::research_boosts::begin_standing_pass(rules, game);
            use crate::research_boosts::TriggerPass;
            let pass = boost_catalog.map_or_else(
                || TriggerPass::new(rules),
                |catalog| TriggerPass::indexed(rules, catalog),
            );
            let players: Vec<_> = game.players.ids().collect();
            for owner in players {
                for boost in pass.apply_standing(game, owner, anchor) {
                    changed = true;
                    trace.push(format!("Research boost: {}", boost.key));
                }
            }
        } else {
            let mut previous = None;
            while let Some(owner) = crate::research_boosts::next_dirty_actor(game, previous) {
                previous = Some(owner);
                for boost in crate::research_boosts::apply_dirty(rules, game, owner) {
                    changed = true;
                    trace.push(format!("Research boost: {}", boost.key));
                }
            }
        }
        if changed {
            // Quest and research grants can affect sight and city assignments
            // without a queued semantic event.
            changes.require_full();
            changes.followup_full = true;
            crate::resources::reconcile_luxury_amenities(rules, game);
        }
        if !game.flow.pending_events.is_empty() {
            settle_effects(rules, game, trace, &mut changes);
        } else if !changed {
            break;
        }
    }
    crate::resources::reconcile_luxury_amenities(rules, game);
    if !finish_if_no_surviving_majors(game, trace)
        && let Some(victory) = crate::systems::victory_after_action(game)
    {
        game.world.winner = Some(victory);
        game.phase = Phase::Finished;
    }
    report_pending_research_boosts(game, trace);
    crate::npc::opening_combat::scan(rules, game);
    crate::npc::free_cities::refresh_targets(rules, game);
    game.flow.phase = ResolutionPhase::Decisions;
    (
        changes.full,
        changes.followup_full,
        changes.policy_local && !changes.followup_full,
    )
}

/// Major extinction keeps the historical actor and ends play before another activation.
pub(super) fn finish_if_no_surviving_majors(game: &mut Game, trace: &mut Vec<String>) -> bool {
    if game.phase != Phase::Finished
        && !game
            .players
            .iter()
            .any(|(_, player)| player.alive && player.kind == PlayerKind::Major)
    {
        game.phase = Phase::Finished;
        game.world.winner = None;
        trace.push("Game finished without a winner: no surviving major civilizations".into());
    }
    game.phase == Phase::Finished
}

#[cfg(test)]
mod publication_tests {
    use super::*;
    use crate::model::DistrictKind;
    use crate::model::PolicyKind;
    use crate::model::{CivilizationKind, LeaderKind};
    use crate::{
        air::{Aircraft, Base},
        civilization::CivilizationSelection,
        content::stock_ruleset,
        diplomacy,
        engine::Simulator,
        model::Unit,
        player_view::PlayerView,
        query,
        research_boosts::{self, Event},
        rules::UnitClass,
        setup::{GameConfig, new_game, new_game_with_roster},
    };

    fn reconciliation_game(rules: &Ruleset, city_states: u32) -> Game {
        new_game(
            rules,
            GameConfig {
                major_players: 2,
                city_states,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap()
    }

    fn managed_baseline(rules: &Ruleset, game: &mut Game) -> PublicationState {
        let mut state = PublicationState::managed(true);
        let changes = PublicationChanges::full();
        state.start(game, &changes);
        state.publish(rules, game, &mut Vec::new(), None, changes);
        if !state.settled {
            state.publish(
                rules,
                game,
                &mut Vec::new(),
                None,
                PublicationChanges::full(),
            );
        }
        assert!(state.settled);
        state
    }

    #[test]
    fn new_decision_boundaries_rebuild_sight_from_raw_player_edits() {
        use crate::{model::UnitKind, research::membership::TechnologyId};

        let rules = std::sync::Arc::new(stock_ruleset());
        let mut game = reconciliation_game(&rules, 0);
        let actor = game.active_player;
        let rival = game.players.ids().find(|&id| id != actor).unwrap();
        let unit = |owner, kind| {
            game.players
                .get(owner)
                .unwrap()
                .units
                .iter()
                .copied()
                .find(|&id| game.units.get(id).unwrap().kind == kind)
                .unwrap()
        };
        let settler = unit(actor, UnitKind::Settler);
        let observer = unit(rival, UnitKind::Warrior);
        let start = game.units.get(settler).unwrap().plot;
        let near = game
            .board
            .neighbors(start)
            .into_iter()
            .find(|&plot| game.board.get(plot).is_some_and(query::is_passable_land))
            .unwrap();
        game.units.relocate(observer, near).unwrap();
        let mut sim = Simulator::new(rules.clone(), game).unwrap();
        sim.execute(
            actor,
            Command::FoundCity {
                settler,
                name: "Steel City".into(),
            },
        )
        .unwrap();
        let city = sim.game.players.get(actor).unwrap().capital.unwrap();
        let walls = |game: &Game| {
            game.systems
                .entity_knowledge
                .for_player(rival)
                .unwrap()
                .cities
                .current(city)
                .unwrap()
                .walls
        };
        assert_eq!(walls(&sim.game), 0);
        let research = |technology| Command::ChooseResearch { technology };

        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert(TechnologyId::Steel);
        let mut session = sim.decision_session();
        session
            .execute(actor, research(TechnologyId::Mining))
            .unwrap();
        assert_eq!(walls(session.game()), 400);
        drop(session);

        let mut reloaded =
            Simulator::from_snapshot_json(rules, &sim.snapshot_json().unwrap()).unwrap();
        let mut session = reloaded.decision_session();
        session
            .execute(actor, research(TechnologyId::Pottery))
            .unwrap();
        assert_eq!(walls(session.game()), 400);
        drop(session);

        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .remove(&TechnologyId::Steel);
        sim.execute(actor, research(TechnologyId::AnimalHusbandry))
            .unwrap();
        assert_eq!(walls(&sim.game), 0);

        let game = &mut sim.game;
        let barbarians = game.players.insert(crate::model::Player {
            kind: crate::model::PlayerKind::Barbarian,
            alive: true,
            ..Default::default()
        });
        let candidates: Vec<_> = game.board.ids().collect();
        let home = candidates
            .into_iter()
            .find(|&plot| crate::npc::place_camp(game, plot).is_ok())
            .unwrap();
        let scout = crate::lifecycle::insert_unit(
            game,
            Unit {
                kind: UnitKind::Scout,
                owner: barbarians,
                plot: home,
                hp: 100,
                ..Default::default()
            },
        );
        game.systems.npc.units.insert(
            scout,
            crate::npc::CampUnit {
                home,
                role: crate::npc::Role::Scout { report: None },
            },
        );
        game.systems
            .npc
            .scout_birth_sight
            .insert(scout, crate::npc::CampKind::Land);
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert(TechnologyId::Steel);
        crate::npc::on_round(&sim.rules, game);
        assert!(game.systems.npc.scout_birth_sight.is_empty());
        assert_eq!(walls(game), 400);
    }

    #[test]
    fn managed_exploration_orders_can_be_woken_replaced_and_reenrolled() {
        let rules = stock_ruleset();
        let mut game = reconciliation_game(&rules, 0);
        let actor = game.active_player;
        let unit = game.players.get(actor).unwrap().units[0];
        let start = game.units.get(unit).unwrap().plot;
        let destination = game
            .board
            .neighbors(start)
            .into_iter()
            .find(|plot| {
                game.players
                    .get(actor)
                    .unwrap()
                    .known_plots
                    .contains_key(plot)
            })
            .unwrap();
        game.units.get_mut(unit).unwrap().movement = crate::MovementPoints::ZERO;
        let mut state = managed_baseline(&rules, &mut game);
        for (command, enrolled) in [
            (Command::AutomateExploration { unit }, true),
            (Command::WakeUnit { unit }, false),
            (Command::AutomateExploration { unit }, true),
            (Command::MoveTo { unit, destination }, false),
            (Command::AutomateExploration { unit }, true),
        ] {
            let report = Simulator::execute_with_publication(
                &rules, &mut game, actor, command, &mut state, None,
            )
            .unwrap();
            assert!(report.events.is_empty());
            assert_eq!(game.bookkeeping.exploring_units.contains(&unit), enrolled);
            assert_eq!(game.units.get(unit).unwrap().plot, start);
        }
    }

    #[test]
    fn managed_publication_reseeds_raw_exploration_orders_and_wakes_them_in_unit_order() {
        use crate::model::StandingOrder;

        let rules = stock_ruleset();
        let mut game = reconciliation_game(&rules, 0);
        managed_baseline(&rules, &mut game).stop(&mut game);
        let actor = game.active_player;
        let units = game.players.get(actor).unwrap().units.clone();
        let mut explorers = [units[0], units[1]];
        explorers.sort();
        for &unit in explorers.iter().rev() {
            game.units.get_mut(unit).unwrap().standing_order = StandingOrder::AutomateExploration;
        }
        game.players.get_mut(actor).unwrap().known_plots = game
            .board
            .plots
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, tile)| (PlotId::from_index(index), tile))
            .collect();
        game.players.get_mut(actor).unwrap().discovered = game
            .players
            .get(actor)
            .unwrap()
            .known_plots
            .keys()
            .copied()
            .collect();
        assert!(game.bookkeeping.exploring_units.is_empty());

        let saved = serde_json::to_string(&game).unwrap();
        assert!(!saved.contains("\"bookkeeping\""));
        let loaded: Game = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded.bookkeeping.exploring_units, explorers.into());
        let expected = explorers.map(|unit| {
            format!(
                "Unit {} ended Automate Exploration because the map is charted",
                unit.0
            )
        });

        for mut game in [game, loaded] {
            let mut state = PublicationState::managed(true);
            assert!(
                Simulator::execute_with_publication(
                    &rules,
                    &mut game,
                    actor,
                    Command::SkipUnit {
                        unit: UnitId(u32::MAX)
                    },
                    &mut state,
                    None,
                )
                .is_err()
            );
            assert_eq!(state.counts(), (0, 0));
            let mut events = Vec::new();
            state.publish(
                &rules,
                &mut game,
                &mut events,
                None,
                PublicationChanges::full(),
            );
            assert_eq!(
                events
                    .iter()
                    .filter(|event| event.contains("ended Automate Exploration"))
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
                expected.each_ref().map(String::as_str)
            );
            assert!(game.bookkeeping.exploring_units.is_empty());
        }
    }

    #[test]
    fn fresh_publication_validates_religion_state_cloned_from_a_managed_session() {
        let rules = stock_ruleset();
        let mut original = reconciliation_game(&rules, 0);
        let _session = managed_baseline(&rules, &mut original);
        let mut branch = original.clone();
        let missing = UnitId(u32::MAX);
        branch.systems.religion.initialized_units.insert(missing);

        let mut publication = PublicationState::managed(true);
        let changes = PublicationChanges::full();
        publication.start(&mut branch, &changes);
        publication.publish(&rules, &mut branch, &mut Vec::new(), None, changes);
        assert!(!branch.systems.religion.initialized_units.contains(&missing));
        publication.stop(&mut branch);
        assert_eq!(branch.cities.take_secondary_changes(), None);
    }

    #[test]
    fn fresh_managed_publication_cleans_raw_tactics_after_failed_commands() {
        let rules = stock_ruleset();
        let mut game = reconciliation_game(&rules, 0);
        managed_baseline(&rules, &mut game).stop(&mut game);
        let actor = game.active_player;
        let unit = game.players.get(actor).unwrap().units[0];
        let missing_unit = UnitId(u32::MAX);
        let missing_city = CityId(u32::MAX);
        let tactics = &mut game.systems.tactics;
        tactics.free_promotions.insert(unit, 0);
        tactics.promotion_levels.insert(missing_unit, 1);
        tactics.civilian_origins.insert(missing_unit, actor);
        tactics.units.entry(unit).or_default().escort =
            Some(crate::tactics::EscortMembership::Companion {
                anchor: missing_unit,
            });
        tactics.units.entry(missing_unit).or_default();
        tactics.city_attacks.insert(missing_city);
        tactics.city_attack_counts.insert(missing_city, 1);

        let mut state = PublicationState::managed(true);
        for _ in 0..2 {
            assert!(
                Simulator::execute_with_publication(
                    &rules,
                    &mut game,
                    actor,
                    Command::SkipUnit { unit: missing_unit },
                    &mut state,
                    None,
                )
                .is_err()
            );
            assert_eq!(state.counts(), (0, 0));
            assert!(game.systems.tactics.city_attacks.contains(&missing_city));
        }
        execute_with_full_oracle(
            &rules,
            &mut game,
            &mut state,
            Command::SkipUnit { unit },
            true,
        );
        let tactics = &game.systems.tactics;
        assert!(!tactics.free_promotions.contains_key(&unit));
        assert!(!tactics.promotion_levels.contains_key(&missing_unit));
        assert!(!tactics.civilian_origins.contains_key(&missing_unit));
        assert!(!tactics.units.contains_key(&missing_unit));
        assert!(tactics.units[&unit].escort.is_none());
        assert!(!tactics.city_attacks.contains(&missing_city));
        assert!(!tactics.city_attack_counts.contains_key(&missing_city));
        state.stop(&mut game);
    }

    fn execute_with_full_oracle(
        rules: &Ruleset,
        game: &mut Game,
        state: &mut PublicationState,
        command: Command,
        full_publication: bool,
    ) -> Vec<String> {
        let actor = game.active_player;
        let mut full = Simulator {
            rules: rules.clone().into(),
            game: game.clone(),
        };
        research_boosts::untrack(&mut full.game);
        let expected = full.execute(actor, command.clone()).unwrap();
        let before = state.counts();
        let report =
            Simulator::execute_with_publication(rules, game, actor, command, state, None).unwrap();

        let expected_counts = if full_publication {
            (before.0, before.1 + 1)
        } else {
            (before.0 + 1, before.1)
        };
        assert_eq!(state.counts(), expected_counts);
        assert_eq!(
            serde_json::to_value(&report).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        assert_eq!(game.rng, full.game.rng);
        assert_eq!(
            game.systems.entity_knowledge,
            full.game.systems.entity_knowledge
        );
        super::super::assert_publication_equivalent(game, &full.game, "entity reconciliation");
        let choices = |game| {
            PlayerView::new(rules, game)
                .unwrap()
                .with_published_sightings(true)
                .action_space()
                .unwrap()
                .representative_commands()
        };
        assert_eq!(choices(game), choices(&full.game));
        report.events
    }

    fn execute_scoped_order_with_full_oracle(
        rules: &Ruleset,
        game: &mut Game,
        state: &mut PublicationState,
        unit: UnitId,
    ) -> Vec<String> {
        let command = Command::SkipUnit { unit };
        assert!(
            !state
                .command(rules, game, game.active_player, &command)
                .full
        );
        execute_with_full_oracle(rules, game, state, command, true)
    }

    #[test]
    fn paid_policy_unlock_publishes_gold_and_policy_choices() {
        let rules = stock_ruleset();
        let mut sim = Simulator::new(rules.clone().into(), reconciliation_game(&rules, 0)).unwrap();
        let actor = sim.game.active_player;
        assert!(
            super::super::grant_research(
                &rules,
                &mut sim.game,
                actor,
                &crate::research::ResearchKey::Civic(
                    crate::research::membership::CivicId::CodeOfLaws
                ),
                true
            )
            .unwrap()
        );
        sim.execute(
            actor,
            Command::SetPolicies {
                policies: vec![PolicyKind::Discipline, PolicyKind::UrbanPlanning],
            },
        )
        .unwrap();
        sim.game.turn += 1;
        crate::government::clear_configuration_access(sim.game.players.get_mut(actor).unwrap());
        let fee = crate::government::policy_unlock_quote(&rules, &sim.game, actor)
            .unwrap()
            .gold_cost;
        assert!(fee > 0);
        sim.game.players.get_mut(actor).unwrap().gold.set_cents(fee);
        let mut state = managed_baseline(&rules, &mut sim.game);
        let view = sim.player_view().unwrap();
        assert!(view.allows(&Command::UnlockPolicies).unwrap());
        assert!(view.policy_loadout_options().unwrap().is_none());

        let policies = sim.game.players.get(actor).unwrap().policies.clone();
        execute_with_full_oracle(
            &rules,
            &mut sim.game,
            &mut state,
            Command::UnlockPolicies,
            false,
        );
        assert_eq!(sim.game.players.get(actor).unwrap().policies, policies);
        let view = sim.player_view().unwrap();
        assert_eq!(view.gold(), 0);
        assert!(!view.allows(&Command::UnlockPolicies).unwrap());
        assert!(view.policy_loadout_options().unwrap().is_some());
    }

    #[test]
    fn placement_free_append_scopes_only_already_scheduled_cities() {
        use crate::production::QueueEdit;

        let rules = stock_ruleset();
        let mut sim = Simulator::new(rules.clone().into(), reconciliation_game(&rules, 0)).unwrap();
        let actor = sim.game.active_player;
        let founder = sim
            .game
            .players
            .get(actor)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|&id| sim.game.units.get(id).unwrap().kind == UnitKind::Settler)
            .unwrap();
        sim.execute(
            actor,
            Command::FoundCity {
                settler: founder,
                name: "Capital".into(),
            },
        )
        .unwrap();
        let city = sim.game.players.get(actor).unwrap().capital.unwrap();
        let mut state = managed_baseline(&rules, &mut sim.game);
        let append = |item| Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append { item },
        };
        let monument = Production::Building(crate::model::BuildingKind::Monument);
        let warrior = Production::Unit(UnitKind::Warrior.into());
        execute_with_full_oracle(
            &rules,
            &mut sim.game,
            &mut state,
            append(monument.clone()),
            true,
        );
        execute_with_full_oracle(
            &rules,
            &mut sim.game,
            &mut state,
            append(warrior.clone()),
            false,
        );
        let active = sim.game.cities.get(city).unwrap();
        assert_eq!(active.production.as_ref(), Some(&monument));
        assert_eq!(active.production_bank.queue, std::slice::from_ref(&warrior));

        state.stop(&mut sim.game);
        sim.game.cities.get_mut(city).unwrap().production = None;
        let mut state = managed_baseline(&rules, &mut sim.game);
        execute_with_full_oracle(
            &rules,
            &mut sim.game,
            &mut state,
            append(monument.clone()),
            false,
        );
        let waiting = sim.game.cities.get(city).unwrap();
        assert!(waiting.production.is_none());
        assert_eq!(waiting.production_bank.queue, [warrior, monument]);

        let place_campus = append(Production::District {
            kind: DistrictKind::Campus,
            plot: waiting.plot,
            layout: Default::default(),
        });
        assert!(state.command(&rules, &sim.game, actor, &place_campus).full);
        let retry = Command::EditProductionQueue {
            city,
            edit: QueueEdit::Retry,
        };
        assert!(state.command(&rules, &sim.game, actor, &retry).full);
    }

    #[test]
    fn silent_patrol_recall_refreshes_managed_publication() {
        let rules = stock_ruleset();
        let mut game = reconciliation_game(&rules, 0);
        let actor = game.active_player;
        let rival = game.players.ids().find(|&id| id != actor).unwrap();
        let starting_units = &game.players.get(actor).unwrap().units;
        let skip = starting_units[0];
        // The carrier gains the fighter's sight range once the fighter is aboard.
        let patrol_distance = rules.units[UnitKind::Fighter].sight + 1;
        let (home, patrol) = game
            .board
            .ids()
            .filter(|&plot| game.board.get(plot).is_some_and(query::is_navigable_water))
            .find_map(|home| {
                game.board
                    .ids()
                    .find(|&plot| {
                        game.board.distance(home, plot) == Some(patrol_distance)
                            && game.board.get(plot).unwrap().owner.is_none()
                            && starting_units.iter().all(|&id| {
                                let start = game.units.get(id).unwrap().plot;
                                game.board.distance(start, plot).is_some_and(|d| d > 4)
                            })
                    })
                    .map(|patrol| (home, patrol))
            })
            .unwrap();
        let carrier = crate::lifecycle::insert_unit(
            &mut game,
            Unit {
                owner: actor,
                plot: home,
                kind: UnitKind::AircraftCarrier,
                hp: 100,
                ..Unit::default()
            },
        );
        let fighter = crate::lifecycle::insert_unit(
            &mut game,
            Unit {
                owner: actor,
                plot: patrol,
                kind: UnitKind::Fighter,
                hp: 100,
                ..Unit::default()
            },
        );
        game.systems.air.aircraft.insert(
            fighter,
            Aircraft {
                base: Base::Carrier(carrier),
                patrol: Some(patrol),
            },
        );
        let mut state = managed_baseline(&rules, &mut game);
        assert_eq!(game.systems.air.aircraft[&fighter].patrol, Some(patrol));
        assert!(game.players.get(actor).unwrap().visible.contains(&patrol));

        // The rival's borders are open until Early Empire.
        game.players
            .get_mut(rival)
            .unwrap()
            .civics
            .insert(crate::research::membership::CivicId::EarlyEmpire);
        assert!(!crate::diplomacy::has_open_borders(
            &rules, &game, rival, actor
        ));
        game.board.get_mut(patrol).unwrap().owner = Some(rival);
        let mut reconciled = game.clone();
        assert!(crate::air::reconcile(&rules, &mut reconciled).is_empty());
        execute_scoped_order_with_full_oracle(&rules, &mut game, &mut state, skip);
        assert_eq!(game.units.get(fighter).unwrap().plot, home);
        assert_eq!(game.systems.air.aircraft[&fighter].patrol, None);
        assert!(!game.players.get(actor).unwrap().visible.contains(&patrol));
    }

    #[test]
    fn levy_return_refreshes_managed_publication_and_keeps_report() {
        let rules = stock_ruleset();
        let mut game = reconciliation_game(&rules, 1);
        let actor = game.active_player;
        let city_state = game
            .players
            .iter()
            .find(|(_, player)| player.kind == PlayerKind::CityState)
            .unwrap()
            .0;
        let player = game.players.get_mut(actor).unwrap();
        let skip = player.units[0];
        player.met.insert(city_state);
        player.gold.set_cents(100_000);
        diplomacy::grant_envoys(&rules, &mut game, actor, city_state, 3);
        diplomacy::levy_army(&rules, &mut game, actor, city_state);
        let units = game.systems.diplomacy.levies[0].units.clone();
        assert!(!units.is_empty());
        assert!(
            units
                .iter()
                .all(|&id| game.units.get(id).unwrap().owner == actor)
        );
        let levied = units[0];
        let plot = game.units.get(levied).unwrap().plot;
        let companion = crate::lifecycle::insert_unit(
            &mut game,
            Unit {
                owner: actor,
                kind: UnitKind::Builder,
                plot,
                hp: 100,
                movement: crate::MovementPoints::from_whole(2),
                ..Unit::default()
            },
        );
        let mut state = managed_baseline(&rules, &mut game);
        execute_with_full_oracle(
            &rules,
            &mut game,
            &mut state,
            link_escort(levied, companion),
            true,
        );
        assert_eq!(crate::tactics::escort(&game, levied), Some(companion));

        game.players
            .get_mut(actor)
            .unwrap()
            .envoys
            .remove(&city_state);
        assert_eq!(diplomacy::suzerain(&game, city_state), None);
        let events = execute_scoped_order_with_full_oracle(&rules, &mut game, &mut state, skip);
        assert_eq!(
            events,
            [format!("City-state {} levy returned", city_state.0)]
        );
        assert!(game.systems.diplomacy.levies[0].returned);
        assert!(
            units
                .iter()
                .all(|&id| game.units.get(id).unwrap().owner == city_state)
        );
        assert_eq!(crate::tactics::escort(&game, levied), None);
        assert_eq!(crate::tactics::escort(&game, companion), None);
        assert_eq!(game.units.get(companion).unwrap().owner, actor);
    }

    fn link_escort(military: UnitId, civilian: UnitId) -> Command {
        Command::System(crate::systems::SystemCommand::Tactics(
            crate::tactics::Command::LinkEscort { military, civilian },
        ))
    }

    #[test]
    fn warm_managed_disband_retires_tactics_and_detaches_companion() {
        let rules = stock_ruleset();
        let mut game = reconciliation_game(&rules, 0);
        let actor = game.active_player;
        let find = |kind| {
            game.units
                .iter()
                .find(|(_, unit)| unit.owner == actor && unit.kind == kind)
                .unwrap()
                .0
        };
        let warrior = find(UnitKind::Warrior);
        let settler = find(UnitKind::Settler);
        let plot = game.units.get(settler).unwrap().plot;
        game.units.relocate(warrior, plot).unwrap();
        crate::tactics::grant_free_promotion(&rules, &mut game, warrior, 1).unwrap();
        let mut state = managed_baseline(&rules, &mut game);
        execute_with_full_oracle(
            &rules,
            &mut game,
            &mut state,
            link_escort(warrior, settler),
            true,
        );
        assert_eq!(crate::tactics::escort(&game, settler), Some(warrior));

        execute_with_full_oracle(
            &rules,
            &mut game,
            &mut state,
            Command::DisbandUnit { unit: warrior },
            true,
        );
        assert!(!game.units.contains(warrior));
        assert!(!game.systems.tactics.units.contains_key(&warrior));
        assert!(!game.systems.tactics.free_promotions.contains_key(&warrior));
        assert!(!game.systems.tactics.promotion_levels.contains_key(&warrior));
        assert_eq!(crate::tactics::escort(&game, settler), None);
    }

    #[test]
    fn warm_managed_raze_retires_city_attack_records() {
        use crate::systems::{CaptureDisposition, PendingCapture, SystemCommand};

        let rules = stock_ruleset();
        let mut game = reconciliation_game(&rules, 0);
        let actor = game.active_player;
        let rival = game
            .players
            .iter()
            .find(|&(id, player)| id != actor && player.kind == PlayerKind::Major)
            .unwrap()
            .0;
        let plot = game
            .board
            .ids()
            .find(|&plot| {
                game.board.get(plot).is_some_and(query::is_passable_land)
                    && crate::geography::natural_wonder_at(&game, plot).is_none()
            })
            .unwrap();
        let city = crate::lifecycle::insert_city(
            &mut game,
            crate::model::City {
                owner: actor,
                founder: rival,
                owner_before_occupation: Some(rival),
                occupied: true,
                plot,
                population: 2,
                territory: [plot].into(),
                ..Default::default()
            },
        );
        game.board.get_mut(plot).unwrap().city = Some(city);
        game.systems.pending_captures.insert(
            city,
            PendingCapture {
                captor: actor,
                previous_owner: rival,
            },
        );
        game.systems.tactics.city_attacks.insert(city);
        game.systems.tactics.city_attack_counts.insert(city, 1);
        let mut state = managed_baseline(&rules, &mut game);
        assert_eq!(game.systems.tactics.city_attack_counts[&city], 1);

        let events = execute_with_full_oracle(
            &rules,
            &mut game,
            &mut state,
            Command::System(SystemCommand::ResolveCapturedCity {
                city,
                disposition: CaptureDisposition::Raze,
            }),
            true,
        );
        assert!(events.contains(&format!("Razed captured city {}", city.0)));
        assert!(!game.cities.contains(city));
        assert!(!game.systems.tactics.city_attacks.contains(&city));
        assert!(!game.systems.tactics.city_attack_counts.contains_key(&city));
    }

    #[test]
    fn movement_publication_admission_tracks_hidden_hostile_occupants() {
        use crate::visibility::refresh_visibility;

        let rules = stock_ruleset();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..Default::default()
            },
        )
        .unwrap();
        let actor = game.active_player;
        let rival = game
            .players
            .iter()
            .find(|&(id, player)| id != actor && player.kind == PlayerKind::Major)
            .unwrap()
            .0;
        let mover = game.players.get(actor).unwrap().units[0];
        let start = game.units.get(mover).unwrap().plot;
        let waypoint = game.board.neighbors(start)[0];
        let remote = game
            .board
            .ids()
            .find(|&plot| game.board.distance(start, plot).is_some_and(|n| n > 6))
            .unwrap();
        let spy_destination = game.board.neighbors(remote)[0];
        for unit in game.players.get(rival).unwrap().units.clone() {
            game.units.get_mut(unit).unwrap().plot = remote;
        }
        let spy = crate::lifecycle::insert_unit(
            &mut game,
            Unit {
                owner: rival,
                plot: waypoint,
                kind: UnitKind::Spy,
                hp: 100,
                ..Unit::default()
            },
        );
        let mut state = PublicationState::managed(true);
        assert!(state.movement(&game, actor, mover, &[waypoint]).full);
        state.start(&mut game, &PublicationChanges::full());
        state.publish(
            &rules,
            &mut game,
            &mut Vec::new(),
            None,
            PublicationChanges::full(),
        );
        // Follow-up full publication can be required by the opening discoveries.
        state.publish(
            &rules,
            &mut game,
            &mut Vec::new(),
            None,
            PublicationChanges::full(),
        );
        assert!(state.settled);
        assert!(!state.movement(&game, actor, mover, &[waypoint]).full);
        game.diplomacy.relation_mut(actor, rival).at_war = true;
        assert!(state.movement(&game, actor, mover, &[waypoint]).full);
        assert!(!state.movement(&game, actor, mover, &[spy_destination]).full);
        let view = PlayerView::new(&rules, &game).unwrap();
        assert!(view.is_visible(waypoint));
        let contacts = |view: &PlayerView<'_>| {
            let knowledge = view.entity_knowledge().unwrap();
            assert!(knowledge.units.current(spy).is_none());
            knowledge
                .current_units_at(waypoint)
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };
        let before_contacts = contacts(&view);

        game.units.get_mut(spy).unwrap().plot = spy_destination;
        let mut changes = PublicationChanges::default();
        changes.event(&GameEvent::UnitMoved {
            actor: rival,
            unit: spy,
            from: waypoint,
            to: spy_destination,
        });
        let mut full = game.clone();
        refresh_visibility(&rules, &mut full);
        let before = state.counts();
        state.publish(&rules, &mut game, &mut Vec::new(), None, changes);
        assert_eq!(state.counts(), (before.0 + 1, before.1));
        assert!(!state.movement(&game, actor, mover, &[waypoint]).full);
        assert!(
            state
                .movement(&game, actor, mover, &[waypoint, spy_destination])
                .full
        );
        assert_eq!(game.systems.entity_knowledge, full.systems.entity_knowledge);
        let view = PlayerView::new(&rules, &game).unwrap();
        assert!(view.is_visible(waypoint));
        assert_eq!(contacts(&view), before_contacts);
    }

    #[test]
    fn scoped_triggers_reenter_semantic_effects_in_order() {
        let rules = stock_ruleset();
        let mut game = new_game_with_roster(
            &rules,
            GameConfig {
                width: 24,
                height: 16,
                major_players: 2,
                city_states: 0,
                ..Default::default()
            },
            &[
                CivilizationSelection {
                    civilization: CivilizationKind::Babylon,
                    leader: LeaderKind::Hammurabi,
                },
                CivilizationSelection {
                    civilization: CivilizationKind::Rome,
                    leader: LeaderKind::Trajan,
                },
            ],
        )
        .unwrap();
        let mut state = PublicationState::managed(true);
        state.start(&mut game, &PublicationChanges::full());
        state.publish(
            &rules,
            &mut game,
            &mut Vec::new(),
            None,
            PublicationChanges::full(),
        );
        assert!(state.settled);
        let actor = game.active_player;
        for _ in 0..3 {
            research_boosts::record(
                &mut game,
                actor,
                Event::CombatKill {
                    attacker_kind: UnitKind::Slinger,
                    attacker_class: UnitClass::Ranged,
                    victim_kind: UnitKind::Warrior,
                    victim_class: UnitClass::Melee,
                    victim_barbarian: true,
                },
            );
        }
        let mut oracle = game.clone();
        research_boosts::untrack(&mut oracle);
        let mut expected = Vec::new();
        publish_decisions(&rules, &mut oracle, &mut expected);
        let mut trace = Vec::new();
        state.publish(
            &rules,
            &mut game,
            &mut trace,
            None,
            PublicationChanges::default(),
        );
        assert_eq!(trace, expected);
        assert!(trace.iter().any(|line| line == "Researched archery"));
        assert!(trace.iter().any(|line| line == "Researched bronze_working"));
        assert_eq!(game.flow.phase, ResolutionPhase::Decisions);
        assert!(game.flow.pending_events.is_empty());
        super::super::assert_publication_equivalent(&game, &oracle, "chained research boosts");
    }
}
