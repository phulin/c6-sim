use super::*;
/// All satisfied conditions in deterministic player/condition order, independent of activation.
pub fn victories(rules: &Ruleset, game: &Game) -> Vec<Victory> {
    evaluate_victories(rules, game, None)
}

/// Diplomatic Victory is adjudicated only for the player whose activation is starting.
pub(crate) fn victories_at_activation(
    rules: &Ruleset,
    game: &Game,
    next: PlayerId,
) -> Vec<Victory> {
    evaluate_victories(rules, game, Some(next))
}

fn evaluate_victories(rules: &Ruleset, game: &Game, activating: Option<PlayerId>) -> Vec<Victory> {
    let enabled = |kind| game.world.victory_conditions.is_enabled(kind);
    let expedition_destination = crate::space_race::expedition_destination(game);
    let majors: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
        .collect();
    let competing = majors.len() >= 2;
    let domination_owner = if competing && enabled(VictoryKind::Domination) {
        let mut holders = majors
            .iter()
            .filter(|(_, p)| p.alive || p.capital_identity.is_some())
            .map(|(_, p)| {
                p.capital_identity
                    .and_then(|identity| game.cities.get(identity.domination_city))
                    .map(|city| city.owner)
            });
        holders
            .next()
            .flatten()
            .filter(|&owner| holders.all(|holder| holder == Some(owner)))
    } else {
        None
    };
    let mut result = vec![];
    for &(id, p) in &majors {
        if !p.alive {
            continue;
        }
        let mut won = Vec::new();
        if domination_owner == Some(id) {
            won.push(VictoryKind::Domination);
        }
        if enabled(VictoryKind::Science) && p.space_race.has_arrived_at(expedition_destination) {
            won.push(VictoryKind::Science);
        }
        if enabled(VictoryKind::Culture)
            && competing
            && crate::culture::has_culture_victory(game, id)
        {
            won.push(VictoryKind::Culture);
        }
        if enabled(VictoryKind::Religion)
            && let Some(religion) = p.religion
            && competing
            && majors.iter().filter(|(_, q)| q.alive).all(|(other, _)| {
                let cities: Vec<_> = game
                    .cities
                    .iter()
                    .filter(|(_, c)| c.owner == *other)
                    .map(|(_, c)| c)
                    .collect();
                !cities.is_empty()
                    && cities
                        .iter()
                        .filter(|c| {
                            c.religion_followers.get(&religion).copied().unwrap_or(0)
                                > c.population / 2
                        })
                        .count()
                        > cities.len() / 2
            })
        {
            won.push(VictoryKind::Religion);
        }
        if enabled(VictoryKind::Diplomacy)
            && p.diplomatic_victory_points >= 20
            && activating.is_none_or(|next| next == id)
        {
            won.push(VictoryKind::Diplomacy);
        }
        for kind in won {
            result.push(Victory {
                player: id,
                kind,
                turn: game.turn,
            });
        }
    }
    if enabled(VictoryKind::Score)
        && result.is_empty()
        && game.world.turn_limit_reached(game.turn)
        && let Some((id, _)) = majors
            .iter()
            .filter_map(|(id, _)| score_breakdown(rules, game, *id).map(|score| (*id, score)))
            .max_by_key(|(id, score)| (score.ranking_key(), std::cmp::Reverse(*id)))
    {
        result.push(Victory {
            player: id,
            kind: VictoryKind::Score,
            turn: game.turn,
        });
    }
    result
}
