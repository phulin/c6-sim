//! Semantic effects emitted once by authoritative transitions and resolved in a fixed order.
use crate::{
    ids::*,
    model::{Era, Game, Phase, PlayerKind, Production},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

/// Immutable killer facts needed after reciprocal damage removes its entity.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CombatKiller {
    pub kind: String,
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
        person: String,
        class: crate::culture::Class,
        points_cost: i32,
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
    ProductionCompleted {
        actor: PlayerId,
        city: CityId,
        item: Production,
        source: ProductionSource,
    },
    ResearchCompleted {
        actor: PlayerId,
        key: String,
        civic: bool,
    },
    UnitKilled {
        actor: PlayerId,
        attacker: Option<UnitId>,
        #[serde(default)]
        killer: Option<CombatKiller>,
        victim_owner: PlayerId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        participant_eras: Option<[Era; 2]>,
        victim_kind: String,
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
        kind: String,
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
        plot: PlotId,
        unit: UnitId,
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
}

pub fn emit_game_event(game: &mut Game, event: GameEvent) {
    game.flow.pending_events.push_back(event);
}

pub(super) fn settle_semantic_effects(rules: &Ruleset, game: &mut Game, trace: &mut Vec<String>) {
    game.flow.phase = ResolutionPhase::SemanticEffects;
    while let Some(event) = game.flow.pending_events.pop_front() {
        if let GameEvent::ResearchCompleted { key, civic, .. } = &event {
            trace.push(if *civic {
                format!("Completed civic {key}")
            } else {
                format!("Researched {key}")
            });
        }
        dispatch_event(rules, game, event, trace);
    }
}

/// Run one semantic event; combat deaths supply immutable participant facts.
pub(super) fn dispatch_event(
    rules: &Ruleset,
    game: &mut Game,
    event: GameEvent,
    trace: &mut Vec<String>,
) {
    let research_actor = if let GameEvent::ResearchCompleted { actor, key, civic } = &event {
        crate::production::reconcile_unit_availability(rules, game, Some(*actor));
        crate::research::catch_up_minor_research(
            rules,
            game,
            *actor,
            crate::research::ResearchKind::from_civic(*civic),
            key,
        );
        Some(*actor)
    } else {
        None
    };
    crate::congress::on_event(rules, game, &event);
    trace.extend(crate::ordinary_content::on_event(rules, game, &event));
    crate::culture::on_great_people_event(rules, game, &event);
    crate::culture::on_archaeology_event(rules, game, &event);
    crate::geography::on_event(rules, game, &event);
    crate::environment::on_event(rules, game, &event);
    trace.extend(crate::diplomacy::on_game_event(rules, game, &event));
    trace.extend(crate::diplomacy::on_citystate_event(rules, game, &event));
    trace.extend(crate::civilization::traits::on_event(rules, game, event));
    if let Some(actor) = research_actor {
        crate::district_pricing::refresh(rules, game, actor);
    }
}

fn reconcile_entities(rules: &Ruleset, game: &mut Game, trace: &mut Vec<String>) {
    game.flow.phase = ResolutionPhase::EntityReconciliation;
    crate::environment::reconcile_barriers(game);
    trace.extend(crate::diplomacy::advance_levies(rules, game));
    trace.extend(crate::air::reconcile(rules, game));
    trace.extend(crate::city_economy::reconcile(rules, game));
    crate::espionage::reconcile(rules, game);
    crate::tactics::cleanup(game);
    crate::npc::reconcile(game);
    crate::npc::reconcile_captive_escorts(rules, game);
    crate::religion::reconcile(game);
    crate::civilization::complete::reconcile(game);
    crate::culture::reconcile_people(rules, game);
    crate::culture::reconcile_archaeologists(rules, game);
    crate::trade::reconcile(game);
    trace.extend(crate::diplomacy::reconcile_luxury_leases(rules, game));
}

fn settle_effects(rules: &Ruleset, game: &mut Game, trace: &mut Vec<String>) {
    loop {
        settle_semantic_effects(rules, game, trace);
        reconcile_entities(rules, game, trace);
        if game.flow.pending_events.is_empty() {
            break;
        }
    }
}

/// Reconcile and refresh knowledge before evaluating research triggers. Any
/// effects from the refresh or triggers settle before publishing the decision.
pub(super) fn publish_decisions(rules: &Ruleset, game: &mut Game, trace: &mut Vec<String>) {
    publish_decisions_with_passage(rules, game, trace, None);
}

pub(super) fn publish_decisions_with_passage(
    rules: &Ruleset,
    game: &mut Game,
    trace: &mut Vec<String>,
    mut passage: Option<&crate::visibility::PassageSight>,
) {
    settle_effects(rules, game, trace);
    // Each city-state awards its first-meet envoys once. Each successful
    // research trigger consumes one boost for a player and catalog entry.
    loop {
        game.flow.phase = ResolutionPhase::Visibility;
        let first_meets = game.systems.diplomacy.first_meet_envoys.len();
        crate::visibility::refresh_visibility_with_passage(rules, game, passage.take());
        crate::unit_orders::reconcile(rules, game, trace);
        if !game.flow.pending_events.is_empty() {
            settle_effects(rules, game, trace);
            continue;
        }
        // A contact can change suzerainty without queuing another event.
        if game.systems.diplomacy.first_meet_envoys.len() > first_meets {
            continue;
        }

        game.flow.phase = ResolutionPhase::ResearchTriggers;
        let mut changed = false;
        let pass = crate::research_boosts::TriggerPass::new(rules);
        let players: Vec<_> = game.players.ids().collect();
        for owner in players {
            for boost in pass.apply(game, owner) {
                changed = true;
                trace.push(format!("Research boost: {}", boost.key));
            }
        }
        if !game.flow.pending_events.is_empty() {
            settle_effects(rules, game, trace);
        } else if !changed {
            break;
        }
    }
    crate::culture::prune_dominance(game);
    // Resolve all queued recruitments before failing any remaining Great Person quests.
    crate::diplomacy::reconcile_great_person_quests(rules, game);
    if !finish_if_no_surviving_majors(game, trace)
        && let Some(victory) = crate::systems::victory_after_action(game)
    {
        game.world.winner = Some(victory);
        game.phase = Phase::Finished;
    }
    game.flow.phase = ResolutionPhase::Decisions;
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
