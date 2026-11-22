//! Pure diplomatic territory queries for upgrades and ordinary recovery.
//!
//! These classifications are deliberately distinct from ownership, movement
//! access, city-state ability sharing, and airbase control.
use crate::{
    ids::{PlayerId, PlotId},
    model::{Game, PlayerKind},
    visibility::Observation,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Territory {
    Home,
    Friendly,
    Neutral,
    Rival,
    Hostile,
}
impl Territory {
    pub fn is_friendly(self) -> bool {
        matches!(self, Self::Home | Self::Friendly)
    }
}

/// War wins over conflicting alliance/suzerainty facts. Home ownership wins
/// before diplomatic checks; malformed self-war does not change home territory.
pub fn classify(
    actor: PlayerId,
    owner: Option<PlayerId>,
    at_war: bool,
    allied: bool,
    suzerain: bool,
) -> Territory {
    match owner {
        Some(owner) if owner == actor => Territory::Home,
        Some(_) if at_war => Territory::Hostile,
        Some(_) if allied || suzerain => Territory::Friendly,
        Some(_) => Territory::Rival,
        None => Territory::Neutral,
    }
}

pub fn from_game(game: &Game, actor: PlayerId, owner: Option<PlayerId>) -> Territory {
    let Some(peer) = owner.filter(|&peer| peer != actor) else {
        return classify(actor, owner, false, false, false);
    };
    classify(
        actor,
        owner,
        crate::query::at_war(game, actor, peer),
        crate::diplomacy::alliance(game, actor, peer).is_some(),
        game.players
            .get(peer)
            .is_some_and(|p| p.kind == PlayerKind::CityState)
            && crate::diplomacy::suzerain(game, peer) == Some(actor),
    )
}

/// Uses only current public peer facts and the observer's own diplomacy view.
/// Missing diplomacy domains grant no foreign friendly capability.
pub fn from_observation(view: &Observation, owner: Option<PlayerId>) -> Territory {
    let diplomacy = view.domains.diplomacy.as_ref();
    let actor = view.player_id;
    from_disclosure(
        actor,
        owner,
        |peer| {
            let public = view.known_players.get(&peer)?;
            Some((
                public.kind,
                public.alive && view.player.alive,
                public.at_war,
            ))
        },
        |peer| {
            diplomacy.is_some_and(|d| {
                d.alliances
                    .values()
                    .any(|a| a.partner(actor) == Some(peer) && a.until > view.turn)
            })
        },
        |peer| {
            diplomacy.is_some_and(|d| {
                d.governors_citystates
                    .city_states
                    .iter()
                    .any(|cs| cs.player == peer && cs.known_suzerain == Some(actor))
            })
        },
    )
}

/// Project territory at a visible plot from its remembered border and disclosed relationships.
pub(crate) fn from_visible_border(
    game: &Game,
    actor: PlayerId,
    player: &crate::model::Player,
    owner: Option<PlayerId>,
) -> Territory {
    let diplomacy = &game.systems.diplomacy;
    from_disclosure(
        actor,
        owner,
        |peer| {
            // A visible border discloses its current contact even before a formal meeting.
            let public = game.players.get(peer)?;
            Some((
                public.kind,
                public.alive && player.alive,
                crate::query::at_war(game, actor, peer),
            ))
        },
        |peer| {
            diplomacy
                .alliances
                .values()
                .any(|a| a.partner(actor) == Some(peer) && a.until > game.turn)
        },
        |peer| {
            player.met.contains(&peer)
                && diplomacy.city_states.contains_key(&peer)
                && crate::diplomacy::suzerain(game, peer) == Some(actor)
        },
    )
}

fn from_disclosure(
    actor: PlayerId,
    owner: Option<PlayerId>,
    contact: impl FnOnce(PlayerId) -> Option<(PlayerKind, bool, bool)>,
    allied: impl FnOnce(PlayerId) -> bool,
    suzerain: impl FnOnce(PlayerId) -> bool,
) -> Territory {
    let Some(peer) = owner.filter(|&peer| peer != actor) else {
        return classify(actor, owner, false, false, false);
    };
    let Some((kind, both_alive, at_war)) = contact(peer) else {
        return Territory::Rival;
    };
    let friendly = both_alive
        && !at_war
        && (allied(peer) || (kind == PlayerKind::CityState && suzerain(peer)));
    classify(actor, owner, at_war, friendly, false)
}

/// Ordinary land healing before bonuses and restrictions.
pub fn healing_base(game: &Game, actor: PlayerId, plot: PlotId) -> i32 {
    let tile = game.board.get(plot);
    let relation = from_game(game, actor, tile.and_then(|tile| tile.owner));
    land_healing_base(relation, tile.is_some_and(|tile| tile.city.is_some()))
}

pub(crate) fn land_healing_base(relation: Territory, city_center: bool) -> i32 {
    match relation {
        Territory::Home | Territory::Friendly if city_center => 20,
        Territory::Home | Territory::Friendly => 15,
        Territory::Neutral => 10,
        Territory::Rival | Territory::Hostile => 5,
    }
}
