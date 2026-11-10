//! Semantic effects emitted once by authoritative transitions and resolved in a fixed order.
use crate::{
    ids::*,
    model::{Era, Game, Production},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProductionSource {
    Production,
    Purchase,
    Grant,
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
        actor: PlayerId,
        city: CityId,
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
        victim_owner: PlayerId,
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
        plot: PlotId,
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

pub(super) fn resolve_events(rules: &Ruleset, game: &mut Game, trace: &mut Vec<String>) {
    game.flow.phase = ResolutionPhase::SemanticEffects;
    while let Some(event) = game.flow.pending_events.pop_front() {
        trace.extend(crate::ordinary_content::on_event(rules, game, &event));
        crate::culture::on_great_people_event(rules, game, &event);
        crate::geography::on_event(rules, game, &event);
        crate::environment::on_event(rules, game, &event);
        trace.extend(crate::diplomacy::on_game_event(rules, game, &event));
        trace.extend(crate::diplomacy::on_citystate_event(rules, game, &event));
        trace.extend(crate::civilization::traits::on_event(rules, game, event));
    }
}

/// Reconcile deterministic consequences before publishing the next decision.
/// Queued semantic events and research completion may generate further effects.
pub(super) fn resolve_transition(rules: &Ruleset, game: &mut Game, trace: &mut Vec<String>) {
    resolve_events(rules, game, trace);
    game.flow.phase = ResolutionPhase::EntityReconciliation;
    crate::environment::reconcile_barriers(game);
    trace.extend(crate::diplomacy::advance_levies(rules, game));
    trace.extend(crate::air::reconcile(rules, game));
    trace.extend(crate::city_economy::reconcile(rules, game));
    crate::espionage::reconcile(rules, game);
    crate::tactics::cleanup(game);
    crate::religion::reconcile(game);
    crate::civilization::complete::reconcile(game);
    crate::culture::reconcile_people(game);
    crate::trade::reconcile(game);
    game.flow.phase = ResolutionPhase::Visibility;
    crate::visibility::refresh_visibility(rules, game);
    // Boost chains are bounded by the finite one-time research catalog.
    for _ in 0..rules.technologies.len() + rules.civics.len() + 1 {
        game.flow.phase = ResolutionPhase::ResearchTriggers;
        let mut changed = false;
        let players: Vec<_> = game.players.ids().collect();
        for owner in players {
            for boost in crate::research_boosts::apply(rules, game, owner) {
                changed = true;
                crate::environment::research_boosted(game, owner, &boost.key, boost.civic);
                trace.push(format!("Research boost: {}", boost.key));
                super::turn::finish_boosted_research(
                    rules,
                    game,
                    owner,
                    &boost.key,
                    boost.civic,
                    trace,
                );
            }
        }
        if !changed && game.flow.pending_events.is_empty() {
            break;
        }
        resolve_events(rules, game, trace);
        game.flow.phase = ResolutionPhase::Visibility;
        crate::visibility::refresh_visibility(rules, game);
    }
    game.flow.phase = ResolutionPhase::Decisions;
}
