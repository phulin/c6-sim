use super::*;
use crate::{
    city_economy::{FoodBalance, HappinessLevel},
    modifier::{CityPolicyEffect, CityPolicyLoyaltyFacts, city_policy_effects_with_loyalty_facts},
    ordinary_content::{
        CityCondition, LoyaltyWonderArea, PolicyEffect, city_condition,
        city_infrastructure_loyalty, loyalty_immune, loyalty_wonder_areas, ungoverned_loyalty,
    },
    query::{self, CityYieldFacts, city_yield_facts, owner_city_yield_facts},
    rules::{AttackMode, Domain, UnitAcquisition, UnitClass},
};
use std::{cell::OnceCell, cmp::Reverse, collections::BTreeSet};

/// Public-rule components. Values are integer loyalty points per round.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoyaltyBreakdown {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always_full: bool,
    pub population: i32,
    #[serde(default)]
    pub great_works: i32,
    #[serde(default)]
    pub districts: i32,
    #[serde(default)]
    pub infrastructure: i32,
    pub governor: i32,
    pub happiness: i32,
    #[serde(default)]
    pub starvation: i32,
    pub occupation: i32,
    /// The Loyalty penalty from Grievances with the city's founder.
    #[serde(default)]
    pub founder_grievances: i32,
    pub monument: i32,
    pub religion: i32,
    pub policy: i32,
    pub governor_auras: i32,
    pub city_state: i32,
    /// The base Loyalty bonus for independent Free Cities.
    #[serde(default)]
    pub free_city: i32,
    #[serde(default)]
    pub wonders: i32,
    #[serde(default)]
    pub congress: i32,
}
impl LoyaltyBreakdown {
    fn always_full() -> Self {
        Self {
            always_full: true,
            ..Self::default()
        }
    }

    pub fn total(&self) -> i32 {
        self.population
            + self.great_works
            + self.districts
            + self.infrastructure
            + self.governor
            + self.happiness
            + self.starvation
            + self.occupation
            + self.founder_grievances
            + self.monument
            + self.religion
            + self.policy
            + self.governor_auras
            + self.city_state
            + self.free_city
            + self.congress
            + self.wonders
    }
}

struct LoyaltyFacts {
    work_counts: BTreeMap<CityId, i32>,
    latest_conquerors: OnceCell<BTreeMap<CityId, PlayerId>>,
    grievance_totals: OnceCell<BTreeMap<(PlayerId, PlayerId), i64>>,
}

impl LoyaltyFacts {
    fn new(game: &Game) -> Self {
        Self {
            work_counts: crate::civilization::court_love::work_counts(game),
            latest_conquerors: OnceCell::new(),
            grievance_totals: OnceCell::new(),
        }
    }

    fn founder_grievances(&self, game: &Game, id: CityId, city: &City) -> i32 {
        if city.founder == city.owner {
            return 0;
        }
        let diplomacy = &game.systems.diplomacy;
        let conquerors = self.latest_conquerors.get_or_init(|| {
            // Capture records are appended in resolution order, including within a turn.
            diplomacy
                .conquests
                .iter()
                .map(|c| (c.city, c.conqueror))
                .collect()
        });
        if conquerors.get(&id) != Some(&city.owner) {
            return 0;
        }
        let totals = self.grievance_totals.get_or_init(|| {
            let mut totals = BTreeMap::new();
            for g in &diplomacy.grievances {
                *totals.entry((g.victim, g.offender)).or_default() += i64::from(g.remaining);
            }
            totals
        });
        let total = |victim, offender| totals.get(&(victim, offender)).copied().unwrap_or_default();
        let net = super::negotiation::grievance_balance(
            total(city.founder, city.owner),
            total(city.owner, city.founder),
        );
        // Approximate the observed scale with integer rounding and a ten-point cap.
        -((net.min(430) + 21) / 43)
    }
}

pub fn loyalty_change(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    loyalty_breakdown(rules, game, city).total()
}
pub fn loyalty_breakdown(rules: &Ruleset, game: &Game, city: CityId) -> LoyaltyBreakdown {
    let Some(c) = game.cities.get(city) else {
        return LoyaltyBreakdown::default();
    };
    if loyalty_immune(rules, game, city) {
        return LoyaltyBreakdown::always_full();
    }
    let Some(facts) = city_yield_facts(rules, game, city) else {
        return LoyaltyBreakdown::default();
    };
    let shared = LoyaltyFacts::new(game);
    let pressure = citizen_pressure(rules, game, city);
    let ungoverned = ungoverned_loyalty(rules, game, c.owner);
    loyalty_breakdown_with_facts(rules, game, city, &shared, &pressure, facts, ungoverned)
}
fn loyalty_breakdown_with_facts(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    shared: &LoyaltyFacts,
    pressures: &BTreeMap<PlayerId, i64>,
    facts: CityYieldFacts,
    ungoverned: i32,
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
    let garrison = city_condition(rules, game, city, &CityCondition::<Key>::Garrison);
    let food_balance = FoodBalance::new(c.population, facts.yields.food);
    let mut out = LoyaltyBreakdown {
        population,
        great_works: crate::civilization::court_love::penalty(
            rules,
            game,
            city,
            &shared.work_counts,
        ),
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
        infrastructure: city_infrastructure_loyalty(rules, game, city, ungoverned),
        governor: if governor.is_some() { 8 } else { 0 },
        happiness: match facts.happiness {
            HappinessLevel::Ecstatic => 6,
            HappinessLevel::Happy => 3,
            HappinessLevel::Content => 0,
            HappinessLevel::Displeased => -3,
            HappinessLevel::Unhappy | HappinessLevel::Unrest | HappinessLevel::Revolt => -6,
        },
        starvation: if food_balance.is_starving() { -4 } else { 0 },
        occupation: if c.occupied && !garrison { -5 } else { 0 },
        founder_grievances: shared.founder_grievances(game, city, c),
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
        free_city: if p.kind == PlayerKind::FreeCities {
            10
        } else {
            0
        },
        congress: crate::congress::loyalty_delta(game, c.owner)
            + crate::congress::emergency_city_loyalty(game, city),
        ..LoyaltyBreakdown::default()
    };
    out.policy = city_policy_effects_with_loyalty_facts(
        rules,
        game,
        city,
        CityPolicyLoyaltyFacts {
            garrison: Some(garrison),
            assigned_governor: governor.is_some(),
        },
        |adjustments| adjustments.add.loyalty != 0,
    )
    .map(|effect| match effect {
        CityPolicyEffect::Modifier(modifier) => modifier.adjustments.add.loyalty,
        CityPolicyEffect::Other {
            effect: PolicyEffect::GovernorLoyaltyPerPromotion(amount),
            ..
        } => governor.map_or(0, |g| (g.promotions.len() + 1) as i32 * amount),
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
    let wonder = facts.wonder_modifiers;
    let base = out.total();
    let adjusted = crate::query::apply_percent(
        base.saturating_add(wonder.add.loyalty),
        wonder.percent.loyalty,
    );
    out.wonders = adjusted.saturating_sub(base);
    out
}
/// Pressure scaled by twenty, preserving half-age factors without float arithmetic.
pub fn citizen_pressure(rules: &Ruleset, game: &Game, city: CityId) -> BTreeMap<PlayerId, i64> {
    CitizenPressure::new(rules, game).for_city(city)
}

struct CitizenPressure<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    dominance: crate::culture::DominanceFacts,
    owner_factors: BTreeMap<PlayerId, i64>,
    source_factors: BTreeMap<CityId, i64>,
}

impl<'a> CitizenPressure<'a> {
    fn new(rules: &'a Ruleset, game: &'a Game) -> Self {
        Self {
            rules,
            game,
            dominance: crate::culture::DominanceFacts::new(game),
            owner_factors: BTreeMap::new(),
            source_factors: BTreeMap::new(),
        }
    }

    fn source_factor(&mut self, id: CityId, source: &City, player: &Player) -> i64 {
        // Single-city queries fill these entries only for eligible nearby sources.
        *self.source_factors.entry(id).or_insert_with(|| {
            let owner_factor = *self.owner_factors.entry(source.owner).or_insert_with(|| {
                let age = crate::environment::loyalty_pressure_multiplier(self.game, source.owner);
                let emergency =
                    crate::congress::emergency_loyalty_pressure_delta(self.game, source.owner);
                i64::from(age / 50) + i64::from(emergency)
            });
            let capital = 2 * i64::from(player.capital == Some(id));
            let project =
                crate::production::district_projects::loyalty_pressure(self.rules, self.game, id);
            (owner_factor + capital + project).max(0)
        })
    }

    fn for_city(&mut self, city: CityId) -> BTreeMap<PlayerId, i64> {
        let game = self.game;
        let Some(c) = game.cities.get(city) else {
            return BTreeMap::new();
        };
        let rejections = game.systems.diplomacy.defection_rejections.get(&city);
        let mut pressure = BTreeMap::new();
        for (source_id, source) in game.cities.iter() {
            let Some(player) = game.players.get(source.owner) else {
                continue;
            };
            if player.kind != PlayerKind::Major {
                continue;
            }
            let Some(distance) = game.board.distance(c.plot, source.plot).filter(|d| *d <= 9)
            else {
                continue;
            };
            if rejections.is_some_and(|r| r.contains(&source.owner))
                || alliance_no_pressure(game, c.owner, source.owner)
                || ibrahim_blocks_pressure(game, c.owner, source.owner)
            {
                continue;
            }
            let value = i64::from(source.population)
                * i64::from(10 - distance)
                * self.source_factor(source_id, source, player);
            let value = if self.dominance.dominates(source.owner, c.owner) {
                value * 125 / 100
            } else {
                value
            };
            *pressure.entry(source.owner).or_default() += value;
        }
        pressure
    }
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

pub(crate) fn write_loyalty(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    change: impl FnOnce(i32) -> i32,
) -> Option<i32> {
    let protected = loyalty_immune(rules, game, city);
    update_loyalty(game, city, protected, change)
}

fn update_loyalty(
    game: &mut Game,
    city: CityId,
    protected: bool,
    change: impl FnOnce(i32) -> i32,
) -> Option<i32> {
    if protected {
        fill_loyalty(game, city);
        return Some(100);
    }
    let city = game.cities.get_mut(city)?;
    city.loyalty = change(city.loyalty);
    Some(city.loyalty)
}

fn fill_loyalty(game: &mut Game, city: CityId) {
    game.cities.get_mut(city).unwrap().loyalty = 100;
    game.systems.diplomacy.defections.remove(&city);
}

fn loyalty_protected_in_areas(game: &Game, city: CityId, areas: &[LoyaltyWonderArea]) -> bool {
    !areas.is_empty()
        && game
            .cities
            .get(city)
            .is_some_and(|c| areas.iter().any(|area| area.contains(game, c)))
}

/// A completed or acquired source immediately fills its current owner's cities in range.
pub(crate) fn settle_wonder_loyalty(rules: &Ruleset, game: &mut Game, source: CityId) {
    let areas: Vec<_> = loyalty_wonder_areas(rules, game, Some(source)).collect();
    if areas.is_empty() {
        return;
    }
    let owner = game.cities.get(source).unwrap().owner;
    let recipients: Vec<_> = game
        .players
        .get(owner)
        .into_iter()
        .flat_map(|p| &p.cities)
        .copied()
        .filter(|&id| loyalty_protected_in_areas(game, id, &areas))
        .collect();
    for city in recipients {
        fill_loyalty(game, city);
    }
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
    if write_loyalty(rules, game, id, std::convert::identity) != Some(0) {
        return false;
    }
    let owner = game.cities.get(id).unwrap().owner;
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
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Player::default()
    };
    let recipient = existing_free
        .and_then(|id| game.players.get(id))
        .unwrap_or(&new_free);
    if crate::captured_infrastructure::prepare_for_player(rules, game, id, recipient).is_err() {
        return false;
    }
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
        write_loyalty(rules, game, id, |_| 100);
        game.cities.get_mut(id).unwrap().occupied = false;
        spawn_free_city_defenders(rules, game, id, owner);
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

fn spawn_free_city_defenders(rules: &Ruleset, game: &mut Game, city: CityId, previous: PlayerId) {
    let previous = game.players.get(previous).unwrap();
    let Some((kind, _)) = rules
        .units
        .iter()
        .filter(|(key, unit)| {
            unit.domain == Domain::Land
                && unit.class == UnitClass::Melee
                && unit.acquisition == UnitAcquisition::Trainable
                && unit.attack_modes.contains(&AttackMode::Melee)
                && !rules
                    .unique_content
                    .get(*key)
                    .is_some_and(|unique| unique.kind == ContentKind::Unit)
                && unit
                    .requirements
                    .technology
                    .as_ref()
                    .is_none_or(|tech| previous.technologies.contains(tech))
                && unit
                    .requirements
                    .civic
                    .as_ref()
                    .is_none_or(|civic| previous.civics.contains(civic))
        })
        .max_by_key(|(key, unit)| (unit.era, unit.melee, Reverse(key.as_str())))
    else {
        return;
    };

    let state = game.cities.get(city).unwrap();
    let owner = state.owner;
    let blocked: BTreeSet<_> = game
        .units
        .iter()
        .filter(|(id, unit)| {
            state.territory.contains(&unit.plot)
                && query::occupancy_blocks(
                    query::OccupancyLayer::LandCombat,
                    query::OccupancyLayer::for_unit(rules, &unit.kind, unit.embarked),
                    unit.owner == owner,
                    crate::espionage::is_covert_unit(game, *id),
                )
        })
        .map(|(_, unit)| unit.plot)
        .collect();
    let mut slots: Vec<_> = state
        .territory
        .iter()
        .copied()
        .filter_map(|plot| {
            let tile = game.board.get(plot)?;
            let distance = game.board.distance(state.plot, plot)?;
            (distance <= 3
                && tile.owner == Some(owner)
                && tile.city.is_none_or(|other| other == city)
                && query::is_passable_land(tile)
                && crate::geography::passable(game, plot)
                && !crate::fortifications::blocks_entry(game, owner, plot)
                && !blocked.contains(&plot))
            .then_some((distance, plot))
        })
        .collect();
    slots.sort_unstable();
    for (_, plot) in slots.into_iter().take(2) {
        crate::engine::create_unit_in_city(rules, game, owner, kind, plot, city);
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
    let shared = LoyaltyFacts::new(game);
    let mut citizen_pressure = CitizenPressure::new(rules, game);
    let mut cities_by_owner = BTreeMap::<_, Vec<_>>::new();
    for (id, city) in game.cities.iter() {
        // A fallback rebellion already reset this city's Loyalty this round.
        if transferred.contains(&id) || game.systems.diplomacy.defections.contains_key(&id) {
            continue;
        }
        if matches!(
            game.players.get(city.owner).map(|player| player.kind),
            Some(PlayerKind::Major | PlayerKind::CityState | PlayerKind::FreeCities)
        ) {
            cities_by_owner.entry(city.owner).or_default().push(id);
        }
    }
    let mut changes = Vec::new();
    for (owner, cities) in cities_by_owner {
        let ungoverned = ungoverned_loyalty(rules, game, owner);
        for (id, facts) in owner_city_yield_facts(rules, game, owner, &cities) {
            let pressure = citizen_pressure.for_city(id);
            let direct = crate::civilization::court_love::recipient(rules, game, id, &pressure);
            changes.push((
                id,
                owner,
                loyalty_breakdown_with_facts(
                    rules, game, id, &shared, &pressure, facts, ungoverned,
                )
                .total()
                    + crate::civilization::traits::city_loyalty(rules, game, id),
                pressure,
                direct,
            ));
        }
    }
    // Yield queries share work per owner. Revolts still settle in CityId order.
    changes.sort_unstable_by_key(|(id, ..)| *id);
    let areas: Vec<_> = loyalty_wonder_areas(rules, game, None).collect();
    for (id, owner, delta, pressure, direct) in changes {
        if game.systems.diplomacy.defections.contains_key(&id) {
            continue;
        }
        let kind = game.players.get(owner).map(|p| p.kind);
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
        // A transfer can change the source or recipient owner earlier in this pass.
        let protected = loyalty_protected_in_areas(game, id, &areas);
        let loyalty = update_loyalty(game, id, protected, |n| {
            n.saturating_add(delta).clamp(0, 100)
        });
        if loyalty != Some(0) || delta >= 0 {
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

/// Share immutable Loyalty and city yield facts across the owner's cities.
pub(super) fn loyalty_breakdowns(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    cities: &[CityId],
) -> BTreeMap<CityId, LoyaltyBreakdown> {
    let areas: Vec<_> = loyalty_wonder_areas(rules, game, None).collect();
    let shared = LoyaltyFacts::new(game);
    let mut citizen_pressure = CitizenPressure::new(rules, game);
    let ungoverned = ungoverned_loyalty(rules, game, owner);
    owner_city_yield_facts(rules, game, owner, cities)
        .filter(|(id, _)| game.cities.get(*id).is_some_and(|c| c.owner == owner))
        .map(|(id, facts)| {
            if loyalty_protected_in_areas(game, id, &areas) {
                return (id, LoyaltyBreakdown::always_full());
            }
            let pressure = citizen_pressure.for_city(id);
            (
                id,
                loyalty_breakdown_with_facts(
                    rules, game, id, &shared, &pressure, facts, ungoverned,
                ),
            )
        })
        .collect()
}
