use super::*;
#[cfg(test)]
use crate::model::LeaderKind;
use crate::{
    city_economy::{FoodBalance, HappinessLevel},
    hex::{Hex, visit_plot_rings},
    modifier::{
        Adjustments, CityPolicyEffect, CityPolicyLoyaltyFacts, WonderChannel, city_modifiers,
        city_policy_effects_with_loyalty_facts,
    },
    ordinary_content::{
        CityCondition, LoyaltyWonderArea, PolicyEffect, city_condition,
        city_infrastructure_loyalty, loyalty_immune, loyalty_wonder_areas, ungoverned_loyalty,
    },
    query::{self, CityYieldFacts, city_yield_facts},
};
use std::cell::OnceCell;

const LOYALTY_SCALE: i32 = City::LOYALTY_SCALE;
const MAX_LOYALTY: i32 = City::MAX_LOYALTY_UNITS;
const CITY_STATE_LOYALTY: i32 = 20;

/// Loyalty forecast per owner activation. Fractional offsets are in units of 1/256.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoyaltyBreakdown {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always_full: bool,
    pub population: i32,
    #[serde(default)]
    pub population_fraction: i32,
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
    #[serde(default)]
    pub founder_grievances_fraction: i32,
    pub monument: i32,
    pub religion: i32,
    pub policy: i32,
    pub governor_auras: i32,
    pub city_state: i32,
    /// Loyalty from the largest single Envoy delegation to a City-State.
    #[serde(default)]
    pub envoys: i32,
    /// The base Loyalty bonus for independent Free Cities.
    #[serde(default)]
    pub free_city: i32,
    #[serde(default)]
    pub wonders: i32,
    #[serde(default)]
    pub wonders_fraction: i32,
    #[serde(default)]
    pub civilization: i32,
    #[serde(default)]
    pub great_people: i32,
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

    pub fn population_units(&self) -> i32 {
        self.population
            .saturating_mul(LOYALTY_SCALE)
            .saturating_add(self.population_fraction)
    }

    pub fn founder_grievances_units(&self) -> i32 {
        self.founder_grievances
            .saturating_mul(LOYALTY_SCALE)
            .saturating_add(self.founder_grievances_fraction)
    }

    /// Change in whole points, truncated toward zero.
    pub fn total(&self) -> i32 {
        self.total_units() / LOYALTY_SCALE
    }

    /// Change in units of 1/256 of a Loyalty point.
    pub fn total_units(&self) -> i32 {
        let points: i64 = [
            self.population,
            self.great_works,
            self.districts,
            self.infrastructure,
            self.governor,
            self.happiness,
            self.starvation,
            self.occupation,
            self.founder_grievances,
            self.monument,
            self.religion,
            self.policy,
            self.governor_auras,
            self.city_state,
            self.envoys,
            self.free_city,
            self.congress,
            self.wonders,
            self.civilization,
            self.great_people,
        ]
        .into_iter()
        .map(i64::from)
        .sum();
        let units = points * i64::from(LOYALTY_SCALE)
            + i64::from(self.population_fraction)
            + i64::from(self.founder_grievances_fraction)
            + i64::from(self.wonders_fraction);
        units.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }
}

struct LoyaltyFacts {
    work_counts: BTreeMap<CityId, i32>,
    grievance_totals: OnceCell<BTreeMap<u64, i64>>,
}

impl LoyaltyFacts {
    fn new(game: &Game) -> Self {
        Self {
            work_counts: crate::civilization::court_love::work_counts(game),
            grievance_totals: OnceCell::new(),
        }
    }

    fn founder_grievances(&self, game: &Game, city: &City) -> i32 {
        if city.founder == city.owner
            || game
                .players
                .get(city.founder)
                .is_none_or(|founder| !founder.alive)
        {
            return 0;
        }
        let totals = self.grievance_totals.get_or_init(|| grievance_totals(game));
        let total = totals
            .get(&Diplomacy::key(city.founder, city.owner))
            .copied()
            .unwrap_or_default();
        let net = if city.founder < city.owner {
            total
        } else {
            -total
        };
        // Each net Grievance costs 6/256 of a point, capped at ten points.
        -(net
            .saturating_mul(6)
            .clamp(0, 10 * i64::from(LOYALTY_SCALE)) as i32)
    }
}

struct LoyaltyEconomy {
    happiness: HappinessLevel,
    starving: bool,
    wonder_modifiers: Adjustments,
}

impl LoyaltyEconomy {
    fn forecast(population: u32, facts: CityYieldFacts) -> Self {
        Self {
            happiness: facts.happiness,
            starving: FoodBalance::new(population, facts.yields.food).is_starving(),
            wonder_modifiers: facts.wonder_modifiers,
        }
    }

    fn settled(rules: &Ruleset, game: &Game, city: CityId, balance: FoodBalance) -> Self {
        Self {
            happiness: query::happiness(rules, game, city),
            starving: balance.is_starving(),
            wonder_modifiers: city_modifiers(rules, game, city, WonderChannel::Loyalty),
        }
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
    let economy = LoyaltyEconomy::forecast(c.population, facts);
    loyalty_breakdown_with_facts(rules, game, city, &shared, &pressure, economy, ungoverned)
}
fn loyalty_breakdown_with_facts(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    shared: &LoyaltyFacts,
    pressures: &BTreeMap<PlayerId, i64>,
    economy: LoyaltyEconomy,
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
    let population = population_loyalty_units(own, foreign);
    let grievances = shared.founder_grievances(game, c);
    // Preserve the whole-point founder display; the offset makes the total exact.
    let whole_grievances = (grievances - LOYALTY_SCALE / 2) / LOYALTY_SCALE;
    let governor = p.governors.iter().find(|g| g.city == Some(city));
    let garrison = c
        .occupied
        .then(|| city_condition(rules, game, city, &CityCondition::Garrison));
    let mut out = LoyaltyBreakdown {
        population: population / LOYALTY_SCALE,
        population_fraction: population % LOYALTY_SCALE,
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
                    .filter_map(|d| rules.districts.get(d.kind))
                    .map(|d| d.foreign_continent_loyalty)
                    .sum()
            }),
        infrastructure: city_infrastructure_loyalty(rules, game, city, ungoverned),
        governor: if governor.is_some() { 8 } else { 0 },
        happiness: match economy.happiness {
            HappinessLevel::Ecstatic => 6,
            HappinessLevel::Happy => 3,
            HappinessLevel::Content => 0,
            HappinessLevel::Displeased => -3,
            HappinessLevel::Unhappy | HappinessLevel::Unrest | HappinessLevel::Revolt => -6,
        },
        starvation: if economy.starving { -4 } else { 0 },
        occupation: if garrison == Some(false) { -5 } else { 0 },
        founder_grievances: whole_grievances,
        founder_grievances_fraction: grievances - whole_grievances * LOYALTY_SCALE,
        monument: i32::from(c.districts.iter().any(|&id| {
            game.districts
                .get(id)
                .is_some_and(|d| d.building_operational(crate::model::BuildingKind::Monument))
        })),
        religion: p
            .religion
            .map_or(0, |r| match crate::religion::majority(c) {
                Some(m) if m == r => 3,
                Some(_) => -3,
                None => 0,
            }),
        governor_auras: governors::governor_loyalty_auras(rules, game, city),
        city_state: if p.kind == PlayerKind::CityState {
            CITY_STATE_LOYALTY
        } else {
            0
        },
        envoys: if p.kind == PlayerKind::CityState {
            (i64::from(max_effective_envoys_received(game, c.owner)) * 2).min(i64::from(i32::MAX))
                as i32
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
            garrison,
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
    out.city_state += citystate_loyalty(game, city);
    out.policy += crate::environment::foreign_continent_loyalty(game, city);
    let wonder = economy.wonder_modifiers;
    let base = out.total_units();
    let adjusted = crate::query::apply_percent(
        base.saturating_add(wonder.add.loyalty.saturating_mul(LOYALTY_SCALE)),
        wonder.percent.loyalty,
    );
    let wonder_units = adjusted.saturating_sub(base);
    out.wonders = wonder_units / LOYALTY_SCALE;
    out.wonders_fraction = wonder_units % LOYALTY_SCALE;
    out.civilization = crate::civilization::traits::city_loyalty(rules, game, city);
    out.great_people =
        crate::culture::city_bonus(game, city, crate::culture::CityBonusKind::Loyalty);
    out
}

fn population_loyalty_units(own: i64, foreign: i64) -> i32 {
    if own == foreign {
        return 0;
    }
    if own == 0 {
        return -20 * LOYALTY_SCALE;
    }
    if foreign == 0 {
        return 20 * LOYALTY_SCALE;
    }
    let weaker = i128::from(own.min(foreign));
    let stronger = i128::from(own.max(foreign));
    let scale = i128::from(LOYALTY_SCALE);
    let ratio = (stronger * scale / weaker).clamp(scale, 3 * scale);
    let interpolation = (ratio - scale) / 2;
    20 * interpolation as i32 * if own > foreign { 1 } else { -1 }
}

const DISTANCE_PRESSURE: [i64; 11] = [256, 230, 204, 179, 153, 128, 102, 76, 51, 25, 0];
const PRESSURE_SCALE: i64 = LOYALTY_SCALE as i64;
const PRESSURE_RADIUS: i32 = DISTANCE_PRESSURE.len() as i32 - 1;
// The radius-ten disk contains 331 plots. Below this many allocated city slots,
// visiting city centers is cheaper than walking the disk.
const SPARSE_PRESSURE_CITY_SLOTS: usize = 64;

fn visit_population_pressure_cities(
    game: &Game,
    target: PlotId,
    kind: PlayerKind,
    mut visit: impl FnMut(CityId, &City, u32),
) {
    let board = &game.board;
    // The Free City ledger applies signed contributions in ring order. Narrow
    // wrapped maps can visit the same plot more than once or omit a wrapped plot.
    if kind == PlayerKind::FreeCities
        || board.wrap_x && board.width <= 2 * PRESSURE_RADIUS as u32
        || game.cities.slots().len() > SPARSE_PRESSURE_CITY_SLOTS
    {
        visit_pressure_cities(game, target, visit);
        return;
    }

    let geometry = board.geometry();
    let Some(center) = geometry.hex(target) else {
        return;
    };
    let first = (center.r - PRESSURE_RADIUS).max(0) as u32 * board.width;
    let end = ((center.r as u32 + PRESSURE_RADIUS as u32 + 1).min(board.height)) * board.width;
    for (id, city) in game.cities.iter() {
        if (first..end).contains(&city.plot.0)
            && let Some(distance) = geometry.distance(target, city.plot)
            && distance <= PRESSURE_RADIUS as u32
            && board
                .get(city.plot)
                .is_some_and(|plot| plot.city == Some(id))
        {
            visit(id, city, distance);
        }
    }
}

fn visit_pressure_cities(game: &Game, target: PlotId, mut visit: impl FnMut(CityId, &City, u32)) {
    let geometry = game.board.geometry();
    let Some(center) = geometry.hex(target) else {
        return;
    };
    visit_plot_rings(center, PRESSURE_RADIUS, |hex: Hex| {
        // Native horizontal wrapping skips exact negative multiples of the map width.
        // Narrow maps may revisit plots, each time using the wrapped distance.
        let column = i64::from(hex.q) + i64::from(hex.r.div_euclid(2));
        if game.board.wrap_x && column < 0 && column % i64::from(game.board.width) == 0 {
            return;
        }
        let Some(plot) = geometry.id_at(hex) else {
            return;
        };
        let Some(id) = game.board.get(plot).and_then(|p| p.city) else {
            return;
        };
        if let Some(city) = game.cities.get(id) {
            visit(id, city, geometry.distance(target, plot).unwrap());
        }
    });
}

fn per_citizen_pressure_bonuses(rules: &Ruleset, id: CityId, city: &City, player: &Player) -> i64 {
    let capital = PRESSURE_SCALE * i64::from(player.capital == Some(id));
    let project = crate::production::district_projects::loyalty_pressure_units(rules, city);
    capital + project
}

/// A Grand Vizier assignment blocks pressure during establishment as well.
fn capture_pressure_ignored(game: &Game, attacker: PlayerId, source: PlayerId) -> bool {
    alliance_no_pressure(game, attacker, source)
        || game.players.get(attacker).is_some_and(|player| {
            player.governors.iter().any(|governor| {
                governor.kind == GovernorKind::Ibrahim
                    && governor.promotions.contains_id(Promotion::GrandVizier)
                    && governor
                        .city
                        .zip(game.players.get(source).and_then(|p| p.capital))
                        .is_some_and(|(assigned, capital)| assigned == capital)
            })
        })
}

fn pressure_rejected(game: &Game, id: CityId, city: &City, source: PlayerId) -> bool {
    city.liberator == Some(source)
        || game
            .systems
            .diplomacy
            .defection_rejections
            .get(&id)
            .is_some_and(|rejected| rejected.contains(&source))
}

fn capture_nearby_loyalty(
    rules: &Ruleset,
    game: &Game,
    attacker: PlayerId,
    recipient: &Player,
    target: CityId,
    city: &City,
) -> i64 {
    let in_range = |other: &City| {
        game.board
            .distance(city.plot, other.plot)
            .is_some_and(|distance| distance <= PRESSURE_RADIUS as u32)
    };
    let work_counts = OnceCell::new();
    let mut loyalty = 0;
    for (source, player) in game.players.iter().filter(|(_, player)| player.alive) {
        let domestic = source == attacker;
        if !domestic
            && (recipient.team.is_some() && recipient.team == player.team
                || capture_pressure_ignored(game, attacker, source))
        {
            continue;
        }
        if !pressure_rejected(game, target, city, source) {
            let (promotion, points) = if domestic {
                (Promotion::GarrisonCommander, 4)
            } else {
                (Promotion::Emissary, -2)
            };
            for governor in &player.governors {
                if governor.kind == promotion.kind()
                    && governor.promotions.contains_id(promotion)
                    && governor
                        .city
                        .and_then(|id| game.cities.get(id))
                        .is_some_and(in_range)
                {
                    loyalty += points;
                }
            }
        }
        if !domestic
            && recipient.met.contains(&source)
            && crate::civilization::court_love::has(rules, game, source)
        {
            let counts =
                work_counts.get_or_init(|| crate::civilization::court_love::work_counts(game));
            for &id in &player.cities {
                if id != target
                    && let Some(other) = game.cities.get(id)
                    && in_range(other)
                    && !pressure_rejected(game, id, other, source)
                {
                    loyalty -= i64::from(counts.get(&id).copied().unwrap_or_default());
                }
            }
        }
    }
    loyalty
}

/// The stock City Assault plot Loyalty estimate in units of 1/256.
///
/// Evaluates a living City-State taking a foreign city on the current board.
/// The center enters the attacker's pressure bucket with its existing city facts.
/// Separate stored age pressure, per-work citizen pressure, and static per-player
/// nearby influence default to zero with the simulator's ordinary stock inputs.
pub(crate) fn hypothetical_capture_loyalty_q8(
    rules: &Ruleset,
    game: &Game,
    attacker: PlayerId,
    target: CityId,
) -> Option<i32> {
    let recipient = game.players.get(attacker)?;
    let city = game.cities.get(target)?;
    let plot = game.board.get(city.plot)?;
    if !recipient.alive
        || recipient.kind != PlayerKind::CityState
        || city.owner == attacker
        || plot.city != Some(target)
        || !game.players.get(city.owner)?.alive
    {
        return None;
    }
    let plot_owner = plot.owner?;
    let mut domestic = 0;
    let mut foreign = 0;
    let dominance = crate::culture::DominanceFacts::new(game);
    visit_pressure_cities(game, city.plot, |id, source, distance| {
        let Some(player) = game.players.get(source.owner).filter(|p| p.alive) else {
            return;
        };
        let effective_owner = if id == target { attacker } else { source.owner };
        if effective_owner != attacker
            && (!matches!(player.kind, PlayerKind::Major | PlayerKind::FreeCities)
                || player.kind == PlayerKind::Major && !recipient.met.contains(&effective_owner)
                || recipient.team.is_some() && recipient.team == player.team
                || pressure_rejected(game, target, city, effective_owner)
                || capture_pressure_ignored(game, attacker, effective_owner))
        {
            return;
        }
        let mut local = 0;
        if effective_owner == attacker || player.kind != PlayerKind::FreeCities {
            let per_citizen = if player.capital.is_some() {
                let age = crate::environment::loyalty_pressure_multiplier(game, source.owner);
                i64::from(age) * PRESSURE_SCALE / 100
                    + per_citizen_pressure_bonuses(rules, id, source, player)
            } else {
                PRESSURE_SCALE
            };
            local = i64::from(source.population) * per_citizen;
        }
        if source.owner != plot_owner && dominance.dominates(source.owner, plot_owner) {
            local = local * 125 / 100;
        }
        let attenuated = local * DISTANCE_PRESSURE[distance as usize] / PRESSURE_SCALE;
        let modifier = crate::congress::emergency_loyalty_pressure_delta(game, source.owner);
        let value = attenuated.max(0) + i64::from(modifier) * PRESSURE_SCALE;
        if effective_owner == attacker {
            domestic += value;
        } else {
            foreign += value;
        }
    });
    let population = population_loyalty_units(domestic, foreign);
    let nearby = capture_nearby_loyalty(rules, game, attacker, recipient, target, city);
    let total = i64::from(population) + (i64::from(CITY_STATE_LOYALTY) + nearby) * PRESSURE_SCALE;
    Some(total.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

/// Signed citizen pressure in units of 1/256, grouped by source owner.
pub fn citizen_pressure(rules: &Ruleset, game: &Game, city: CityId) -> BTreeMap<PlayerId, i64> {
    CitizenPressure::new(rules, game).for_city(city, |_, _| {})
}

struct CitizenPressure<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    dominance: crate::culture::DominanceFacts<'a>,
    owner_factors: BTreeMap<PlayerId, (i64, i64)>,
}

impl<'a> CitizenPressure<'a> {
    fn new(rules: &'a Ruleset, game: &'a Game) -> Self {
        Self {
            rules,
            game,
            dominance: crate::culture::DominanceFacts::new(game),
            owner_factors: BTreeMap::new(),
        }
    }

    fn source_pressure(&mut self, id: CityId, source: &City, player: &Player) -> (i64, i64) {
        let (age, emergency) = *self.owner_factors.entry(source.owner).or_insert_with(|| {
            let age = crate::environment::loyalty_pressure_multiplier(self.game, source.owner);
            let emergency =
                crate::congress::emergency_loyalty_pressure_delta(self.game, source.owner);
            (
                i64::from(age) * PRESSURE_SCALE / 100,
                i64::from(emergency) * PRESSURE_SCALE,
            )
        });
        (
            (age + per_citizen_pressure_bonuses(self.rules, id, source, player))
                * i64::from(source.population),
            emergency,
        )
    }

    fn for_city(
        &mut self,
        city: CityId,
        mut record_source: impl FnMut(PlayerId, i64),
    ) -> BTreeMap<PlayerId, i64> {
        let game = self.game;
        let Some(c) = game.cities.get(city) else {
            return BTreeMap::new();
        };
        let Some(owner) = game.players.get(c.owner) else {
            return BTreeMap::new();
        };
        let mut pressure = BTreeMap::new();
        let apply_source = |source_id, source: &City, distance: u32| {
            let Some(player) = game.players.get(source.owner).filter(|p| p.alive) else {
                return;
            };
            if source.owner != c.owner
                && (player.kind != PlayerKind::Major
                    || owner.team.is_some() && owner.team == player.team
                    || owner.kind != PlayerKind::FreeCities
                        && !(owner.met.contains(&source.owner) && player.met.contains(&c.owner))
                    || pressure_rejected(game, city, c, source.owner)
                    || alliance_no_pressure(game, c.owner, source.owner)
                    || ibrahim_blocks_pressure(game, c.owner, source.owner))
            {
                return;
            }
            let factor = DISTANCE_PRESSURE[distance as usize];
            let (mut local, emergency) = self.source_pressure(source_id, source, player);
            if self.dominance.dominates(source.owner, c.owner) {
                local = local * 125 / 100;
            }
            let value = local * factor / PRESSURE_SCALE + emergency;
            if value != 0 {
                *pressure.entry(source.owner).or_default() += value;
                record_source(source.owner, value);
            }
        };
        visit_population_pressure_cities(game, c.plot, owner.kind, apply_source);
        pressure
    }
}

pub fn loyalty_yield_percent(game: &Game, city: CityId) -> i32 {
    loyalty_penalty(game, city, -50)
}

pub fn loyalty_growth_percent(game: &Game, city: CityId) -> i32 {
    loyalty_penalty(game, city, -75)
}

fn loyalty_penalty(game: &Game, city: CityId, disloyal: i32) -> i32 {
    let units = game
        .cities
        .get(city)
        .map_or(MAX_LOYALTY, City::loyalty_units);
    if units <= 25 * LOYALTY_SCALE {
        -100
    } else if units <= 50 * LOYALTY_SCALE {
        disloyal
    } else if units <= 75 * LOYALTY_SCALE {
        -25
    } else {
        0
    }
}

pub(crate) fn change_loyalty(rules: &Ruleset, game: &mut Game, city: CityId, points: i32) {
    let protected = loyalty_immune(rules, game, city);
    add_loyalty_units(game, city, protected, points.saturating_mul(LOYALTY_SCALE));
}

pub(crate) fn change_loyalty_directly(game: &mut Game, city: CityId, points: i32) {
    add_loyalty_units(game, city, false, points.saturating_mul(LOYALTY_SCALE));
}

pub(crate) fn reset_loyalty(rules: &Ruleset, game: &mut Game, city: CityId, points: i32) {
    if loyalty_immune(rules, game, city) {
        fill_loyalty(game, city);
    } else if let Some(city) = game.cities.get_mut(city) {
        city.set_loyalty(points);
    }
}

fn add_loyalty_units(game: &mut Game, city: CityId, protected: bool, delta: i32) -> Option<i32> {
    if protected {
        fill_loyalty(game, city);
        return Some(MAX_LOYALTY);
    }
    let city = game.cities.get_mut(city)?;
    city.set_loyalty_units(city.loyalty_units().saturating_add(delta));
    Some(city.loyalty_units())
}

fn fill_loyalty(game: &mut Game, city: CityId) {
    game.cities.get_mut(city).unwrap().set_loyalty(100);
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

fn ordinary_revolt(rules: &Ruleset, game: &mut Game, city: CityId) -> Result<bool, String> {
    let protected = loyalty_immune(rules, game, city);
    if add_loyalty_units(game, city, protected, 0) != Some(0) {
        return Ok(false);
    }
    let transfer = crate::lifecycle::FreeCityTransfer::prepare(rules, game, city)?;
    commit_free_city_transfer(rules, game, city, transfer);
    Ok(true)
}

pub(super) fn commit_free_city_transfer(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    transfer: crate::lifecycle::FreeCityTransfer,
) {
    let state = game.cities.get(city).unwrap();
    let previous = state.owner;
    let occupation = state
        .occupied
        .then(|| owner_before_occupation(game, city, previous));
    transfer.apply_with_pre_transfer(rules, game, |game, owner| {
        crate::npc::free_cities::start_revolt(rules, game, city, owner);
    });
    let state = game.cities.get_mut(city).unwrap();
    state.set_loyalty(100);
    state.occupied = false;
    if let Some(occupied_from) = occupation {
        refresh_stock_grievance_occupation(game, previous, occupied_from);
    }
    settle_loyalty_city_loss(rules, game, previous);
}

pub(super) fn settle_loyalty_city_loss(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    if game.players.get(owner).is_some_and(|player| {
        player.cities.is_empty()
            && (player.units.is_empty()
                || player.kind == PlayerKind::Major && player.capital_identity.is_some())
            && !(matches!(player.kind, PlayerKind::CityState | PlayerKind::FreeCities))
    }) {
        crate::lifecycle::eliminate_player(rules, game, owner);
    }
}

enum LoyaltyTransfer {
    Revolt,
    Accession(DefectionIntent),
}

/// The city's Loyalty result fixes its destination before the owner finishes city turns.
pub(crate) struct PendingLoyaltyTransfer {
    city: CityId,
    owner: PlayerId,
    transfer: LoyaltyTransfer,
}

impl PendingLoyaltyTransfer {
    pub(crate) fn complete(self, rules: &Ruleset, game: &mut Game, events: &mut Vec<String>) {
        let Self {
            city,
            owner,
            transfer,
        } = self;
        if game
            .cities
            .get(city)
            .is_none_or(|c| c.owner != owner || c.loyalty_units() != 0)
            || game
                .players
                .get(owner)
                .is_none_or(|p| !p.cities.contains(&city))
        {
            return;
        }

        let result = match transfer {
            LoyaltyTransfer::Accession(intent) => {
                super::disposition::commit_loyalty_disposition(rules, game, city, intent, events)
                    .map(|()| {
                        Some(format!(
                            "City {} joined player {} at zero Loyalty",
                            city.0, intent.recipient.0
                        ))
                    })
            }
            LoyaltyTransfer::Revolt => ordinary_revolt(rules, game, city).map(|revolted| {
                revolted
                    .then(|| format!("City {} rebelled at the loyalty decision boundary", city.0))
            }),
        };
        match result {
            Ok(event) => events.extend(event),
            Err(error) => events.push(format!("City {} Loyalty transfer blocked: {error}", city.0)),
        }
    }
}

/// Apply and complete a standalone Loyalty tick using the city's projected Food balance.
pub fn settle_city_loyalty(rules: &Ruleset, game: &mut Game, id: CityId) -> Vec<String> {
    let mut events = Vec::new();
    if let Some(transfer) = apply_city_loyalty(rules, game, id, None) {
        transfer.complete(rules, game, &mut events);
    }
    events
}

/// Apply Loyalty after growth and borders, using the Food that funded growth.
pub(crate) fn record_city_loyalty_with_food(
    rules: &Ruleset,
    game: &mut Game,
    id: CityId,
    balance: FoodBalance,
) -> Option<PendingLoyaltyTransfer> {
    apply_city_loyalty(rules, game, id, Some(balance))
}

fn apply_city_loyalty(
    rules: &Ruleset,
    game: &mut Game,
    id: CityId,
    balance: Option<FoodBalance>,
) -> Option<PendingLoyaltyTransfer> {
    let city = game.cities.get(id)?;
    let owner = city.owner;
    let population = city.population;
    let kind = game.players.get(owner)?.kind;
    if !matches!(
        kind,
        PlayerKind::Major | PlayerKind::CityState | PlayerKind::FreeCities
    ) {
        return None;
    }
    if game.systems.diplomacy.defections.contains_key(&id) {
        return None;
    }
    let protected = loyalty_immune(rules, game, id);
    let mut contributions = Vec::new();
    let pressure = CitizenPressure::new(rules, game).for_city(id, |player, contribution| {
        if kind == PlayerKind::FreeCities && player != owner {
            contributions.push((player, contribution));
        }
    });
    let shared = LoyaltyFacts::new(game);
    if kind == PlayerKind::FreeCities {
        let rejections = game.systems.diplomacy.defection_rejections.get(&id);
        let eligible = |player| {
            game.players
                .get(player)
                .is_some_and(|p| p.kind == PlayerKind::Major)
                && !rejections.is_some_and(|players| players.contains(&player))
        };
        contributions.extend(
            governors::emissary_pressure_sources(game, id)
                .filter(|&player| eligible(player))
                .map(|player| (player, 2 * PRESSURE_SCALE)),
        );
        contributions.extend(
            crate::civilization::court_love::pressure_sources(
                rules,
                game,
                id,
                &shared.work_counts,
                10,
            )
            .filter(|&(player, _)| eligible(player))
            .map(|(player, count)| (player, i64::from(count) * PRESSURE_SCALE)),
        );
    }
    let direct = crate::civilization::court_love::recipient(rules, game, id, &pressure);
    let delta = if protected {
        0
    } else {
        let economy = if let Some(balance) = balance {
            LoyaltyEconomy::settled(rules, game, id, balance)
        } else {
            let facts =
                city_yield_facts(rules, game, id).expect("city exists during Loyalty settlement");
            LoyaltyEconomy::forecast(population, facts)
        };
        loyalty_breakdown_with_facts(
            rules,
            game,
            id,
            &shared,
            &pressure,
            economy,
            ungoverned_loyalty(rules, game, owner),
        )
        .total_units()
    };
    for (player, amount) in contributions {
        if let Some(total) = game
            .systems
            .diplomacy
            .free_city_pressure_units
            .get_mut(&id)
            .and_then(|totals| totals.get_mut(&player))
        {
            *total = total.saturating_add(amount).max(0);
        } else if amount > 0 {
            game.systems
                .diplomacy
                .free_city_pressure_units
                .entry(id)
                .or_default()
                .insert(player, amount);
        }
    }
    let loyalty = add_loyalty_units(game, id, protected, delta);
    if loyalty != Some(0) || delta == 0 {
        return None;
    }
    let transfer = if kind == PlayerKind::FreeCities {
        let recipient = free_city_defection_candidate(rules, game, id, owner)?;
        LoyaltyTransfer::Accession(DefectionIntent {
            recipient,
            previous_owner: owner,
            kind: DefectionKind::FreeCity,
        })
    } else if let Some(recipient) = direct {
        LoyaltyTransfer::Accession(DefectionIntent {
            recipient,
            previous_owner: owner,
            kind: DefectionKind::CourtOfLove,
        })
    } else {
        LoyaltyTransfer::Revolt
    };
    Some(PendingLoyaltyTransfer {
        city: id,
        owner,
        transfer,
    })
}

fn free_city_defection_candidate(
    _rules: &Ruleset,
    game: &Game,
    city: CityId,
    owner: PlayerId,
) -> Option<PlayerId> {
    let state = &game.systems.diplomacy;
    let rejections = state.defection_rejections.get(&city);

    let candidates =
        state
            .free_city_pressure_units
            .get(&city)?
            .iter()
            .filter(|&(&player, &amount)| {
                amount > 0
                    && player != owner
                    && game
                        .players
                        .get(player)
                        .is_some_and(|p| p.kind == PlayerKind::Major)
                    && !rejections.is_some_and(|players| players.contains(&player))
            });
    let (&player, &amount) = candidates.clone().max_by_key(|&(_, &amount)| amount)?;
    let unique = candidates
        .filter(|&(_, &other)| other == amount)
        .nth(1)
        .is_none();
    unique.then_some(player)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        congress::{ArmedKind, ArmedResult},
        content::stock_ruleset,
        culture::{Slot, Work, WorkKind},
        environment::{Age, PlayerEra},
        hex::Board,
        setup::{GameConfig, new_game},
    };

    const ATTACKER: PlayerId = PlayerId(0);
    const DEFENDER: PlayerId = PlayerId(1);
    const RIVAL: PlayerId = PlayerId(2);
    const FREE_CITIES: PlayerId = PlayerId(3);
    const OTHER_CITY_STATE: PlayerId = PlayerId(4);
    const CENTER: PlotId = PlotId(261);

    fn capture_fixture() -> (Ruleset, Game) {
        let rules = stock_ruleset();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                ..Default::default()
            },
        )
        .unwrap();
        game.board = Board::new(25, 21, false, Plot::default());
        game.players = Default::default();
        game.cities = Default::default();
        for kind in [
            PlayerKind::CityState,
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::FreeCities,
            PlayerKind::CityState,
        ] {
            game.players.insert(Player {
                alive: true,
                kind,
                ..Default::default()
            });
        }
        (rules, game)
    }

    fn city(game: &mut Game, owner: PlayerId, plot: PlotId, population: u32) -> CityId {
        let id = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            population,
            ..Default::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(id);
        let tile = game.board.get_mut(plot).unwrap();
        tile.city = Some(id);
        tile.owner = Some(owner);
        id
    }

    fn meet(game: &mut Game, source: PlayerId) {
        game.players.get_mut(ATTACKER).unwrap().met.insert(source);
        game.players.get_mut(source).unwrap().met.insert(ATTACKER);
    }

    fn capture_result(rules: &Ruleset, game: &Game, target: CityId) -> i32 {
        hypothetical_capture_loyalty_q8(rules, game, ATTACKER, target).unwrap()
    }

    #[test]
    fn loyalty_garrisons_follow_live_residents_and_preserve_domain_rules() {
        use crate::{
            model::{CivilizationKind, GovernmentKind, PlayerCivilization, PolicyKind, UnitKind},
            research::membership::CivicId,
        };

        let (rules, mut game) = capture_fixture();
        game.units = Default::default();
        let owner = game.players.get_mut(DEFENDER).unwrap();
        owner.civilization = Some(PlayerCivilization::Major(CivilizationKind::Zulu));
        owner.leader = Some(LeaderKind::Shaka);
        owner.government = Some(GovernmentKind::Chiefdom);
        owner.civics.insert(CivicId::EarlyEmpire);
        owner.policies.insert(PolicyKind::Limitanei);
        let target = city(&mut game, DEFENDER, CENTER, 1);
        game.cities.get_mut(target).unwrap().occupied = true;
        let unit = game.units.insert(Unit {
            owner: DEFENDER,
            plot: PlotId(CENTER.0 + 1),
            kind: UnitKind::Galley,
            ..Default::default()
        });
        let source_effects = |game: &Game| {
            let out = loyalty_breakdown(&rules, game, target);
            (out.occupation, out.civilization, out.policy)
        };

        assert_eq!(source_effects(&game), (-5, 0, 0));
        game.units.get_mut(unit).unwrap().plot = CENTER;
        assert_eq!(source_effects(&game), (-5, 3, 0));
        game.units.get_mut(unit).unwrap().kind = UnitKind::Warrior;
        assert_eq!(source_effects(&game), (0, 3, 2));
        game.units.get_mut(unit).unwrap().owner = RIVAL;
        assert_eq!(source_effects(&game), (-5, 0, 0));
        game.cities.get_mut(target).unwrap().occupied = false;
        game.units.get_mut(unit).unwrap().owner = DEFENDER;
        assert_eq!(source_effects(&game), (0, 3, 2));
    }

    #[test]
    fn sparse_population_pressure_matches_rings_at_map_edges_and_radius_boundary() {
        let (_, mut game) = capture_fixture();
        let target = PlotId(250);
        let center = city(&mut game, DEFENDER, target, 1);
        let east_boundary = city(&mut game, DEFENDER, PlotId(260), 1);
        city(&mut game, RIVAL, PlotId(261), 1);
        city(&mut game, RIVAL, PlotId(264), 1);
        let west_boundary = city(&mut game, RIVAL, PlotId(265), 1);
        let west_neighbor = city(&mut game, RIVAL, PlotId(274), 1);
        let north_boundary = city(&mut game, RIVAL, PlotId(0), 1);
        city(&mut game, RIVAL, PlotId(26), 1);
        let detached = city(&mut game, DEFENDER, PlotId(251), 1);
        game.board.get_mut(PlotId(251)).unwrap().city = None;

        for wrap_x in [false, true] {
            game.board.wrap_x = wrap_x;
            for target in [target, PlotId(0), PlotId(26), PlotId(500), PlotId(524)] {
                let mut expected = Vec::new();
                visit_pressure_cities(&game, target, |id, _, distance| {
                    expected.push((id, distance));
                });
                let mut actual = Vec::new();
                visit_population_pressure_cities(
                    &game,
                    target,
                    PlayerKind::Major,
                    |id, _, distance| actual.push((id, distance)),
                );
                expected.sort_unstable();
                actual.sort_unstable();
                assert_eq!(actual, expected, "target {target:?}, wrapping {wrap_x}");
                assert!(!actual.iter().any(|&(id, _)| id == detached));
                if target == PlotId(250) {
                    assert!(actual.contains(&(center, 0)));
                    assert!(actual.contains(&(east_boundary, 10)));
                    assert!(actual.contains(&(north_boundary, 10)));
                    assert_eq!(actual.contains(&(west_boundary, 10)), wrap_x);
                    assert_eq!(actual.contains(&(west_neighbor, 1)), wrap_x);
                }
            }
        }
    }

    #[test]
    fn citizen_pressure_interpolates_between_equal_and_triple_pressure() {
        for (own, foreign, expected) in [
            (0, 0, 0),
            (14, 14, 0),
            (20, 15, 840),
            (40, 29, 960),
            (29, 10, 4860),
            (30, 10, 5120),
            (1, 0, 5120),
            (-1, 0, 5120),
            (-1, 1, 0),
            (-32, -11, 0),
            (256, 153, 1720),
        ] {
            assert_eq!(population_loyalty_units(own, foreign), expected);
            assert_eq!(population_loyalty_units(foreign, own), -expected);
        }
    }

    #[test]
    fn hypothetical_capture_uses_the_center_and_checks_foreign_eligibility() {
        let (rules, mut game) = capture_fixture();
        let target = city(&mut game, DEFENDER, CENTER, 1);
        city(&mut game, DEFENDER, PlotId(CENTER.0 + 1), 10);
        city(&mut game, OTHER_CITY_STATE, PlotId(CENTER.0 + 2), 99);
        city(&mut game, FREE_CITIES, PlotId(CENTER.0 + 3), 99);
        meet(&mut game, OTHER_CITY_STATE);
        assert_eq!(capture_result(&rules, &game, target), 40 * LOYALTY_SCALE);

        meet(&mut game, DEFENDER);
        assert_eq!(capture_result(&rules, &game, target), 0);
        for id in [ATTACKER, DEFENDER] {
            game.players.get_mut(id).unwrap().team = Some(1);
        }
        assert_eq!(capture_result(&rules, &game, target), 40 * LOYALTY_SCALE);
        game.players.get_mut(DEFENDER).unwrap().team = None;
        game.systems
            .diplomacy
            .defection_rejections
            .insert(target, [DEFENDER].into());
        assert_eq!(capture_result(&rules, &game, target), 40 * LOYALTY_SCALE);

        assert_eq!(
            hypothetical_capture_loyalty_q8(&rules, &game, DEFENDER, target),
            None
        );
        game.players.get_mut(ATTACKER).unwrap().alive = false;
        assert_eq!(
            hypothetical_capture_loyalty_q8(&rules, &game, ATTACKER, target),
            None
        );
    }

    #[test]
    fn hypothetical_capture_keeps_actual_capital_age_project_and_dominance() {
        let (rules, mut game) = capture_fixture();
        let target = city(&mut game, DEFENDER, CENTER, 2);
        city(&mut game, RIVAL, PlotId(CENTER.0 + 1), 3);
        meet(&mut game, RIVAL);
        game.players.get_mut(DEFENDER).unwrap().capital = Some(target);
        game.cities.get_mut(target).unwrap().production =
            Some(Production::Project(ProjectKind::BreadAndCircuses));
        game.systems.environment.eras.insert(
            DEFENDER,
            PlayerEra {
                age: Age::Dark,
                ..Default::default()
            },
        );
        assert_eq!(capture_result(&rules, &game, target), 7_300);

        game.systems
            .culture
            .cultural_dominance
            .insert(RIVAL, [ATTACKER].into());
        assert_eq!(capture_result(&rules, &game, target), 7_300);
        game.systems
            .culture
            .cultural_dominance
            .insert(RIVAL, [DEFENDER].into());
        assert_eq!(capture_result(&rules, &game, target), 6_360);

        game.systems.culture.cultural_dominance.clear();
        game.players.get_mut(DEFENDER).unwrap().capital = None;
        assert_eq!(capture_result(&rules, &game, target), 4_240);
    }

    #[test]
    fn hypothetical_capture_preserves_repeated_wrapped_citizen_pressure() {
        let (rules, mut game) = capture_fixture();
        game.board = Board::new(5, 1, true, Plot::default());
        let target = city(&mut game, DEFENDER, PlotId(2), 1);
        city(&mut game, RIVAL, PlotId(0), 1);
        meet(&mut game, RIVAL);

        assert_eq!(capture_result(&rules, &game, target), 7_900);
        game.board.wrap_x = false;
        assert_eq!(capture_result(&rules, &game, target), 5_760);
    }

    #[test]
    fn hypothetical_capture_keeps_signed_pressure_at_distance_ten() {
        let (rules, mut game) = capture_fixture();
        let target = city(&mut game, DEFENDER, CENTER, 1);
        city(&mut game, RIVAL, PlotId(CENTER.0 + 5), 2);
        city(&mut game, FREE_CITIES, PlotId(CENTER.0 + 10), 99);
        meet(&mut game, RIVAL);
        assert_eq!(capture_result(&rules, &game, target), 20 * LOYALTY_SCALE);

        game.systems.congress.emergency_results.push(ArmedResult {
            kind: ArmedKind::Nuclear,
            target: DEFENDER,
            city: target,
            restored_owner: DEFENDER,
            members: [FREE_CITIES].into(),
            contributors: Default::default(),
            members_won: false,
        });
        assert_eq!(capture_result(&rules, &game, target), 40 * LOYALTY_SCALE);
    }

    #[test]
    fn hypothetical_capture_reads_assigned_governors_at_the_center_and_distance_ten() {
        let (rules, mut game) = capture_fixture();
        let target = city(&mut game, DEFENDER, CENTER, 1);
        let host = city(&mut game, OTHER_CITY_STATE, PlotId(CENTER.0 + 10), 99);
        game.players
            .get_mut(RIVAL)
            .unwrap()
            .governors
            .push(Governor {
                city: Some(host),
                promotions: [Promotion::Emissary].into(),
                established_turn: game.turn + 5,
                ..Governor::new(GovernorKind::Amani)
            });
        assert_eq!(capture_result(&rules, &game, target), 38 * LOYALTY_SCALE);

        game.players
            .get_mut(ATTACKER)
            .unwrap()
            .governors
            .push(Governor {
                city: Some(target),
                promotions: [Promotion::GarrisonCommander].into(),
                established_turn: game.turn + 5,
                ..Governor::new(GovernorKind::Victor)
            });
        assert_eq!(capture_result(&rules, &game, target), 42 * LOYALTY_SCALE);

        game.cities.get_mut(target).unwrap().liberator = Some(RIVAL);
        assert_eq!(capture_result(&rules, &game, target), 44 * LOYALTY_SCALE);
    }

    #[test]
    fn hypothetical_capture_checks_contact_and_source_rejection_for_court_of_love() {
        let (rules, mut game) = capture_fixture();
        let target = city(&mut game, DEFENDER, CENTER, 1);
        let source = city(&mut game, DEFENDER, PlotId(CENTER.0 + 10), 99);
        game.players.get_mut(DEFENDER).unwrap().leader = Some(LeaderKind::Eleanor);
        for (city, index) in [(target, 0), (source, 0), (source, 1), (source, 2)] {
            game.systems.culture.works.push(Work {
                name: "Great Work".into(),
                creator: "Writer".into(),
                kind: WorkKind::Writing,
                era: Era::Classical,
                origin: DEFENDER,
                location: Slot {
                    city,
                    owner: crate::model::BuildingKind::Amphitheater.into(),
                    index,
                }
                .into(),
            });
        }
        game.systems.culture.destroyed_works.insert(3);
        assert_eq!(capture_result(&rules, &game, target), 40 * LOYALTY_SCALE);

        meet(&mut game, DEFENDER);
        assert_eq!(capture_result(&rules, &game, target), 38 * LOYALTY_SCALE);

        game.systems
            .diplomacy
            .defection_rejections
            .insert(source, [DEFENDER].into());
        assert_eq!(capture_result(&rules, &game, target), 40 * LOYALTY_SCALE);
    }
}
