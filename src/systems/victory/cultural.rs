use super::{MajorTeam, living_major_teams};
use crate::{
    culture::TouristSettlement,
    ids::PlayerId,
    model::{Game, VictoryKind},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct CultureComparison {
    pub(super) team: MajorTeam,
    pub(super) member: PlayerId,
    pub(super) rival: PlayerId,
    pub(super) satisfied: bool,
}

pub(super) fn enabled(game: &Game) -> bool {
    game.world
        .victory_conditions
        .is_enabled(VictoryKind::Culture)
}

impl CultureComparison {
    pub(super) fn new(
        team: MajorTeam,
        member: PlayerId,
        rival: PlayerId,
        tourists: &TouristSettlement<'_>,
    ) -> Self {
        Self {
            team,
            member,
            rival,
            satisfied: tourists.visiting_exceeds_domestic(member, rival),
        }
    }
}

pub(super) fn eligible_representatives(
    game: &Game,
    tourists: &TouristSettlement<'_>,
) -> BTreeSet<PlayerId> {
    let teams = living_major_teams(game);
    if teams.len() < 2 {
        return BTreeSet::new();
    }
    teams
        .into_iter()
        .filter_map(|(team, representative)| {
            game.players
                .iter()
                .filter(|&(id, player)| player.alive && MajorTeam::of(id, player) == team)
                .any(|(member, _)| tourists.has_culture_victory(game, member))
                .then_some(representative)
        })
        .collect()
}
