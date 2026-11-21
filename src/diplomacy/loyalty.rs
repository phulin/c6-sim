use super::*;
use crate::city_economy::HappinessLevel;
/// Public-rule components. Values are integer loyalty points per round.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoyaltyBreakdown {
    pub population: i32,
    #[serde(default)]
    pub great_works: i32,
    #[serde(default)]
    pub districts: i32,
    pub governor: i32,
    pub happiness: i32,
    pub occupation: i32,
    pub monument: i32,
    pub religion: i32,
    pub policy: i32,
    pub governor_auras: i32,
    pub city_state: i32,
    #[serde(default)]
    pub wonders: i32,
    #[serde(default)]
    pub congress: i32,
}
impl LoyaltyBreakdown {
    pub fn total(&self) -> i32 {
        self.population
            + self.great_works
            + self.districts
            + self.governor
            + self.happiness
            + self.occupation
            + self.monument
            + self.religion
            + self.policy
            + self.governor_auras
            + self.city_state
            + self.congress
            + self.wonders
    }
}
pub fn loyalty_change(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    loyalty_breakdown(rules, game, city).total()
}
pub fn loyalty_breakdown(rules: &Ruleset, game: &Game, city: CityId) -> LoyaltyBreakdown {
    let counts = crate::civilization::court_love::work_counts(game);
    loyalty_breakdown_with_works(rules, game, city, &counts, &citizen_pressure(game, city))
}
fn loyalty_breakdown_with_works(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    counts: &BTreeMap<CityId, i32>,
    pressures: &BTreeMap<PlayerId, i64>,
) -> LoyaltyBreakdown {
    let Some(c) = game.cities.get(city) else {
        return LoyaltyBreakdown::default();
    };
    let Some(p) = game.players.get(c.owner) else {
        return LoyaltyBreakdown::default();
    };
    let own = pressures.get(&c.owner).copied().unwrap_or(0);
    let foreign = pressures
        .iter()
        .filter(|(p, _)| **p != c.owner)
        .map(|(_, n)| *n)
        .sum::<i64>();
    // Pressure is stored in twentieths of a citizen; +0.5 denominator is ten.
    let population = (10 * (own - foreign) / (own.min(foreign) + 10)).clamp(-20, 20) as i32;
    let governor = p.governors.iter().find(|g| g.city == Some(city));
    let garrison = crate::ordinary_content::city_condition(
        rules,
        game,
        city,
        &crate::ordinary_content::CityCondition::<Key>::Garrison,
    );
    let mut out = LoyaltyBreakdown {
        population,
        great_works: crate::civilization::court_love::penalty(rules, game, city, counts),
        districts: crate::geography::current_capital_continent(game, c.owner)
            .zip(crate::geography::continent(game, c.plot))
            .filter(|(capital, city)| capital != city)
            .map_or(0, |_| {
                c.districts
                    .iter()
                    .filter_map(|id| game.districts.get(*id))
                    .filter(|d| d.city == city && crate::production::district_operational(d))
                    .filter_map(|d| rules.districts.get(&d.kind))
                    .map(|d| d.foreign_continent_loyalty)
                    .sum()
            }),
        governor: if governor.is_some() { 8 } else { 0 },
        happiness: match crate::query::happiness(rules, game, city) {
            HappinessLevel::Ecstatic => 6,
            HappinessLevel::Happy => 3,
            HappinessLevel::Content => 0,
            HappinessLevel::Displeased => -3,
            HappinessLevel::Unhappy | HappinessLevel::Unrest | HappinessLevel::Revolt => -6,
        },
        occupation: if c.occupied && !garrison { -5 } else { 0 },
        monument: i32::from(c.districts.iter().any(|&id| {
            game.districts
                .get(id)
                .is_some_and(|d| d.building_operational("monument"))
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
        congress: crate::congress::loyalty_delta(game, c.owner)
            + crate::congress::emergency_city_loyalty(game, city),
        ..LoyaltyBreakdown::default()
    };
    use crate::ordinary_content::{
        CityCondition, PolicyEffect, active_policy_effects, city_condition,
    };
    out.policy = active_policy_effects(rules, game, c.owner)
        .map(|effect| match effect {
            PolicyEffect::Loyalty(CityCondition::Garrison, amount) if garrison => *amount,
            PolicyEffect::Loyalty(CityCondition::Governor, amount) if governor.is_some() => *amount,
            PolicyEffect::Loyalty(condition, amount)
                if city_condition(rules, game, city, condition) =>
            {
                *amount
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
    let wonder = crate::modifier::city_modifiers(rules, game, city);
    let base = out.total();
    let adjusted = crate::query::apply_percent(
        base.saturating_add(wonder.add.loyalty),
        wonder.percent.loyalty,
    );
    out.wonders = adjusted.saturating_sub(base);
    out
}
/// Pressure scaled by twenty, preserving half-age factors without float arithmetic.
pub fn citizen_pressure(game: &Game, city: CityId) -> BTreeMap<PlayerId, i64> {
    citizen_pressure_with_facts(game, city, &crate::culture::DominanceFacts::new(game))
}
fn citizen_pressure_with_facts(
    game: &Game,
    city: CityId,
    dominance: &crate::culture::DominanceFacts,
) -> BTreeMap<PlayerId, i64> {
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
            * i64::from(
                (factor
                    + capital
                    + crate::congress::emergency_loyalty_pressure_delta(game, source.owner))
                .max(0),
            )
            * i64::from(project);
        let value = if dominance.dominates(source.owner, c.owner) {
            value * 125 / 100
        } else {
            value
        };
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
/// Shared zero-loyalty resolver for upkeep and Foment Unrest.
pub(crate) fn revolt_at_zero(rules: &Ruleset, game: &mut Game, id: CityId) -> bool {
    let pressure = citizen_pressure(game, id);
    let recipient = crate::civilization::court_love::recipient(rules, game, id, &pressure);
    resolve_revolt(rules, game, id, recipient)
}
fn resolve_revolt(
    rules: &Ruleset,
    game: &mut Game,
    id: CityId,
    recipient: Option<PlayerId>,
) -> bool {
    let Some(city) = game.cities.get(id).filter(|c| c.loyalty == 0) else {
        return false;
    };
    if game.systems.diplomacy.defections.contains_key(&id) {
        return false;
    }
    if let Some(recipient) = recipient {
        let previous_owner = city.owner;
        game.systems.diplomacy.free_city_pressure.remove(&id);
        game.systems.diplomacy.defections.insert(
            id,
            DefectionIntent {
                recipient,
                previous_owner,
                kind: DefectionKind::CourtOfLove,
            },
        );
        return true;
    }
    ordinary_revolt(rules, game, id)
}
pub(super) fn ordinary_revolt(rules: &Ruleset, game: &mut Game, id: CityId) -> bool {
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
    let new_free = Player {
        kind: PlayerKind::FreeCities, alive: true, ..Player::default()
    };
    let recipient = existing_free.and_then(|id| game.players.get(id)).unwrap_or(&new_free);
    if crate::captured_infrastructure::prepare_for_player(
        rules, game, id, recipient
    ).is_err() { return false; }
    let free = existing_free.unwrap_or_else(|| {
        game.players.insert(Player {
            name: "Free Cities".into(),
            government_history: Default::default(),
            last_adopted_government_by_tier: Default::default(),
            government_phase: crate::government::GovernmentPhase::Stable,
            free_configuration: false,
            kind: PlayerKind::FreeCities,
            alive: true,
            ..Player::default()
        })
    });
    // Rebellion reuses the shared faction identity, including an inactive
    // zero-city faction supplied by a fixture or restored state. Transfer and
    // the normal turn roster both require its recipient to be alive.
    game.players.get_mut(free).unwrap().alive = true;
    if crate::engine::transfer_city(rules, game, id, free).is_ok() {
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
/// Reconcile the one pending acquisition authority before the next settlement.
/// A Court offer commits the rebellion, even if its proposed recipient is lost.
/// Only a still-zero, still-original-owned city may fall back to Free Cities.
fn reconcile_defections(
    rules: &Ruleset,
    game: &mut Game,
) -> (Vec<String>, std::collections::BTreeSet<CityId>) {
    let invalid: Vec<_> = game
        .systems
        .diplomacy
        .defections
        .iter()
        .filter(|(city, intent)| !valid_defection(rules, game, **city, intent))
        .map(|(&city, &intent)| (city, intent))
        .collect();
    let mut events = Vec::new();
    let mut transferred = std::collections::BTreeSet::new();
    for (city, intent) in invalid {
        game.systems.diplomacy.defections.remove(&city);
        if intent.kind == DefectionKind::CourtOfLove
            && game
                .cities
                .get(city)
                .is_some_and(|c| c.owner == intent.previous_owner && c.loyalty == 0)
            && ordinary_revolt(rules, game, city)
        {
            transferred.insert(city);
            events.push(format!(
                "City {} became a Free City after its accession offer became invalid",
                city.0
            ));
        }
    }
    (events, transferred)
}
pub(super) fn advance_loyalty(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let (mut events, transferred) = reconcile_defections(rules, game);
    let counts = crate::civilization::court_love::work_counts(game);
    let dominance = crate::culture::DominanceFacts::new(game);
    let changes: Vec<_> = game
        .cities
        .iter()
        .map(|(id, c)| {
            let pressure = citizen_pressure_with_facts(game, id, &dominance);
            let direct = crate::civilization::court_love::recipient(rules, game, id, &pressure);
            (
                id,
                c.owner,
                loyalty_breakdown_with_works(rules, game, id, &counts, &pressure).total()
                    + crate::civilization::traits::city_loyalty(rules, game, id),
                pressure,
                direct,
            )
        })
        .collect();
    for (id, owner, delta, pressure, direct) in changes {
        // A fallback rebellion has already settled this city at 50 this round.
        if transferred.contains(&id) || game.systems.diplomacy.defections.contains_key(&id) {
            continue;
        }
        let kind = game.players.get(owner).map(|p| p.kind);
        if !matches!(
            kind,
            Some(PlayerKind::Major | PlayerKind::CityState | PlayerKind::FreeCities)
        ) {
            continue;
        }
        if kind == Some(PlayerKind::FreeCities) {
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
                    .or_insert(DefectionIntent {
                        recipient: candidate,
                        previous_owner: owner,
                        kind: DefectionKind::FreeCity,
                    });
            }
            continue;
        }
        if resolve_revolt(rules, game, id, direct) {
            events.push(format!(
                "City {} rebelled at the loyalty decision boundary",
                id.0
            ));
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

/// One immutable tourist scan per observation, rather than one per city.
pub(super) fn loyalty_breakdowns(
    rules: &Ruleset,
    game: &Game,
    cities: impl Iterator<Item = CityId>,
) -> BTreeMap<CityId, LoyaltyBreakdown> {
    let counts = crate::civilization::court_love::work_counts(game);
    let dominance = crate::culture::DominanceFacts::new(game);
    cities
        .map(|id| {
            let pressure = citizen_pressure_with_facts(game, id, &dominance);
            (
                id,
                loyalty_breakdown_with_works(rules, game, id, &counts, &pressure),
            )
        })
        .collect()
}
