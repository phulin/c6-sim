//! Deterministic Archaeology from ordinary match history and a low-history fallback.
use super::*;
use crate::engine::GameEvent;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteHistory {
    pub era: Era,
    pub source: SiteHistorySource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SiteHistorySource {
    Battle {
        kind: SiteKind,
        participants: [PlayerId; 2],
    },
    TribalVillage {
        collector: PlayerId,
    },
}

impl SiteHistorySource {
    fn kind(self) -> SiteKind {
        match self {
            Self::Battle { kind, .. } => kind,
            Self::TribalVillage { .. } => SiteKind::Antiquity,
        }
    }
}

impl From<SiteHistory> for Site {
    fn from(history: SiteHistory) -> Self {
        Self {
            kind: history.source.kind(),
            era: history.era,
            civilizations: match history.source {
                SiteHistorySource::Battle { participants, .. } => participants.into(),
                SiteHistorySource::TribalVillage { collector } => vec![collector],
            },
        }
    }
}

fn record(game: &mut Game, plot: PlotId, source: SiteHistorySource) {
    let state = &mut game.systems.culture;
    if state.generated_site_kinds.contains(&source.kind())
        || state.sites.contains_key(&plot)
        || state.exhausted_sites.contains(&plot)
    {
        return;
    }
    let candidate = SiteHistory {
        era: game.world.era,
        source,
    };
    let recorded = state.site_history.entry(plot).or_insert(candidate);
    // Keep the first event of each source. A collected village has a specific origin.
    if matches!(source, SiteHistorySource::TribalVillage { .. })
        && matches!(recorded.source, SiteHistorySource::Battle { .. })
    {
        *recorded = candidate;
    }
}

pub(crate) fn record_tribal_village(game: &mut Game, plot: PlotId, collector: PlayerId) {
    record(game, plot, SiteHistorySource::TribalVillage { collector });
}

fn record_battle(
    rules: &Ruleset,
    game: &mut Game,
    plot: PlotId,
    actor: PlayerId,
    victim: PlayerId,
    victim_kind: &str,
) {
    let Some(kind) = game.board.get(plot).and_then(site_kind_for_plot) else {
        return;
    };
    let Some(unit) = rules.units.get(victim_kind) else {
        return;
    };
    if actor == victim
        || matches!(
            unit.class,
            UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
        )
        || (unit.melee <= 0 && unit.ranged <= 0 && unit.bombard <= 0)
        || (kind == SiteKind::Shipwreck && unit.domain != Domain::Sea)
    {
        return;
    }
    let mut participants = [actor, victim];
    participants.sort_unstable();
    record(game, plot, SiteHistorySource::Battle { kind, participants });
}

pub(crate) fn on_archaeology_event(rules: &Ruleset, game: &mut Game, event: &GameEvent) {
    match event {
        // The ordinary military defeat resolver emits this after removing the casualty.
        GameEvent::UnitKilled {
            actor,
            victim_owner,
            victim_kind,
            plot,
            ..
        } => {
            record_battle(rules, game, *plot, *actor, *victim_owner, victim_kind);
        }
        GameEvent::ResearchCompleted {
            actor,
            key,
            civic: true,
        } => {
            for kind in SiteKind::ALL {
                if key == kind.reveal_civic() && has_reveal(game, *actor, kind) {
                    materialize(game, kind);
                }
            }
        }
        // Late starts begin with completed civics and no completion events.
        GameEvent::TurnStarted { actor } => {
            for kind in SiteKind::ALL {
                if has_reveal(game, *actor, kind) {
                    materialize(game, kind);
                }
            }
        }
        _ => {}
    }
}

fn has_reveal(game: &Game, actor: PlayerId, kind: SiteKind) -> bool {
    game.players
        .get(actor)
        .is_some_and(|player| player.kind == PlayerKind::Major && site_kind_revealed(player, kind))
}

pub(super) fn materialize_at_round(game: &mut Game) {
    for kind in SiteKind::ALL {
        if !game.systems.culture.generated_site_kinds.contains(&kind)
            && game.players.ids().any(|id| has_reveal(game, id, kind))
        {
            materialize(game, kind);
        }
    }
}

fn materialize(game: &mut Game, kind: SiteKind) {
    if game.systems.culture.generated_site_kinds.contains(&kind) {
        return;
    }
    let seed = game.map_seed.unwrap_or(game.seed);
    let mut historic: Vec<_> = game
        .systems
        .culture
        .site_history
        .iter()
        .filter(|&(plot, history)| history.source.kind() == kind && available(game, *plot, kind))
        .map(|(&plot, &history)| (plot, history))
        .collect();
    // Rank historic plots by a stable, seed-dependent order to spread them across the map.
    historic.sort_unstable_by_key(|&(plot, _)| crate::rng::mix_u64(seed ^ u64::from(plot.0)));
    const FALLBACK_SPACING: u32 = 37;
    let fallback: Vec<_> = game
        .board
        .ids()
        .filter(|&plot| plot.0 % FALLBACK_SPACING == 11 && available(game, plot, kind))
        .collect();
    // The previous simulator density sets the budget. A small map with history
    // still gets a site if its spacing supplies zero fallback locations.
    let budget = fallback.len().max(usize::from(!historic.is_empty()));
    let historic_count = historic.len().min(budget);
    let origins: Vec<_> = game
        .players
        .iter()
        .filter(|(_, player)| player.kind == PlayerKind::Major)
        .map(|(id, _)| id)
        .collect();
    let era = game.world.start_era.era();
    let state = &mut game.systems.culture;
    state.sites.extend(
        historic
            .into_iter()
            .take(historic_count)
            .map(|(plot, history)| (plot, history.into())),
    );
    // Synthetic sites use the starting era and rotate through major-player origins.
    let mut remaining = budget - historic_count;
    for plot in fallback {
        if remaining == 0 || origins.is_empty() {
            break;
        }
        if let std::collections::btree_map::Entry::Vacant(slot) = state.sites.entry(plot) {
            let origin = origins[(plot.0 / FALLBACK_SPACING) as usize % origins.len()];
            slot.insert(Site {
                kind,
                era,
                civilizations: vec![origin],
            });
            remaining -= 1;
        }
    }
    state.generated_site_kinds.insert(kind);
    state
        .site_history
        .retain(|_, history| history.source.kind() != kind);
}

fn available(game: &Game, plot: PlotId, kind: SiteKind) -> bool {
    game.board.get(plot).is_some_and(|tile| {
        site_kind_for_plot(tile) == Some(kind)
            && tile.city.is_none()
            && tile.district.is_none()
            && tile.improvement.is_none()
            && tile.wonder.is_none()
    }) && !game.systems.culture.sites.contains_key(&plot)
        && !game.systems.culture.exhausted_sites.contains(&plot)
        && !game.world.camps.contains_key(&plot)
        && !game.systems.npc.villages.contains(&plot)
        && game
            .systems
            .environment
            .hazards
            .get(&plot)
            .is_none_or(|h| !h.submerged)
        && crate::geography::passable(game, plot)
}

pub(super) fn valid_history(game: &Game) -> bool {
    let state = &game.systems.culture;
    state.site_history.iter().all(|(&plot, history)| {
        game.board.get(plot).is_some()
            && !state.generated_site_kinds.contains(&history.source.kind())
            && match history.source {
                SiteHistorySource::Battle {
                    participants: [a, b],
                    ..
                } => a < b && game.players.contains(a) && game.players.contains(b),
                SiteHistorySource::TribalVillage { collector } => game
                    .players
                    .get(collector)
                    .is_some_and(|player| player.kind == PlayerKind::Major),
            }
    })
}
