//! Semantic effects emitted once by authoritative transitions and resolved in a fixed order.

use crate::model::ImprovementKind;
use crate::research::ResearchKey;
use crate::{
    city_economy::CitizenChanges,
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
        changes.event(game, &event);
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
        changes.require_full();
    }
    if changes.full {
        changes.citizens.all();
    }
    crate::resources::reconcile_luxury_amenities(rules, game);
    trace.extend(crate::city_economy::reconcile_changes(
        rules,
        game,
        &mut changes.citizens,
    ));
    let entities = (
        game.units.len(),
        game.trade_routes.len(),
        game.world.camps.len(),
    );
    crate::espionage::reconcile(rules, game);
    crate::tactics::cleanup(game);
    let mission_validation = if changes.full {
        crate::npc::CampMissionValidation::Full
    } else {
        crate::npc::CampMissionValidation::Scoped
    };
    crate::npc::reconcile_with_mission_validation(game, mission_validation);
    let follower_counts_change = !game.world.religions.is_empty()
        && game.cities.iter().any(|(id, city)| {
            game.systems
                .religion
                .population
                .get(&id)
                .is_some_and(|&population| population != city.population)
        });
    crate::religion::reconcile(game);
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
    tracking: bool,
    settled: bool,
    full_count: u64,
    scoped_count: u64,
    sites: Option<crate::visibility::intelligence::Sites>,
    boost_catalog: Option<crate::research_boosts::IndexedTriggers>,
    resource_reveals: Option<ResourceRevealRequirements>,
}

#[derive(Default)]
pub(super) struct PublicationChanges {
    full: bool,
    followup_full: bool,
    sight: BTreeSet<PlayerId>,
    changed_entities: BTreeSet<PlotId>,
    moved_units: Vec<UnitId>,
    ordinary_move: Option<UnitId>,
    changed_plot: Option<PlotId>,
    citizens: CitizenChanges,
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

    fn city_center(&mut self, game: &Game, plot: PlotId) {
        if let Some(city) = game.board.get(plot).and_then(|tile| tile.city) {
            self.citizens.city_outputs(city);
        }
    }

    fn record_placement(
        &mut self,
        game: &Game,
        actor: PlayerId,
        unit: UnitId,
        from: PlotId,
        to: PlotId,
    ) {
        self.moved_units.push(unit);
        if !self.full {
            self.sight.insert(actor);
            self.changed_entities.extend([from, to]);
            self.city_center(game, from);
            self.city_center(game, to);
        }
    }

    fn event(&mut self, game: &Game, event: &GameEvent) {
        match *event {
            GameEvent::UnitMoved {
                actor,
                unit,
                from,
                to,
            } => self.record_placement(game, actor, unit, from, to),
            // Semantic listeners can mutate remote actors and plots.
            _ => self.require_full(),
        }
    }
}

impl PublicationState {
    pub(super) fn managed(managed: bool) -> Self {
        Self {
            managed,
            sites: managed.then(crate::visibility::intelligence::Sites::for_decision_session),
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

    pub(super) fn start(&mut self, game: &mut Game, changes: &PublicationChanges) {
        if self.managed && !self.tracking {
            crate::research_boosts::track(game);
            self.tracking = true;
        }
        if changes.full && self.tracking {
            crate::research_boosts::mark_all(game);
        }
    }

    pub(super) fn stop(&mut self, game: &mut Game) {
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
            | RestAndRepair { .. }
            | ChooseResearch { .. }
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
                            .is_some_and(|definition| definition.resource_cost.is_none()) =>
                    {
                        changes.citizens.city(*city);
                    }
                    Production::Building(_) | Production::Repair(_) => {
                        changes.citizens.city(*city);
                    }
                    _ => changes.require_full(),
                }
            }
            AssignCitizen { city, .. }
            | SetCitizenFocus { city, .. }
            | System(SystemCommand::CityEconomy(
                City::LockTile { city, .. }
                | City::AssignSpecialists { city, .. }
                | City::ClearSpecialistAssignment { city, .. },
            )) => changes.citizens.city(*city),
            RepairTile { builder } | RemoveImprovement { builder }
                if game.systems.air.aircraft.is_empty() =>
            {
                let Some(plot) = game.units.get(*builder).map(|unit| unit.plot) else {
                    return PublicationChanges::full();
                };
                changes.changed_plot = Some(plot);
                changes.citizens.plot(plot);
                if let Some(tile) = game.board.get(plot)
                    && let Some(improvement) = &tile.improvement
                    && crate::environment::improvement_power(improvement.kind).is_some()
                    && let Some(owner) = tile.owner
                {
                    changes.citizens.player(owner);
                }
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
        if self.sites.is_none() || !self.settled {
            changes.require_full();
            return changes;
        }
        if crate::tactics::movement_participants(game, unit)
            .any(|id| game.systems.npc.units.contains_key(&id))
            || !game.systems.air.aircraft.is_empty()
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
        // A stopped step can temporarily add its attempted destination to visible.
        changes.sight.insert(actor);
        changes
    }

    pub(super) fn route_return(
        &self,
        game: &Game,
        actor: PlayerId,
        unit: UnitId,
        from: PlotId,
        to: PlotId,
    ) -> PublicationChanges {
        let mut changes = self.movement(game, actor, unit, &[to]);
        changes.ordinary_move = None;
        for id in crate::tactics::movement_participants(game, unit) {
            changes.record_placement(game, actor, id, from, to);
        }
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
        let (full, followup_full) = publish(
            rules,
            game,
            trace,
            passage,
            changes,
            self.sites.as_mut(),
            self.boost_catalog.as_ref(),
            self.resource_reveals.as_ref(),
        );
        self.settled = self.managed && !followup_full;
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
    mut sites: Option<&mut crate::visibility::intelligence::Sites>,
    boost_catalog: Option<&crate::research_boosts::IndexedTriggers>,
    resource_reveals: Option<&ResourceRevealRequirements>,
) -> (bool, bool) {
    if !changes.full
        && let Some(plot) = changes.changed_plot
    {
        crate::research_boosts::plot_changed(game, plot);
        changes.changed_entities.insert(plot);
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
        if !changes.full
            && (!changes.sight.is_empty()
                || !changes.changed_entities.is_empty()
                || passage.is_some())
        {
            let moved_units = std::mem::take(&mut changes.moved_units);
            if sites.as_deref_mut().is_some_and(|sites| {
                crate::visibility::refresh_visibility_for_changes(
                    rules,
                    game,
                    passage,
                    &std::mem::take(&mut changes.sight),
                    &std::mem::take(&mut changes.changed_entities),
                    &moved_units,
                    sites,
                    resource_reveals,
                )
            }) {
                passage = None;
            } else {
                changes.moved_units = moved_units;
                changes.require_full();
            }
        }
        if changes.full {
            let moved_units = std::mem::take(&mut changes.moved_units);
            if let Some(sites) = sites.as_deref_mut() {
                crate::visibility::refresh_visibility_with_sites(
                    rules,
                    game,
                    passage.take(),
                    &moved_units,
                    sites,
                    resource_reveals,
                );
            } else {
                crate::visibility::refresh_visibility_with_passage(
                    rules,
                    game,
                    passage.take(),
                    &moved_units,
                );
            }
        }
        if let Some(unit) = ordinary_move {
            crate::query::movement::settle_zone_of_control_after_move(rules, game, unit);
        }
        crate::unit_orders::reconcile(rules, game, trace);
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
        let mut changed = false;
        if changes.full
            || crate::research_boosts::is_full_pass(game)
            || crate::research_boosts::next_dirty_actor(game, None).is_some()
                && boost_quest_can_change_improvement_sources(game)
        {
            // The full pass freezes its improvement candidates when it first
            // reads them. A quest can expand borders while granting a boost.
            crate::research_boosts::begin_full_pass(game);
            use crate::research_boosts::TriggerPass;
            let pass = boost_catalog.map_or_else(
                || TriggerPass::new(rules),
                |catalog| TriggerPass::indexed(rules, catalog),
            );
            let players: Vec<_> = game.players.ids().collect();
            for owner in players {
                for boost in pass.apply(game, owner) {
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
    (changes.full, changes.followup_full)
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
    use crate::model::PolicyKind;
    use super::*;
    use crate::model::DistrictKind;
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
        let mut state = managed_baseline(&rules, &mut game);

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
        changes.event(
            &game,
            &GameEvent::UnitMoved {
                actor: rival,
                unit: spy,
                from: waypoint,
                to: spy_destination,
            },
        );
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
