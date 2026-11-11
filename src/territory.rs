//! Pure diplomatic territory queries for upgrades and ordinary recovery.
//!
//! These classifications are deliberately distinct from ownership, movement
//! access, city-state ability sharing, and airbase control.
use crate::{
    ids::PlayerId,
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
    let actor = view.player_id;
    let Some(peer) = owner.filter(|&peer| peer != actor) else {
        return classify(actor, owner, false, false, false);
    };
    let public = view.known_players.get(&peer);
    let at_war = public.is_some_and(|p| p.at_war);
    let alive = public.is_some_and(|p| p.alive) && view.player.alive;
    let diplomacy = view.domains.diplomacy.as_ref();
    let allied = alive
        && diplomacy.is_some_and(|d| {
            d.alliances
                .values()
                .any(|a| a.partner(actor) == Some(peer) && a.until > view.turn)
        });
    let suzerain = alive
        && public.is_some_and(|p| p.kind == PlayerKind::CityState)
        && diplomacy.is_some_and(|d| {
            d.governors_citystates
                .city_states
                .iter()
                .any(|cs| cs.player == peer && cs.known_suzerain == Some(actor))
        });
    classify(actor, owner, at_war, allied, suzerain)
}

/// Public approximate ordinary healing profile: friendly urban sites heal 20,
/// other friendly land 15, unowned land 10, foreign rival/war land 5.
/// Urban means a City Center or a completed district, never an unfinished site.
pub fn healing_base(game: &Game, actor: PlayerId, plot: crate::ids::PlotId) -> i32 {
    let tile = game.board.get(plot);
    let relation = from_game(game, actor, tile.and_then(|tile| tile.owner));
    let urban = tile.is_some_and(|tile| {
        tile.city.is_some()
            || tile
                .district
                .and_then(|id| game.districts.get(id))
                .is_some_and(|district| {
                    district.construction == crate::production::ConstructionStatus::Complete
                })
    });
    match relation {
        Territory::Home | Territory::Friendly if urban => 20,
        Territory::Home | Territory::Friendly => 15,
        Territory::Neutral => 10,
        Territory::Rival | Territory::Hostile => 5,
    }
}
