use super::*;
/// Public-rule components. Values are integer loyalty points per round.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoyaltyBreakdown {
    pub population: i32,
    pub governor: i32,
    pub happiness: i32,
    pub occupation: i32,
    pub monument: i32,
    pub religion: i32,
    pub policy: i32,
    pub governor_auras: i32,
    pub city_state: i32,
}
impl LoyaltyBreakdown {
    pub fn total(&self) -> i32 {
        self.population
            + self.governor
            + self.happiness
            + self.occupation
            + self.monument
            + self.religion
            + self.policy
            + self.governor_auras
            + self.city_state
    }
}
pub fn loyalty_change(game: &Game, city: CityId) -> i32 {
    loyalty_breakdown(game, city).total()
}
pub fn loyalty_breakdown(game: &Game, city: CityId) -> LoyaltyBreakdown {
    loyalty_breakdown_inner(None, game, city)
}

pub fn loyalty_breakdown_with_rules(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> LoyaltyBreakdown {
    loyalty_breakdown_inner(Some(rules), game, city)
}

fn loyalty_breakdown_inner(rules: Option<&Ruleset>, game: &Game, city: CityId) -> LoyaltyBreakdown {
    let Some(c) = game.cities.get(city) else {
        return LoyaltyBreakdown::default();
    };
    let Some(p) = game.players.get(c.owner) else {
        return LoyaltyBreakdown::default();
    };
    let pressures = citizen_pressure(game, city);
    let own = pressures.get(&c.owner).copied().unwrap_or(0);
    let foreign = pressures
        .iter()
        .filter(|(p, _)| **p != c.owner)
        .map(|(_, n)| *n)
        .sum::<i64>();
    // Pressure is stored in twentieths of a citizen; +0.5 denominator is ten.
    let population = (10 * (own - foreign) / (own.min(foreign) + 10)).clamp(-20, 20) as i32;
    let governor = p.governors.iter().find(|g| g.city == Some(city));
    let garrison = rules.map_or_else(
        || {
            game.units.iter().any(|(_, u)| {
                u.owner == c.owner
                    && u.plot == c.plot
                    && !matches!(
                        u.kind.as_str(),
                        "builder"
                            | "settler"
                            | "trader"
                            | "missionary"
                            | "apostle"
                            | "guru"
                            | "inquisitor"
                            | "spy"
                            | "rock_band"
                            | "naturalist"
                            | "archaeologist"
                    )
            })
        },
        |rules| {
            crate::ordinary_content::city_condition(
                rules,
                game,
                city,
                crate::ordinary_content::CityCondition::Garrison,
            )
        },
    );
    let mut out = LoyaltyBreakdown {
        population,
        governor: if governor.is_some() { 8 } else { 0 },
        happiness: match c.amenities_bonus {
            i32::MIN..=-3 => -6,
            -2..=-1 => -3,
            3..=4 => 3,
            5..=i32::MAX => 6,
            _ => 0,
        },
        occupation: if c.occupied && !garrison { -5 } else { 0 },
        monument: i32::from(c.districts.iter().any(|&id| {
            game.districts
                .get(id)
                .is_some_and(|d| !d.pillaged && d.buildings.contains("monument"))
        })),
        religion: p
            .religion
            .map_or(0, |r| match crate::religion::majority(c) {
                Some(m) if m == r => 3,
                Some(_) => -3,
                None => 0,
            }),
        city_state: if p.kind == PlayerKind::CityState {
            20
        } else {
            0
        },
        ..LoyaltyBreakdown::default()
    };
    use crate::ordinary_content::{CityCondition, PolicyEffect};
    out.policy = crate::ordinary_content::active_policy_effects(game, c.owner)
        .map(|effect| match effect {
            PolicyEffect::Loyalty(CityCondition::All, amount) => amount,
            PolicyEffect::Loyalty(CityCondition::Garrison, amount) if garrison => amount,
            PolicyEffect::Loyalty(CityCondition::Governor, amount) if governor.is_some() => amount,
            PolicyEffect::Loyalty(CityCondition::PopulationAtMost(max), amount)
                if c.population <= max =>
            {
                amount
            }
            PolicyEffect::GovernorLoyaltyPerPromotion(amount) => {
                governor.map_or(0, |g| (g.promotions.len() + 1) as i32 * amount)
            }
            _ => 0,
        })
        .sum();
    for (owner, p) in game.players.iter() {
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
            if g.kind == "amani" && g.promotions.contains("emissary") && owner != c.owner {
                out.governor_auras -= 2;
            }
            if g.kind == "victor"
                && g.promotions.contains("garrison_commander")
                && owner == c.owner
                && g.city != Some(city)
            {
                out.governor_auras += 4;
            }
        }
    }
    out.city_state += citystate_loyalty(game, city);
    out.policy += crate::environment::foreign_continent_loyalty(game, city);
    out
}
/// Pressure scaled by twenty, preserving half-age factors without float arithmetic.
pub fn citizen_pressure(game: &Game, city: CityId) -> BTreeMap<PlayerId, i64> {
    let Some(c) = game.cities.get(city) else {
        return BTreeMap::new();
    };
    let mut pressure = BTreeMap::new();
    for (_, source) in game.cities.iter() {
        let Some(p) = game.players.get(source.owner) else {
            continue;
        };
        if p.kind != PlayerKind::Major
            || alliance_no_pressure(game, c.owner, source.owner)
            || ibrahim_blocks_pressure(game, c.owner, source.owner)
            || game
                .systems
                .diplomacy
                .defection_rejections
                .get(&city)
                .is_some_and(|r| r.contains(&source.owner))
        {
            continue;
        }
        let Some(distance) = game.board.distance(c.plot, source.plot).filter(|d| *d <= 9) else {
            continue;
        };
        let age = game
            .systems
            .environment
            .eras
            .get(&source.owner)
            .map(|e| e.age)
            .unwrap_or_default();
        let factor = match age {
            crate::environment::Age::Dark => 1,
            crate::environment::Age::Normal => 2,
            _ => 3,
        };
        let capital = if p
            .capital
            .and_then(|id| game.cities.get(id))
            .is_some_and(|x| std::ptr::eq(x, source))
        {
            2
        } else {
            0
        };
        let project = if matches!(&source.production,Some(Production::Project(k)) if k=="bread_and_circuses")
        {
            2
        } else {
            1
        };
        let value = i64::from(source.population)
            * i64::from(10 - distance)
            * i64::from(factor + capital)
            * i64::from(project);
        *pressure.entry(source.owner).or_default() += value;
    }
    pressure
}
pub fn loyalty_yield_percent(game: &Game, city: CityId) -> i32 {
    match game.cities.get(city).map_or(100, |c| c.loyalty) {
        i32::MIN..=25 => -100,
        26..=50 => -50,
        51..=75 => -25,
        _ => 0,
    }
}
pub fn loyalty_growth_percent(game: &Game, city: CityId) -> i32 {
    match game.cities.get(city).map_or(100, |c| c.loyalty) {
        i32::MIN..=25 => -100,
        26..=50 => -75,
        51..=75 => -25,
        _ => 0,
    }
}
/// Apply the existing rebellion transition to a city that has reached zero loyalty.
pub(crate) fn revolt_at_zero(game: &mut Game, id: CityId) -> bool {
    let Some(city) = game.cities.get(id).filter(|city| city.loyalty == 0) else {
        return false;
    };
    let owner = city.owner;
    if game
        .players
        .get(owner)
        .is_none_or(|p| !matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
    {
        return false;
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
        true
    } else {
        false
    }
}
pub(super) fn advance_loyalty(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let mut events = vec![];
    let changes: Vec<_> = game
        .cities
        .iter()
        .map(|(id, c)| {
            (
                id,
                c.owner,
                loyalty_breakdown_with_rules(rules, game, id).total()
                    + crate::civilization::traits::city_loyalty(rules, game, id),
            )
        })
        .collect();
    for (id, owner, delta) in changes {
        let kind = game.players.get(owner).map(|p| p.kind);
        if !matches!(
            kind,
            Some(PlayerKind::Major | PlayerKind::CityState | PlayerKind::FreeCities)
        ) {
            continue;
        }
        if kind == Some(PlayerKind::FreeCities) {
            let pressure = citizen_pressure(game, id);
            let cumulative = game
                .systems
                .diplomacy
                .free_city_pressure
                .entry(id)
                .or_default();
            for (player, amount) in pressure {
                *cumulative.entry(player).or_default() += amount;
            }
        }
        let city = game.cities.get_mut(id).unwrap();
        city.loyalty = city.loyalty.saturating_add(delta).clamp(0, 100);
        if city.loyalty > 0 || delta >= 0 {
            continue;
        }
        if kind == Some(PlayerKind::FreeCities) {
            let candidate = game
                .systems
                .diplomacy
                .free_city_pressure
                .get(&id)
                .into_iter()
                .flat_map(|m| m.iter())
                .map(|(&p, &n)| (p, n))
                .filter(|(p, _)| {
                    game.players
                        .get(*p)
                        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
                        && !game
                            .systems
                            .diplomacy
                            .defection_rejections
                            .get(&id)
                            .is_some_and(|r| r.contains(p))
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
        if revolt_at_zero(game, id) {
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
