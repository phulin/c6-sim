use super::*;
/// All satisfied conditions in deterministic player/condition order.
/// Original capital ownership survives conquest through City.capital/founder.
pub fn victories(game: &Game) -> Vec<Victory> {
    let majors: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
        .collect();
    let competing = majors.len() >= 2;
    let mut result = vec![];
    for &(id, p) in &majors {
        if !p.alive {
            continue;
        }
        let mut won = Vec::new();
        let original_capitals: Vec<_> = majors
            .iter()
            .filter_map(|(founder, _)| {
                game.cities
                    .iter()
                    .filter(|(_, c)| c.capital && c.founder == *founder)
                    .min_by_key(|(city, c)| (c.founded_turn, *city))
            })
            .collect();
        if competing
            && original_capitals.len() == majors.len()
            && original_capitals.iter().all(|(_, c)| c.owner == id)
        {
            won.push(VictoryKind::Domination);
        }
        if game
            .systems
            .players
            .get(&id)
            .is_some_and(|s| s.expedition_distance >= 50)
        {
            won.push(VictoryKind::Science);
        }
        if competing
            && p.visiting_tourists > 0
            && majors
                .iter()
                .all(|(other, q)| *other == id || p.visiting_tourists > q.domestic_tourists)
        {
            won.push(VictoryKind::Culture);
        }
        if let Some(religion) = p.religion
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
        if p.diplomatic_victory_points >= 20 {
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
    if result.is_empty() && game.turn >= game.world.turn_limit {
        let score = |id: PlayerId, p: &Player| {
            let population = game
                .cities
                .iter()
                .filter(|(_, c)| c.owner == id)
                .map(|(_, c)| c.population)
                .sum::<u32>();
            p.cities.len() as u64 * 10
                + population as u64
                + p.technologies.len() as u64 * 2
                + p.civics.len() as u64 * 2
                + p.era_score.max(0) as u64
        };
        if let Some((id, _)) = majors
            .iter()
            .filter(|(_, p)| p.alive)
            .max_by(|(a, p), (b, q)| score(*a, p).cmp(&score(*b, q)).then_with(|| b.cmp(a)))
        {
            result.push(Victory {
                player: *id,
                kind: VictoryKind::Score,
                turn: game.turn,
            });
        }
    }
    result
}
