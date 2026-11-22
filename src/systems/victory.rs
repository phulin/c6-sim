use super::*;

pub(crate) const DIPLOMATIC_VICTORY_POINT_GOAL: u32 = 20;

pub(crate) fn is_domination_claimant(player: &Player) -> bool {
    player.kind == PlayerKind::Major && (player.alive || player.capital_identity.is_some())
}

pub(crate) fn domination_capital_holder(game: &Game, claimant: &Player) -> Option<PlayerId> {
    claimant
        .capital_identity
        .and_then(|identity| game.cities.get(identity.domination_city))
        .map(|city| city.owner)
}

/// All satisfied conditions in deterministic player/condition order, independent of activation.
pub fn victories(rules: &Ruleset, game: &Game) -> Vec<Victory> {
    evaluate_victories(rules, game, VictoryCheck::All)
}

/// Diplomatic Victory is adjudicated only for the player whose activation is starting.
pub(crate) fn victories_at_activation(
    rules: &Ruleset,
    game: &Game,
    next: PlayerId,
) -> Vec<Victory> {
    evaluate_victories(rules, game, VictoryCheck::Activation(next))
}

pub(crate) fn victory_after_action(rules: &Ruleset, game: &Game) -> Option<Victory> {
    evaluate_victories(rules, game, VictoryCheck::Action)
        .into_iter()
        .next()
}

enum VictoryCheck {
    All,
    Activation(PlayerId),
    Action,
}

fn evaluate_victories(rules: &Ruleset, game: &Game, check: VictoryCheck) -> Vec<Victory> {
    let enabled = |kind| {
        (!matches!(check, VictoryCheck::Action)
            || matches!(kind, VictoryKind::Domination | VictoryKind::Religion))
            && game.world.victory_conditions.is_enabled(kind)
    };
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
            .filter(|(_, p)| is_domination_claimant(p))
            .map(|(_, p)| domination_capital_holder(game, p));
        holders
            .next()
            .flatten()
            .filter(|&owner| holders.all(|holder| holder == Some(owner)))
    } else {
        None
    };
    let prevailing_religion = if competing
        && enabled(VictoryKind::Religion)
        && majors.iter().any(|(_, p)| p.alive && p.religion.is_some())
    {
        let mut faiths = majors
            .iter()
            .filter(|(_, p)| p.alive)
            .map(|(id, _)| crate::religion::empire_majority(game, *id));
        faiths
            .next()
            .flatten()
            .filter(|&faith| faiths.all(|other| other == Some(faith)))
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
        if p.religion.is_some() && p.religion == prevailing_religion {
            won.push(VictoryKind::Religion);
        }
        if enabled(VictoryKind::Diplomacy)
            && p.diplomatic_victory_points >= DIPLOMATIC_VICTORY_POINT_GOAL
            && !matches!(check, VictoryCheck::Activation(next) if next != id)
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
        && let Some((id, _)) = scoring_breakdowns(rules, game, majors.iter().map(|(id, _)| *id))
            .into_iter()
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
