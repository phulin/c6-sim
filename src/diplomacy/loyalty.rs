use super::*;
use crate::{
    city_economy::{FoodBalance, HappinessLevel},
    hex::Hex,
    modifier::{
        Adjustments, CityPolicyEffect, CityPolicyLoyaltyFacts, WonderChannel, city_modifiers,
        city_policy_effects_with_loyalty_facts,
    },
    ordinary_content::{
        CityCondition, LoyaltyWonderArea, PolicyEffect, city_condition,
        city_infrastructure_loyalty, loyalty_immune, loyalty_wonder_areas, ungoverned_loyalty,
    },
    query::{self, CityYieldFacts, city_yield_facts, owner_city_yield_facts},
    rules::{AttackMode, Domain, UnitAcquisition, UnitClass},
};
use std::{cell::OnceCell, cmp::Reverse, collections::BTreeSet};

const LOYALTY_SCALE: i32 = City::LOYALTY_SCALE;
const MAX_LOYALTY: i32 = City::MAX_LOYALTY_UNITS;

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
    grievance_totals: OnceCell<BTreeMap<(PlayerId, PlayerId), i64>>,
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
        let diplomacy = &game.systems.diplomacy;
        let totals = self.grievance_totals.get_or_init(|| {
            let mut totals = BTreeMap::new();
            for g in &diplomacy.grievances {
                *totals.entry((g.victim, g.offender)).or_default() += i64::from(g.remaining);
            }
            totals
        });
        let total = |victim, offender| totals.get(&(victim, offender)).copied().unwrap_or_default();
        let net = total(city.founder, city.owner) - total(city.owner, city.founder);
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
    let garrison = city_condition(rules, game, city, &CityCondition::<Key>::Garrison);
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
                    .filter_map(|d| rules.districts.get(&d.kind))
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
        occupation: if c.occupied && !garrison { -5 } else { 0 },
        founder_grievances: whole_grievances,
        founder_grievances_fraction: grievances - whole_grievances * LOYALTY_SCALE,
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
        governor_auras: governors::governor_loyalty_auras(rules, game, city),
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
const PRESSURE_SCALE: i64 = 256;

/// Signed citizen pressure in units of 1/256, grouped by source owner.
pub fn citizen_pressure(rules: &Ruleset, game: &Game, city: CityId) -> BTreeMap<PlayerId, i64> {
    CitizenPressure::new(rules, game).for_city(city, |_, _| {})
}

struct CitizenPressure<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    dominance: crate::culture::DominanceFacts<'a>,
    owner_factors: BTreeMap<PlayerId, (i64, i64)>,
    source_factors: BTreeMap<CityId, (i64, i64)>,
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

    fn source_pressure(&mut self, id: CityId, source: &City, player: &Player) -> (i64, i64) {
        // Single-city queries fill these entries only for eligible nearby sources.
        *self.source_factors.entry(id).or_insert_with(|| {
            let (age, emergency) = *self.owner_factors.entry(source.owner).or_insert_with(|| {
                let age = crate::environment::loyalty_pressure_multiplier(self.game, source.owner);
                let emergency =
                    crate::congress::emergency_loyalty_pressure_delta(self.game, source.owner);
                (
                    i64::from(age) * PRESSURE_SCALE / 100,
                    i64::from(emergency) * PRESSURE_SCALE,
                )
            });
            let capital = PRESSURE_SCALE * i64::from(player.capital == Some(id));
            let project = crate::production::district_projects::loyalty_pressure_units(
                self.rules, self.game, id,
            );
            (
                (age + capital + project) * i64::from(source.population),
                emergency,
            )
        })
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
        let rejections = game.systems.diplomacy.defection_rejections.get(&city);
        let geometry = game.board.geometry();
        let Some(center) = geometry.hex(c.plot) else {
            return BTreeMap::new();
        };
        let mut pressure = BTreeMap::new();
        let mut visit = |hex: Hex| {
            // Native horizontal wrapping skips exact negative multiples of the map width.
            let column = i64::from(hex.q) + i64::from(hex.r.div_euclid(2));
            if game.board.wrap_x && column < 0 && column % i64::from(game.board.width) == 0 {
                return;
            }
            let Some(plot) = geometry.id_at(hex) else {
                return;
            };
            let Some(source_id) = game.board.get(plot).and_then(|p| p.city) else {
                return;
            };
            let Some(source) = game.cities.get(source_id) else {
                return;
            };
            let Some(player) = game.players.get(source.owner).filter(|p| p.alive) else {
                return;
            };
            if source.owner != c.owner
                && (player.kind != PlayerKind::Major
                    || owner.team.is_some() && owner.team == player.team
                    || owner.kind != PlayerKind::FreeCities
                        && !(owner.met.contains(&source.owner) && player.met.contains(&c.owner))
                    || c.liberator == Some(source.owner)
                    || rejections.is_some_and(|r| r.contains(&source.owner))
                    || alliance_no_pressure(game, c.owner, source.owner)
                    || ibrahim_blocks_pressure(game, c.owner, source.owner))
            {
                return;
            }
            let distance = geometry.distance(c.plot, plot).unwrap();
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
        visit(center);
        // Walk each unwrapped ring before resolving plots. Narrow maps may visit the
        // same plot more than once, with its wrapped distance on every visit.
        const CORNERS: [usize; 6] = [5, 3, 1, 2, 0, 4];
        const EDGES: [usize; 6] = [3, 1, 5, 0, 4, 2];
        for radius in 1..DISTANCE_PRESSURE.len() as i32 {
            for (corner, edge) in CORNERS.into_iter().zip(EDGES) {
                let corner = Hex::DIRECTIONS[corner];
                let mut hex = Hex {
                    q: center.q + radius * corner.q,
                    r: center.r + radius * corner.r,
                };
                for _ in 0..radius {
                    visit(hex);
                    hex = hex.neighbor(edge);
                }
            }
        }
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

pub(super) fn ordinary_revolt(rules: &Ruleset, game: &mut Game, id: CityId) -> bool {
    let protected = loyalty_immune(rules, game, id);
    if add_loyalty_units(game, id, protected, 0) != Some(0) {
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
        reset_loyalty(rules, game, id, 100);
        game.cities.get_mut(id).unwrap().occupied = false;
        settle_loyalty_city_loss(rules, game, owner);
        spawn_free_city_defenders(rules, game, id, owner);
        true
    } else {
        false
    }
}

pub(super) fn settle_loyalty_city_loss(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    if game.players.get(owner).is_some_and(|player| {
        player.cities.is_empty()
            && (player.units.is_empty()
                || player.kind == PlayerKind::Major && player.capital_identity.is_some())
    }) {
        crate::lifecycle::eliminate_player(rules, game, owner);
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

enum LoyaltyTransfer {
    Revolt,
    InvalidCourtOffer,
    Offer(DefectionIntent),
}

/// The city's Loyalty result fixes its destination before the owner finishes city turns.
pub(crate) struct PendingLoyaltyTransfer {
    city: CityId,
    owner: PlayerId,
    transfer: LoyaltyTransfer,
}

impl PendingLoyaltyTransfer {
    pub(crate) fn complete(self, rules: &Ruleset, game: &mut Game) -> Option<String> {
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
            return None;
        }
        match transfer {
            LoyaltyTransfer::Offer(intent) => {
                if intent.kind == DefectionKind::CourtOfLove {
                    game.systems
                        .diplomacy
                        .free_city_pressure_units
                        .remove(&city);
                }
                game.systems.diplomacy.defections.insert(city, intent);
                (intent.kind == DefectionKind::CourtOfLove)
                    .then(|| format!("City {} rebelled at the loyalty decision boundary", city.0))
            }
            LoyaltyTransfer::Revolt => ordinary_revolt(rules, game, city)
                .then(|| format!("City {} rebelled at the loyalty decision boundary", city.0)),
            LoyaltyTransfer::InvalidCourtOffer => ordinary_revolt(rules, game, city).then(|| {
                format!(
                    "City {} became a Free City after its accession offer became invalid",
                    city.0
                )
            }),
        }
    }
}

/// Apply and complete a standalone Loyalty tick using the city's projected Food balance.
pub fn settle_city_loyalty(rules: &Ruleset, game: &mut Game, id: CityId) -> Vec<String> {
    apply_city_loyalty(rules, game, id, None)
        .and_then(|pending| pending.complete(rules, game))
        .into_iter()
        .collect()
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
    if let Some(intent) = game.systems.diplomacy.defections.get(&id).copied() {
        if valid_defection(rules, game, id, &intent) {
            return None;
        }
        // An invalid Court offer has already committed the rebellion.
        let fallback = intent.kind == DefectionKind::CourtOfLove
            && owner == intent.previous_owner
            && city.loyalty_units() == 0
            && !loyalty_immune(rules, game, id);
        game.systems.diplomacy.defections.remove(&id);
        if fallback {
            return Some(PendingLoyaltyTransfer {
                city: id,
                owner,
                transfer: LoyaltyTransfer::InvalidCourtOffer,
            });
        }
    }
    let protected = loyalty_immune(rules, game, id);
    let mut contributions = Vec::new();
    let pressure = CitizenPressure::new(rules, game).for_city(id, |player, contribution| {
        if kind == PlayerKind::FreeCities && player != owner {
            contributions.push((player, contribution));
        }
    });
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
            &LoyaltyFacts::new(game),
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
        let recipient = free_city_defection_candidate(game, id, owner)?;
        LoyaltyTransfer::Offer(DefectionIntent {
            recipient,
            previous_owner: owner,
            kind: DefectionKind::FreeCity,
        })
    } else if let Some(recipient) = direct {
        LoyaltyTransfer::Offer(DefectionIntent {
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

fn free_city_defection_candidate(game: &Game, city: CityId, owner: PlayerId) -> Option<PlayerId> {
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
                        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
                    && !rejections.is_some_and(|players| players.contains(&player))
            });
    let (&player, &amount) = candidates.clone().max_by_key(|&(_, &amount)| amount)?;
    let unique = candidates
        .filter(|&(_, &other)| other == amount)
        .nth(1)
        .is_none();
    unique.then_some(player)
}

pub(super) fn heal_moksha_units(game: &mut Game) {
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
            let pressure = citizen_pressure.for_city(id, |_, _| {});
            let economy = LoyaltyEconomy::forecast(game.cities.get(id).unwrap().population, facts);
            (
                id,
                loyalty_breakdown_with_facts(
                    rules, game, id, &shared, &pressure, economy, ungoverned,
                ),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::population_loyalty_units;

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
}
