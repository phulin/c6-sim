use super::*;
/// Snapshot-based population pressure within nine hexes. Approximate rules:
/// distance weighted population, own city doubled, pressure delta capped at 20.
/// Ages, religion and amenities use the simulator's reduced model, not native rules.
pub fn loyalty_change(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if game
        .players
        .get(c.owner)
        .is_some_and(|p| p.kind == PlayerKind::CityState)
    {
        return 0;
    }
    let pressures = citizen_pressure(game, city);
    let own = pressures.get(&c.owner).copied().unwrap_or(0);
    let foreign = pressures
        .iter()
        .filter(|(p, _)| **p != c.owner)
        .map(|(_, n)| *n)
        .max()
        .unwrap_or(0);
    let pressure = if own + foreign == 0 {
        0
    } else {
        ((own - foreign) * 20 / (own + foreign)).clamp(-20, 20) as i32
    };
    let governor = game
        .players
        .get(c.owner)
        .is_some_and(|p| p.governors.iter().any(|g| g.city == Some(city)));
    let garrison = game.units.iter().any(|(_, u)| {
        u.owner == c.owner
            && u.plot == c.plot
            && !matches!(
                u.kind.as_str(),
                "builder" | "settler" | "trader" | "missionary" | "apostle"
            )
    });
    let occupied = if c.occupied && !garrison { -5 } else { 0 };
    let mut change = pressure + if governor { 8 } else { 0 } + occupied;
    if garrison
        && game
            .players
            .get(c.owner)
            .is_some_and(|p| p.policies.contains("limitanei"))
    {
        change += 2;
    }
    if game
        .players
        .get(c.owner)
        .is_some_and(|p| p.capital == Some(city))
    {
        change += 1;
    }
    change += c.amenities_bonus.clamp(-3, 3) * 2;
    for (governor_owner, p) in game.players.iter() {
        for g in &p.governors {
            if g.established_turn > game.turn {
                continue;
            }
            let Some(other) = g.city.and_then(|id| game.cities.get(id)) else {
                continue;
            };
            if !game
                .board
                .distance(c.plot, other.plot)
                .is_some_and(|d| d <= 9)
            {
                continue;
            }
            if g.kind == "amani" && g.promotions.contains("emissary") && governor_owner != c.owner {
                change -= 2;
            }
            if g.kind == "victor"
                && g.promotions.contains("garrison_commander")
                && governor_owner == c.owner
                && g.city != Some(city)
            {
                change += 4;
            }
        }
    }
    change
}
pub fn citizen_pressure(game: &Game, city: CityId) -> BTreeMap<PlayerId, i64> {
    let Some(c) = game.cities.get(city) else {
        return BTreeMap::new();
    };
    let mut pressure = BTreeMap::new();
    for (id, source) in game.cities.iter() {
        if game
            .players
            .get(source.owner)
            .is_some_and(|p| matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities))
        {
            continue;
        }
        if let Some(distance) = game.board.distance(c.plot, source.plot)
            && distance < 10
        {
            let value = i64::from(source.population)
                * i64::from(10 - distance)
                * if id == city { 2 } else { 1 };
            *pressure.entry(source.owner).or_default() += value;
        }
    }
    pressure
}
pub(super) fn advance_loyalty(_rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let mut events = vec![];
    let changes: Vec<_> = game
        .cities
        .iter()
        .map(|(id, c)| {
            (
                id,
                c.owner,
                loyalty_change(game, id)
                    + crate::civilization::traits::city_loyalty(_rules, game, id),
            )
        })
        .collect();
    for (id, owner, delta) in changes {
        let kind = game.players.get(owner).map(|p| p.kind);
        if !matches!(kind, Some(PlayerKind::Major | PlayerKind::FreeCities)) {
            continue;
        }
        let city = game.cities.get_mut(id).unwrap();
        city.loyalty = city.loyalty.saturating_add(delta).clamp(0, 100);
        if city.loyalty > 0 {
            continue;
        }
        if kind == Some(PlayerKind::FreeCities) {
            let candidate = citizen_pressure(game, id)
                .into_iter()
                .filter(|(p, _)| {
                    game.players
                        .get(*p)
                        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
                })
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                .map(|(p, _)| p);
            if let Some(candidate) = candidate {
                game.systems
                    .diplomacy
                    .defections
                    .entry(id)
                    .or_insert(candidate);
            }
            continue;
        }
        let existing_free = game
            .players
            .iter()
            .find(|(_, p)| p.kind == PlayerKind::FreeCities)
            .map(|(id, _)| id);
        let free = existing_free.unwrap_or_else(|| {
            game.players.insert(Player {
                name: "Free Cities".into(),
                kind: PlayerKind::FreeCities,
                alive: true,
                ..Player::default()
            })
        });
        if crate::engine::transfer_city(game, id, free).is_ok() {
            let city = game.cities.get_mut(id).unwrap();
            city.loyalty = 50;
            city.occupied = false;
            if let Some(p) = game.players.get_mut(owner)
                && p.cities.is_empty()
                && p.units.is_empty()
            {
                p.alive = false;
            }
            events.push(format!("City {} rebelled and became a Free City", id.0));
        }
    }
    // Laying on of Hands heals friendly units in the governor's city territory.
    let healing: Vec<_> = game
        .cities
        .iter()
        .filter(|(id, _)| {
            governor_has(
                game,
                *id,
                GovernorKind::Moksha,
                Some(Promotion::LayingOnOfHands),
            )
        })
        .map(|(_, c)| (c.owner, c.territory.clone()))
        .collect();
    for (_, u) in game.units.iter_mut() {
        if healing
            .iter()
            .any(|(owner, plots)| *owner == u.owner && plots.contains(&u.plot))
        {
            u.hp = 100;
        }
    }
    events
}
