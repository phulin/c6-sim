//! Archaeology history and one-time site placement.
use crate::research::{ResearchKey, membership::CivicId};
mod placement;
use super::*;
use crate::engine::GameEvent;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteHistory {
    pub era: Era,
    pub source: SiteHistorySource,
    /// Personal eras in event-role order. Older records retained only a world era.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_era: Option<Era>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_era: Option<Era>,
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
    BarbarianOutpost {
        clearer: PlayerId,
    },
}

impl SiteHistorySource {
    fn kind(self) -> SiteKind {
        match self {
            Self::Battle { kind, .. } => kind,
            Self::TribalVillage { .. } | Self::BarbarianOutpost { .. } => SiteKind::Antiquity,
        }
    }
}

impl From<SiteHistory> for Site {
    fn from(history: SiteHistory) -> Self {
        let (civilizations, provenance) = match history.source {
            SiteHistorySource::Battle {
                kind,
                participants: [actor, target],
            } => (
                vec![actor, target],
                history
                    .actor_era
                    .zip(history.target_era)
                    .map(|(actor_era, target_era)| ArtifactProvenance {
                        artifact_type: match kind {
                            SiteKind::Antiquity => ArtifactType::LandBattle,
                            SiteKind::Shipwreck => ArtifactType::NavalBattle,
                        },
                        actor: ArtifactOrigin {
                            civilization: actor,
                            era: actor_era,
                        },
                        target: Some(ArtifactOrigin {
                            civilization: target,
                            era: target_era,
                        }),
                    }),
            ),
            SiteHistorySource::TribalVillage { collector: actor }
            | SiteHistorySource::BarbarianOutpost { clearer: actor } => (
                vec![actor],
                history.actor_era.map(|era| ArtifactProvenance {
                    artifact_type: match history.source {
                        SiteHistorySource::TribalVillage { .. } => ArtifactType::TribalVillage,
                        _ => ArtifactType::BarbarianOutpost,
                    },
                    actor: ArtifactOrigin {
                        civilization: actor,
                        era,
                    },
                    target: None,
                }),
            ),
        };
        Self {
            kind: history.source.kind(),
            era: provenance.map_or(history.era, ArtifactProvenance::catalog_era),
            civilizations,
            provenance,
        }
    }
}

impl SiteHistory {
    fn stock_site(mut self) -> Site {
        self.actor_era = self.actor_era.map(|era| match self.source {
            // The Tribal Village moment supplies the collector's ID in the era slot.
            SiteHistorySource::TribalVillage { collector } => match collector.0 {
                0 => Era::Ancient,
                1 => Era::Classical,
                2 => Era::Medieval,
                3 => Era::Renaissance,
                _ => Era::Industrial,
            },
            _ => era.min(Era::Industrial),
        });
        self.target_era = self.target_era.map(|era| era.min(Era::Industrial));
        self.into()
    }
}

fn record(
    game: &mut Game,
    plot: PlotId,
    source: SiteHistorySource,
    actor_era: Option<Era>,
    target_era: Option<Era>,
) {
    let state = &mut game.systems.culture;
    if state.generated_site_kinds.contains(&source.kind()) {
        return;
    }
    let candidate = SiteHistory {
        era: game.world.era,
        source,
        actor_era,
        target_era,
    };
    {
        state.stock_site_history.push((plot, candidate));
        return;
    }
}

pub(crate) fn record_tribal_village(game: &mut Game, plot: PlotId, collector: PlayerId) {
    if game.world.era != Era::Ancient {
        return;
    }
    let Some(era) = game.players.get(collector).map(|player| player.era) else {
        return;
    };
    record(
        game,
        plot,
        SiteHistorySource::TribalVillage { collector },
        Some(era),
        None,
    );
}

pub(crate) fn record_outpost(game: &mut Game, plot: PlotId, clearer: PlayerId, era: Era) {
    if game.world.era > Era::Medieval {
        return;
    }
    record(
        game,
        plot,
        SiteHistorySource::BarbarianOutpost { clearer },
        Some(era),
        None,
    );
}

/// Cumulative inner damage in the original result, before applying combat aftermath.
#[derive(Clone, Copy)]
pub(crate) struct CombatResultDamage(i64);

impl CombatResultDamage {
    pub(crate) const ZERO: Self = Self(0);

    pub(crate) fn unit(hp: i32, hit: i32) -> Self {
        Self::inner(100, hp, hit)
    }

    pub(crate) fn inner(max_hp: i32, hp: i32, hit: i32) -> Self {
        Self(i64::from(max_hp) - i64::from(hp) + i64::from(hit))
    }
}

/// Publish the original primary roles and target plot after combat aftermath.
pub(crate) fn record_stock_combat(
    game: &mut Game,
    plot: PlotId,
    participants: [PlayerId; 2],
    damage: [CombatResultDamage; 2],
) {
    if participants[0] == participants[1] {
        return;
    }
    let [actor, target] = participants.map(|participant| game.players.get(participant));
    let (Some(actor), Some(target), Some(tile)) = (actor, target, game.board.get(plot)) else {
        return;
    };
    if actor.kind != PlayerKind::Major {
        return;
    }
    let kind = if crate::query::is_water(tile) && damage.iter().any(|damage| damage.0 >= 100) {
        SiteKind::Shipwreck
    } else {
        SiteKind::Antiquity
    };
    record(
        game,
        plot,
        SiteHistorySource::Battle { kind, participants },
        Some(actor.era),
        Some(target.era),
    );
}

pub(crate) fn on_archaeology_event(rules: &Ruleset, game: &mut Game, event: &GameEvent) {
    match event {
        GameEvent::OutpostCleared {
            actor,
            actor_era: Some(era),
            archaeology_recorded: false,
            plot,
            ..
        } => {
            record_outpost(game, *plot, *actor, *era);
        }
        GameEvent::ResearchCompleted {
            actor,
            key: ResearchKey::Civic(civic),
            civic: true,
        } => {
            // The stock completion hook normally runs synchronously. This event
            // can also be pending in a snapshot made before that hook existed.
            if let Some(kind) = revealed_kind(game, *actor, *civic) {
                materialize(rules, game, kind);
            }
        }

        _ => {}
    }
}

pub(crate) fn on_stock_archaeology_civic_completed(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    civic: CivicId,
) {
    if let Some(kind) = revealed_kind(game, actor, civic)
        && !game.systems.culture.generated_site_kinds.contains(&kind)
        && !pending_completion(game, kind)
    {
        materialize(rules, game, kind);
    }
}

fn revealed_kind(game: &Game, actor: PlayerId, civic: CivicId) -> Option<SiteKind> {
    SiteKind::ALL
        .into_iter()
        .find(|&kind| civic == kind.reveal_civic() && has_reveal(game, actor, kind))
}

fn has_reveal(game: &Game, actor: PlayerId, kind: SiteKind) -> bool {
    game.players
        .get(actor)
        .is_some_and(|player| player.kind == PlayerKind::Major && site_kind_revealed(player, kind))
}

fn pending_completion(game: &Game, kind: SiteKind) -> bool {
    game.flow.pending_events.iter().any(|event| {
        matches!(event, GameEvent::ResearchCompleted { actor, key: ResearchKey::Civic(civic), civic: true }
            if *civic == kind.reveal_civic() && has_reveal(game, *actor, kind))
    })
}

pub(super) fn materialize_at_round(_rules: &Ruleset, _game: &mut Game) {
    {
        return;
    }
}

/// Late starts inherit completed civics. Older snapshots may already contain a
/// completion event, which still settles in its saved order.
pub(crate) fn initialize_stock_archaeology(rules: &Ruleset, game: &mut Game) {
    if !game
        .systems
        .culture
        .generated_site_kinds
        .contains(&SiteKind::Antiquity)
        && !pending_completion(game, SiteKind::Antiquity)
    {
        restore_pending_outposts(game);
    }
    for kind in SiteKind::ALL {
        if !game.systems.culture.generated_site_kinds.contains(&kind)
            && game.players.ids().any(|id| has_reveal(game, id, kind))
            && !pending_completion(game, kind)
        {
            materialize(rules, game, kind);
        }
    }
}

fn restore_pending_outposts(game: &mut Game) {
    // Legacy outpost clears may be saved only in the event queue. Restore those
    // archives before a new synchronous civic grant can overtake them.
    let clears: Vec<_> = game
        .flow
        .pending_events
        .iter_mut()
        .filter_map(|event| {
            if let GameEvent::OutpostCleared {
                actor,
                actor_era: Some(era),
                archaeology_recorded,
                plot,
                ..
            } = event
                && !*archaeology_recorded
            {
                *archaeology_recorded = true;
                Some((*plot, *actor, *era))
            } else {
                None
            }
        })
        .collect();
    for (plot, actor, era) in clears {
        record_outpost(game, plot, actor, era);
    }
}

fn materialize(rules: &Ruleset, game: &mut Game, kind: SiteKind) {
    if game.systems.culture.generated_site_kinds.contains(&kind) {
        return;
    }
    {
        placement::materialize(rules, game, kind);
    }
    let state = &mut game.systems.culture;
    state.generated_site_kinds.insert(kind);
    state
        .site_history
        .retain(|_, history| history.source.kind() != kind);
    state
        .stock_site_history
        .retain(|(_, history)| history.source.kind() != kind);
}

pub(super) fn valid_history(game: &Game) -> bool {
    let state = &game.systems.culture;
    state
        .site_history
        .iter()
        .chain(
            state
                .stock_site_history
                .iter()
                .map(|(plot, history)| (plot, history)),
        )
        .all(|(&plot, history)| {
            game.board.get(plot).is_some()
                && !state.generated_site_kinds.contains(&history.source.kind())
                && match history.source {
                    SiteHistorySource::Battle {
                        participants: [a, b],
                        ..
                    } => {
                        a != b
                            && game.players.contains(a)
                            && game.players.contains(b)
                            && history.actor_era.is_some() == history.target_era.is_some()
                    }
                    SiteHistorySource::BarbarianOutpost { clearer } => {
                        history.actor_era.is_some()
                            && history.target_era.is_none()
                            && game.players.contains(clearer)
                    }
                    SiteHistorySource::TribalVillage { collector } => {
                        history.target_era.is_none()
                            && game
                                .players
                                .get(collector)
                                .is_some_and(|player| player.kind == PlayerKind::Major)
                    }
                }
        })
}
