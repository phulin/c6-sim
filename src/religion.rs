//! Religion founding, beliefs, and conversion. See `docs/culture.md#religion`.
mod apostle_decisions;
mod beliefs;
mod choices;
mod effects;
mod founding;
mod promotions;
mod purchase;
use crate::lifecycle::remove_unit;
use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
pub(crate) use apostle_decisions::ApostleDecisionPlan;
use beliefs::definition;
pub(crate) use beliefs::pantheon_adjacency_modifiers;
pub use beliefs::{Belief, Category, beliefs, install_rules, unsupported_beliefs};
pub(crate) use beliefs::{
    add_follower_trade_yields, great_person_points, housing_sources, represented_religions,
};
pub(crate) use choices::Choices;
pub use choices::Scope as DecisionScope;
pub use effects::*;
pub(crate) use founding::{FoundReligionPlan, PantheonPlan};
pub(crate) use promotions::unacquired_promotion_choices;
pub(crate) use promotions::{
    ApostlePromotionPlan, CondemnPlan, HeathenConversionPlan, prepare_condemn,
};
pub use promotions::{apostle_promotions, promotion_choices};
use purchase::PurchaseKind;
pub(crate) use purchase::{PurchasePlan, apply_purchase, prepare_purchase};
pub use purchase::{purchase_allowed, purchase_cost};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
/// Public-rule source facts used by conversion rewards and diplomatic consequences.
/// Passive includes population/founding and anonymous pressure imports: no invented actor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConversionSource {
    Passive,
    Spread,
    RemoveHeresy,
    TheologicalCombat,
    Condemn,
    Ability,
    MilitaryCapture { during_war: bool },
}
impl ConversionSource {
    /// Independent profile: attributable religious/ability conversions qualify;
    /// anonymous pressure and military condemnation do not earn Fez rewards.
    pub(crate) fn qualifies_for_fez(self) -> bool {
        !matches!(self, Self::Passive | Self::Condemn)
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub inquisitions: BTreeSet<ReligionId>,
    pub converted: BTreeSet<(ReligionId, CityId)>,
    #[serde(default)]
    pub dar_e_mehr_since: BTreeMap<CityId, Era>,
    #[serde(default)]
    pub surviving_dar_e_mehr: BTreeSet<CityId>,
    #[serde(default)]
    pub promotion_choices: BTreeMap<UnitId, Vec<String>>,
    #[serde(default)]
    pub promotion_cycle: BTreeMap<PlayerId, BTreeSet<String>>,
    #[serde(default)]
    pub purchase_counts: BTreeMap<PlayerId, BTreeMap<String, u32>>,
    #[serde(default)]
    pub indulgence_cities: BTreeSet<(UnitId, CityId)>,
    #[serde(default)]
    pub secular_pressure: BTreeMap<CityId, i32>,
    #[serde(default)]
    pub population: BTreeMap<CityId, u32>,
    /// The last majority religion persists while a city has no majority.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub last_majority: BTreeMap<CityId, ReligionId>,
    #[serde(default)]
    pub fractional_pressure: BTreeMap<CityId, BTreeMap<ReligionId, i32>>,
    /// Remainders below one hundredth of pressure, with Game Speed as denominator.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub city_pressure_remainder: BTreeMap<CityId, BTreeMap<ReligionId, u32>>,
    #[serde(default)]
    pub extra_promotions: BTreeMap<UnitId, u32>,
    #[serde(default)]
    pub initialized_units: BTreeSet<UnitId>,
    #[serde(default)]
    pub wonder_rewards: BTreeSet<String>,
    #[serde(default)]
    pub pending_unit_grants: Vec<PendingReligiousUnit>,
}

pub(crate) fn unit_removed(game: &mut Game, unit: UnitId) {
    let state = &mut game.systems.religion;
    state.promotion_choices.remove(&unit);
    state.extra_promotions.remove(&unit);
    state.initialized_units.remove(&unit);
    state.indulgence_cities.retain(|(id, _)| *id != unit);
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Promote {
        apostle: UnitId,
        promotion: String,
    },
    ConvertBarbarians {
        apostle: UnitId,
    },
    Condemn {
        military: UnitId,
        religious: UnitId,
    },
    SelectPantheon {
        belief: String,
    },
    Found {
        prophet: UnitId,
        city: CityId,
        name: String,
        /// Additional founding belief: founder, worship, or enhancer category.
        #[serde(alias = "founder")]
        additional_belief: String,
        follower: String,
    },
    Evangelize {
        apostle: UnitId,
        belief: String,
    },
    LaunchInquisition {
        apostle: UnitId,
    },
    Spread {
        unit: UnitId,
        city: CityId,
    },
    RemoveHeresy {
        unit: UnitId,
        city: CityId,
    },
    Heal {
        guru: UnitId,
    },
    TheologicalCombat {
        attacker: UnitId,
        defender: UnitId,
    },
    Purchase {
        city: CityId,
        kind: String,
    },
}
/// Canonical worship building selected by the religion's original founder.
/// Ownership of a city or the founder's current empire majority does not alter it.
pub fn founded_worship_building<'a>(
    rules: &Ruleset,
    game: &'a Game,
    founder: PlayerId,
) -> Option<&'a str> {
    game.world
        .religions
        .iter()
        .find(|(_, religion)| religion.founder == founder)?
        .1
        .beliefs
        .iter()
        .find(|key| {
            definition(key).is_some_and(|belief| belief.category == Category::Worship)
                && rules.buildings.contains_key(*key)
        })
        .map(String::as_str)
}
fn has(game: &Game, religion: ReligionId, key: &str) -> bool {
    game.world
        .religions
        .get(religion)
        .is_some_and(|r| r.beliefs.contains(key))
}

/// Pantheon founding cost in hundredths of Faith for a resolved Game Speed percentage.
pub fn pantheon_faith_cost(speed_percent: u32) -> i32 {
    let whole_faith = (25 * i64::from(speed_percent) / 100).clamp(1, i64::from(i32::MAX / 100));
    whole_faith as i32 * 100
}

fn available(rules: &Ruleset, game: &Game, key: &str, category: Category) -> bool {
    rules.beliefs.contains_key(key)
        && definition(key).is_some_and(|b| b.category == category)
        && !game
            .world
            .religions
            .iter()
            .any(|(_, r)| r.beliefs.contains(key))
        && !game
            .players
            .iter()
            .any(|(_, p)| p.pantheon.as_deref() == Some(key))
}
pub fn majority(city: &City) -> Option<ReligionId> {
    majority_at_population(city, city.population)
}

fn majority_at_population(city: &City, population: u32) -> Option<ReligionId> {
    city.religion_followers
        .iter()
        .find_map(|(&id, &n)| (n > population / 2).then_some(id))
}

fn empire_cities(game: &Game, actor: PlayerId) -> impl Iterator<Item = &City> {
    game.players
        .get(actor)
        .into_iter()
        .flat_map(|player| &player.cities)
        .filter_map(|id| game.cities.get(*id))
        .filter(move |city| city.owner == actor)
}

/// Faith followed by strictly more than half of the player's currently owned cities.
/// Separate from founded faith and from an individual religious unit's faith.
pub fn empire_majority(game: &Game, actor: PlayerId) -> Option<ReligionId> {
    let mut counts = BTreeMap::new();
    let mut total = 0;
    for city in empire_cities(game, actor) {
        total += 1;
        if let Some(religion) = majority(city) {
            *counts.entry(religion).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .find_map(|(religion, n)| (n > total / 2).then_some(religion))
}

pub(crate) fn has_empire_majority(game: &Game, actor: PlayerId, faith: ReligionId) -> bool {
    let mut matching = 0;
    let mut total = 0;
    for city in empire_cities(game, actor) {
        total += 1;
        matching += usize::from(majority(city) == Some(faith));
    }
    matching > total / 2
}

fn near(game: &Game, a: PlotId, b: PlotId, radius: u32) -> bool {
    game.board.distance(a, b).is_some_and(|n| n <= radius)
}
fn city_center_in_reach(actor: PlayerId, city_owner: PlayerId, distance: Option<u32>) -> bool {
    distance == Some(1) || (distance == Some(0) && city_owner == actor)
}
fn district_is(rules: &Ruleset, key: &str, base: &str) -> bool {
    crate::civilization::is_kind(rules, crate::civilization::ContentKind::District, key, base)
}
fn building(rules: &Ruleset, game: &Game, city: CityId, key: &str) -> bool {
    game.cities.get(city).is_some_and(|c| {
        c.districts.iter().any(|id| {
            game.districts.get(*id).is_some_and(|d| {
                crate::production::district_operational(d)
                    && d.operating_buildings().any(|actual| {
                        crate::civilization::is_kind(
                            rules,
                            crate::civilization::ContentKind::Building,
                            actual,
                            key,
                        )
                    })
            })
        })
    })
}
fn holy_site(rules: &Ruleset, game: &Game, city: CityId) -> bool {
    game.cities.get(city).is_some_and(|c| {
        c.districts.iter().any(|id| {
            game.districts.get(*id).is_some_and(|d| {
                district_is(rules, &d.kind, "holy_site")
                    && crate::production::district_operational(d)
            })
        })
    })
}
pub(crate) fn religious_kind(kind: &str) -> bool {
    matches!(kind, "apostle" | "missionary" | "inquisitor" | "guru")
}

fn theological_attacker_ready(unit: &Unit) -> bool {
    matches!(unit.kind.as_str(), "apostle" | "inquisitor")
        && unit.hp > 0
        && unit.attacks_remaining > 0
        && !unit.movement.is_empty()
        && unit.religion.is_some()
}

fn theological_engagement(
    attacker: &Unit,
    defender_owner: PlayerId,
    defender_kind: &str,
    defender_hp: i32,
    defender_embarked: bool,
    edge_price: impl FnOnce() -> Option<crate::MovementPoints>,
) -> bool {
    attacker.owner != defender_owner
        && religious_kind(defender_kind)
        && defender_hp > 0
        && !(attacker.embarked && defender_embarked)
        && edge_price().is_some_and(|price| price <= attacker.movement)
}

fn theological_sanctuary(rules: &Ruleset, game: &Game, actor: PlayerId, tile: &Plot) -> bool {
    tile.city
        .and_then(|id| game.cities.get(id))
        .is_some_and(|c| c.owner != actor)
        || tile
            .district
            .and_then(|id| game.districts.get(id))
            .is_some_and(|d| {
                district_is(rules, &d.kind, "encampment")
                    && game.cities.get(d.city).is_some_and(|c| c.owner != actor)
            })
}

fn unit<'a>(
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
    kind: Option<&str>,
) -> Result<&'a Unit, String> {
    game.units
        .get(id)
        .filter(|u| u.owner == actor && u.hp > 0 && kind.is_none_or(|k| u.kind == k))
        .ok_or_else(|| "owned living religious unit required".into())
}

fn living_major(game: &Game, actor: PlayerId) -> Result<&Player, &'static str> {
    game.players
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
        .ok_or("living major player required")
}

#[derive(Clone, Copy)]
pub(crate) enum SpreadKind {
    Spread,
    RemoveHeresy,
}

fn charged_religious_unit(unit: &Unit) -> bool {
    unit.religion.is_some() && unit.charges > 0 && !unit.movement.is_empty()
}

impl SpreadKind {
    fn permits(
        self,
        unit: &Unit,
        actor: PlayerId,
        city_owner: PlayerId,
        distance: Option<u32>,
    ) -> bool {
        let allowed = match self {
            Self::Spread => matches!(unit.kind.as_str(), "missionary" | "apostle"),
            Self::RemoveHeresy => unit.kind == "inquisitor" && city_owner == actor,
        };
        allowed && charged_religious_unit(unit) && city_center_in_reach(actor, city_owner, distance)
    }
}

pub(crate) struct SpreadPlan {
    unit: UnitId,
    city: CityId,
    religion: ReligionId,
    kind: SpreadKind,
}

pub(crate) fn prepare_spread(
    game: &Game,
    actor: PlayerId,
    unit_id: UnitId,
    city: CityId,
    kind: SpreadKind,
) -> Result<SpreadPlan, String> {
    let p = living_major(game, actor)?;
    let u = unit(game, actor, unit_id, None)?;
    let c = game.cities.get(city).ok_or("unknown city")?;
    let religion = u
        .religion
        .filter(|_| {
            p.visible.contains(&c.plot)
                && kind.permits(u, actor, c.owner, game.board.distance(u.plot, c.plot))
        })
        .ok_or("visible city in reach and religious charge required")?;
    Ok(SpreadPlan {
        unit: unit_id,
        city,
        religion,
        kind,
    })
}

pub(crate) struct HealPlan {
    guru: UnitId,
    targets: Vec<UnitId>,
}

pub(crate) fn prepare_heal(game: &Game, actor: PlayerId, guru: UnitId) -> Result<HealPlan, String> {
    living_major(game, actor)?;
    let unit = unit(game, actor, guru, Some("guru"))?;
    let requirements = "guru requires charge and nearby damaged unit of same religion";
    let faith = unit
        .religion
        .filter(|_| charged_religious_unit(unit))
        .ok_or(requirements)?;
    let mut targets = Vec::new();
    let mut damaged = false;
    for (id, target) in game.units.iter() {
        if target.religion == Some(faith)
            && friendly_religious(game, actor, target.owner, &target.kind)
            && near(game, unit.plot, target.plot, 1)
        {
            damaged |= target.hp < 100;
            targets.push(id);
        }
    }
    if !damaged {
        return Err(requirements.into());
    }
    Ok(HealPlan { guru, targets })
}

impl HealPlan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        for id in self.targets {
            let target = game.units.get_mut(id).unwrap();
            target.hp = (target.hp + 40).min(100);
        }
        charge(rules, game, self.guru);
        vec!["religion command completed".into()]
    }
}

struct TheologicalCombatant {
    unit: UnitId,
    owner: PlayerId,
    plot: PlotId,
    religion: ReligionId,
    martyr: bool,
}

pub(crate) struct TheologicalCombatPlan {
    attacker: TheologicalCombatant,
    defender: TheologicalCombatant,
}

pub(crate) fn prepare_theological_combat(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    attacker: UnitId,
    defender: UnitId,
) -> Result<TheologicalCombatPlan, String> {
    let p = living_major(game, actor)?;
    let a = unit(game, actor, attacker, None)?;
    let b = game.units.get(defender).ok_or("unknown defender")?;
    if !theological_attacker_ready(a)
        || !p.visible.contains(&b.plot)
        || b.religion.is_none()
        || a.religion == b.religion
        || crate::diplomacy::alliance_no_religious_pressure(game, a.owner, b.owner)
        || game
            .board
            .get(b.plot)
            .is_some_and(|tile| theological_sanctuary(rules, game, actor, tile))
        || !theological_engagement(a, b.owner, &b.kind, b.hp, b.embarked, || {
            crate::query::movement::direct_terrain_price(rules, game, attacker, b.plot)
        })
    {
        return Err(
            "reachable visible opposing religious unit and ready apostle or inquisitor required"
                .into(),
        );
    }
    let combatant = |unit, state: &Unit| TheologicalCombatant {
        unit,
        owner: state.owner,
        plot: state.plot,
        religion: state.religion.unwrap(),
        martyr: state.promotions.contains("martyr"),
    };
    Ok(TheologicalCombatPlan {
        attacker: combatant(attacker, a),
        defender: combatant(defender, b),
    })
}

pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    match cmd {
        Command::Promote { apostle, promotion } => {
            ApostlePromotionPlan::prepare(game, actor, *apostle, promotion).map(|_| ())
        }
        Command::ConvertBarbarians { apostle } => {
            HeathenConversionPlan::prepare(rules, game, actor, *apostle).map(|_| ())
        }
        Command::Condemn {
            military,
            religious,
        } => prepare_condemn(rules, game, actor, *military, *religious).map(|_| ()),
        Command::SelectPantheon { belief } => {
            PantheonPlan::prepare(rules, game, actor, belief).map(|_| ())
        }
        Command::Found { .. } => founding::validate_founding(rules, game, actor, cmd),
        Command::Evangelize { .. } | Command::LaunchInquisition { .. } => {
            ApostleDecisionPlan::prepare(rules, game, actor, cmd).map(|_| ())
        }
        Command::Spread { unit, city } => {
            prepare_spread(game, actor, *unit, *city, SpreadKind::Spread).map(|_| ())
        }
        Command::RemoveHeresy { unit, city } => {
            prepare_spread(game, actor, *unit, *city, SpreadKind::RemoveHeresy).map(|_| ())
        }
        Command::Heal { guru } => prepare_heal(game, actor, *guru).map(|_| ()),
        Command::TheologicalCombat { attacker, defender } => {
            prepare_theological_combat(rules, game, actor, *attacker, *defender).map(|_| ())
        }
        Command::Purchase { city, kind } => {
            prepare_purchase(rules, game, actor, *city, kind).map(|_| ())
        }
    }
}
fn charge(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let u = game.units.get_mut(id).unwrap();
    u.charges -= 1;
    u.mark_activity();
    u.movement = crate::MovementPoints::ZERO;
    if u.charges == 0 {
        remove_unit(rules, game, id);
    }
}
/// Largest-remainder proportional followers with a persistent unaffiliated bucket.
pub fn recompute_followers(city: &mut City) {
    recompute_with_secular(city, population_secular_pressure(city.population));
}

pub(crate) fn recompute_followers_after_population_loss(
    game: &mut Game,
    city: CityId,
    old_population: u32,
) {
    let state = game.cities.get(city).unwrap();
    let before = majority_at_population(state, old_population);
    recompute_city_followers(
        game,
        city,
        population_secular_pressure(state.population),
        before,
    );
}

fn population_secular_pressure(population: u32) -> i32 {
    i32::try_from(population)
        .unwrap_or(i32::MAX)
        .saturating_mul(50)
}

fn recompute_city_followers(
    game: &mut Game,
    city: CityId,
    secular: i32,
    before: Option<ReligionId>,
) {
    recompute_with_secular(game.cities.get_mut(city).unwrap(), secular);
    record_majority_transition(game, city, before);
}

fn record_majority_transition(game: &mut Game, city: CityId, before: Option<ReligionId>) {
    let state = game.cities.get(city).unwrap();
    let real = |religion| game.world.religions.contains(religion);
    let before = before
        .filter(|religion| real(*religion))
        .or_else(|| game.systems.religion.last_majority.get(&city).copied());
    let current = majority(state).filter(|religion| real(*religion));
    if let Some(last) = current.or(before) {
        game.systems.religion.last_majority.insert(city, last);
    }
    if let Some((before, current)) = before.zip(current).filter(|(a, b)| a != b) {
        crate::congress::holy_city_converted(game, city, before, current);
    }
}

fn sync_pressure_buckets(city: &mut City) {
    // Legacy saves have only the map. Its stable ID order is the reconstruction.
    let known: BTreeSet<_> = city.religious_pressure_order.iter().copied().collect();
    city.religious_pressure_order.extend(
        city.religious_pressure
            .keys()
            .filter(|religion| !known.contains(religion))
            .copied(),
    );
}

fn record_pressure_bucket(city: &mut City, religion: ReligionId) {
    sync_pressure_buckets(city);
    if !city.religious_pressure_order.contains(&religion) {
        city.religious_pressure_order.push(religion);
    }
}

fn recompute_with_secular(city: &mut City, secular: i32) {
    sync_pressure_buckets(city);
    city.religious_pressure.retain(|_, pressure| *pressure > 0);
    let buckets = std::iter::once((None, secular.max(0))).chain(
        city.religious_pressure_order.iter().filter_map(|id| {
            city.religious_pressure
                .get(id)
                .map(|&pressure| (Some(*id), pressure))
        }),
    );
    let total: u128 = buckets.clone().map(|(_, pressure)| pressure as u128).sum();
    if total == 0 {
        city.religion_followers.clear();
        return;
    }
    let population = u128::from(city.population);
    let mut pieces: Vec<_> = buckets
        .enumerate()
        .map(|(position, (religion, pressure))| {
            let share = population * pressure as u128;
            (religion, share / total, share % total, position)
        })
        .collect();
    let unassigned = population - pieces.iter().map(|piece| piece.1).sum::<u128>();
    pieces.sort_unstable_by_key(|piece| std::cmp::Reverse((piece.2, piece.3)));
    for piece in pieces.iter_mut().take(unassigned as usize) {
        piece.1 += 1;
    }
    city.religion_followers = pieces
        .into_iter()
        .filter_map(|(religion, followers, _, _)| religion.map(|id| (id, followers as u32)))
        .collect();
}

fn pressure(game: &mut Game, city: CityId, religion: ReligionId, amount: i32, remove_percent: i32) {
    pressure_by(
        game,
        city,
        religion,
        amount,
        remove_percent,
        None,
        ConversionSource::Passive,
    );
}
fn pressure_by(
    game: &mut Game,
    city: CityId,
    religion: ReligionId,
    amount: i32,
    remove_percent: i32,
    converter: Option<PlayerId>,
    source: ConversionSource,
) {
    let before = game.cities.get(city).and_then(majority);
    apply_pressure(game, city, religion, amount, remove_percent);
    notify_majority_changed_by(game, city, before, converter, source);
}
fn apply_pressure(
    game: &mut Game,
    city: CityId,
    religion: ReligionId,
    amount: i32,
    remove_percent: i32,
) {
    effects::initialize_population(game, city);
    let secular = game.systems.religion.secular_pressure[&city];
    let before = game.cities.get(city).and_then(majority);
    let c = game.cities.get_mut(city).unwrap();
    for (&id, p) in &mut c.religious_pressure {
        if id != religion {
            *p = (*p as i64 * i64::from(100 - remove_percent) / 100) as i32;
        }
    }
    if amount > 0 {
        record_pressure_bucket(c, religion);
        let entry = c.religious_pressure.entry(religion).or_default();
        *entry = entry.saturating_add(amount);
    }
    recompute_city_followers(game, city, secular, before);
}
fn notify_majority_changed(game: &mut Game, city: CityId, before: Option<ReligionId>) {
    notify_majority_changed_by(game, city, before, None, ConversionSource::Passive);
}
fn notify_majority_changed_by(
    game: &mut Game,
    city: CityId,
    before: Option<ReligionId>,
    converter: Option<PlayerId>,
    source: ConversionSource,
) {
    let Some(state) = game.cities.get(city) else {
        return;
    };
    let Some(religion) = majority(state) else {
        return;
    };
    // Unchanged-majority calls are not conversions and must not consume histories.
    if before == Some(religion) {
        return;
    }
    let city_owner = state.owner;
    crate::engine::emit_game_event(
        game,
        crate::engine::GameEvent::ReligionConverted {
            actor: converter,
            source,
            city,
            city_owner,
            religion,
        },
    );
    if game.cities.get(city).and_then(majority) == Some(religion)
        && game.systems.religion.converted.insert((religion, city))
        && let Some(founder) = game.world.religions.get(religion).map(|r| r.founder)
    {
        // Exodus belongs to the founded faith's existing first-conversion hook.
        // Semantic converter attribution (e.g. Fez) above does not transfer it.
        crate::environment::religion_converted(game, founder, city);
        if has(game, religion, "religious_unity") {
            let owner = game.cities.get(city).unwrap().owner;
            if game
                .players
                .get(owner)
                .is_some_and(|p| p.kind == PlayerKind::CityState)
            {
                *game
                    .players
                    .get_mut(founder)
                    .unwrap()
                    .envoys
                    .entry(owner)
                    .or_default() += 1;
            }
        }
    }
    if let Some(actor) = converter {
        if source == ConversionSource::Spread {
            crate::diplomacy::record_conversion(game, actor, city);
        }
        if game
            .players
            .get(actor)
            .is_some_and(|p| p.religion == Some(religion))
        {
            let holy = game
                .world
                .religions
                .iter()
                .any(|(id, r)| id != religion && r.holy_city == Some(city));
            let war = match source {
                ConversionSource::MilitaryCapture { during_war } => during_war,
                _ => game
                    .cities
                    .get(city)
                    .is_some_and(|c| crate::systems::is_at_war(game, actor, c.owner)),
            };
            crate::environment::conversion_moment_after_dedication(game, actor, city, holy, war);
        }
    }
}
fn wonder_founding_site(rules: &Ruleset, game: &Game, city: CityId, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .and_then(|p| p.wonder.as_ref())
        .is_some_and(|key| {
            game.world.wonders.get(key.as_str()) == Some(&city)
                && rules.wonders.get(key).is_some_and(|w| {
                    w.effects
                        .contains(&crate::ordinary_content::WonderEffect::ProphetFoundingSite)
                })
        })
}

impl SpreadPlan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
        let Self {
            unit,
            city,
            religion,
            kind,
        } = self;
        match kind {
            SpreadKind::Spread => {
                let u = game.units.get(unit).unwrap();
                let c = game.cities.get(city).unwrap();
                let can_earn_gold =
                    u.promotions.contains("indulgence_vendor") && majority(c) != Some(religion);
                let multiplier = if c.owner != actor && u.promotions.contains("translator") {
                    3
                } else {
                    1
                };
                let amount =
                    (i64::from(u.religious_strength.max(1)) * i64::from(u.hp) * 2 * multiplier
                        / 100)
                        .clamp(0, i64::from(i32::MAX)) as i32;
                let remove_percent = if u.promotions.contains("proselytizer") {
                    75
                } else if u.kind == "apostle" {
                    25
                } else {
                    10
                };
                pressure_by(
                    game,
                    city,
                    religion,
                    amount,
                    remove_percent,
                    Some(actor),
                    ConversionSource::Spread,
                );
                if can_earn_gold
                    && majority(game.cities.get(city).unwrap()) == Some(religion)
                    && game.systems.religion.indulgence_cities.insert((unit, city))
                {
                    game.players
                        .get_mut(actor)
                        .unwrap()
                        .add_generated_gold(10000);
                }
            }
            SpreadKind::RemoveHeresy => {
                let full_removal = game.players.get(actor).is_some_and(|p| {
                    crate::civilization::traits::has(
                        rules,
                        p,
                        crate::civilization::traits::Trait::ElEscorial,
                    )
                });
                // Remove all competing presence, including unspent fractional passive
                // pressure, without inventing pressure for the Inquisitor's own faith.
                if full_removal {
                    let state = &mut game.systems.religion;
                    if let Some(carry) = state.fractional_pressure.get_mut(&city) {
                        carry.retain(|id, _| *id == religion);
                    }
                    if let Some(carry) = state.city_pressure_remainder.get_mut(&city) {
                        carry.retain(|id, _| *id == religion);
                    }
                }
                pressure_by(
                    game,
                    city,
                    religion,
                    0,
                    if full_removal { 100 } else { 75 },
                    Some(actor),
                    ConversionSource::RemoveHeresy,
                );
            }
        }
        charge(rules, game, unit);
        vec!["religion command completed".into()]
    }
}

impl TheologicalCombatPlan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            attacker: a,
            defender: b,
        } = self;
        let attacker = a.unit;
        let defender = b.unit;
        let attacking_unit = game.units.get(attacker).unwrap();
        let defending_unit = game.units.get(defender).unwrap();
        let strength = |u: &Unit| {
            u.religious_strength - (100 - u.hp) / 10
                + if u.promotions.contains("debater") {
                    20
                } else {
                    0
                }
        };
        let civ_a = crate::civilization::complete::religious_strength_bonus(
            rules,
            game,
            attacking_unit,
            Some(b.owner),
        );
        let civ_b = crate::civilization::complete::religious_strength_bonus(
            rules,
            game,
            defending_unit,
            Some(a.owner),
        );
        let aura_a = crate::unit_auras::strength_bonus(
            rules,
            game,
            attacker,
            crate::unit_auras::Strength::Religious,
        );
        let aura_b = crate::unit_auras::strength_bonus(
            rules,
            game,
            defender,
            crate::unit_auras::Strength::Religious,
        );
        let delta = strength(attacking_unit) + civ_a - civ_b + aura_a - aura_b
            + strength_bonus(rules, game, attacking_unit)
            + tactical_strength(rules, game, attacker, defender, TheologyRole::Attacker)
            + crate::diplomacy::alliance_religious_combat_bonus(game, a.owner, b.religion)
            - strength(defending_unit)
            - crate::diplomacy::alliance_religious_combat_bonus(game, b.owner, a.religion)
            - strength_bonus(rules, game, defending_unit)
            - tactical_strength(rules, game, defender, attacker, TheologyRole::Defender);
        let roll = crate::tactics::roll_damage_base(&mut game.rng.gameplay);
        let counterroll = crate::tactics::roll_damage_base(&mut game.rng.gameplay);
        let damage = crate::tactics::combat_damage(delta, roll);
        let retaliation = crate::tactics::combat_damage(-delta, counterroll);
        {
            let u = game.units.get_mut(attacker).unwrap();
            u.hp -= retaliation;
            u.attacks_remaining -= 1;
            u.mark_attack();
            u.movement = crate::MovementPoints::ZERO;
        }
        game.units.get_mut(defender).unwrap().hp -= damage;
        if game.units.get(defender).unwrap().hp <= 0 && game.units.get(attacker).unwrap().hp > 0 {
            let embarked = crate::bridges::embarked_after(
                rules,
                game,
                game.units.get(attacker).unwrap(),
                b.plot,
            );
            let u = game.units.get_mut(attacker).unwrap();
            u.mark_activity();
            u.plot = b.plot;
            u.embarked = embarked;
        }
        for (loser, winner) in [(&a, &b), (&b, &a)] {
            let id = loser.unit;
            if game.units.get(id).is_some_and(|u| u.hp <= 0) {
                let lost = loser.religion;
                let won = winner.religion;
                let cities: Vec<_> = game
                    .cities
                    .iter()
                    .filter(|(_, c)| near(game, c.plot, loser.plot, 10))
                    .map(|(id, _)| id)
                    .collect();
                for city in cities {
                    if !has(game, lost, "monastic_isolation") {
                        let c = game.cities.get_mut(city).unwrap();
                        if let Some(p) = c.religious_pressure.get_mut(&lost) {
                            *p = p.saturating_sub(250).max(0);
                        }
                    }
                    pressure_by(
                        game,
                        city,
                        won,
                        250,
                        0,
                        Some(winner.owner),
                        ConversionSource::TheologicalCombat,
                    );
                }
                if loser.martyr {
                    let city = game.players.get(loser.owner).and_then(|p| p.capital);
                    crate::culture::create_relic(game, loser.owner, city);
                }
                remove_unit(rules, game, id);
            }
        }
        crate::engine::emit_game_event(
            game,
            crate::engine::GameEvent::TheologicalCombat {
                actor: a.owner,
                attacker,
                defender,
                defender_owner: b.owner,
                defender_killed: !game.units.contains(defender),
                plot: b.plot,
            },
        );
        vec!["religion command completed".into()]
    }
}

pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    // Defense in depth for direct library callers: failed commands are atomic.
    let result =
        match &cmd {
            Command::Promote { apostle, promotion } => {
                ApostlePromotionPlan::prepare(game, actor, *apostle, promotion)
                    .map(|plan| plan.apply(rules, game))
            }
            Command::ConvertBarbarians { apostle } => {
                HeathenConversionPlan::prepare(rules, game, actor, *apostle)
                    .map(|plan| plan.apply(rules, game))
            }
            Command::Condemn {
                military,
                religious,
            } => prepare_condemn(rules, game, actor, *military, *religious)
                .map(|plan| plan.apply(rules, game)),
            Command::SelectPantheon { belief } => PantheonPlan::prepare(rules, game, actor, belief)
                .map(|plan| plan.apply(rules, game)),
            Command::Found { .. } => FoundReligionPlan::prepare(rules, game, actor, &cmd)
                .map(|plan| plan.apply(rules, game)),
            Command::Evangelize { .. } | Command::LaunchInquisition { .. } => {
                ApostleDecisionPlan::prepare(rules, game, actor, &cmd)
                    .map(|plan| plan.apply(rules, game))
            }
            Command::Spread { unit, city } => {
                prepare_spread(game, actor, *unit, *city, SpreadKind::Spread)
                    .map(|plan| plan.apply(rules, game, actor))
            }
            Command::RemoveHeresy { unit, city } => {
                prepare_spread(game, actor, *unit, *city, SpreadKind::RemoveHeresy)
                    .map(|plan| plan.apply(rules, game, actor))
            }
            Command::Heal { guru } => {
                prepare_heal(game, actor, *guru).map(|plan| plan.apply(rules, game))
            }
            Command::TheologicalCombat { attacker, defender } => {
                prepare_theological_combat(rules, game, actor, *attacker, *defender)
                    .map(|plan| plan.apply(rules, game))
            }
            Command::Purchase { city, kind } => prepare_purchase(rules, game, actor, *city, kind)
                .map(|plan| apply_purchase(rules, game, actor, plan)),
        };
    result.unwrap_or_else(|error| vec![format!("rejected religion command: {error}")])
}

struct PassivePressure {
    city: i64,
    trade: i64,
}

fn settle_passive_pressure(
    game: &mut Game,
    city: CityId,
    religion: ReligionId,
    addition: PassivePressure,
    speed: i64,
) -> bool {
    let state = &mut game.systems.religion;
    let residual = state.city_pressure_remainder.entry(city).or_default();
    let city_numerator = addition.city * 100 + i64::from(residual.remove(&religion).unwrap_or(0));
    let remainder = (city_numerator % speed) as u32;
    if remainder > 0 {
        residual.insert(religion, remainder);
    } else if residual.is_empty() {
        state.city_pressure_remainder.remove(&city);
    }
    let carry = state
        .fractional_pressure
        .entry(city)
        .or_default()
        .entry(religion)
        .or_default();
    let total = i64::from(*carry) + city_numerator / speed + addition.trade;
    *carry = (total % 100) as i32;
    record_pressure_bucket(game.cities.get_mut(city).unwrap(), religion);
    if total < 100 {
        return false;
    }
    pressure(
        game,
        city,
        religion,
        (total / 100).min(i64::from(i32::MAX)) as i32,
        0,
    );
    true
}

/// Spread only the active founder's religion. Each city's current majority is
/// read when that source is reached, including in cities owned by other players.
pub(crate) fn settle_passive_spread(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> bool {
    use crate::civilization::traits::{Trait, has as has_trait};

    let Some(religion) = game
        .players
        .get(actor)
        .filter(|player| player.alive)
        .and_then(|player| player.religion)
    else {
        return false;
    };
    let Some(faith) = game
        .world
        .religions
        .get(religion)
        .filter(|r| r.founder == actor)
    else {
        return false;
    };
    let range = if faith.beliefs.contains("itinerant_preachers") {
        13
    } else {
        10
    };
    let holy_city = faith.holy_city;
    let cities: Vec<_> = game
        .players
        .iter()
        .flat_map(|(_, player)| player.cities.iter().copied())
        .collect();
    let mut trade_pressure: BTreeMap<(CityId, CityId), i64> = BTreeMap::new();
    for (_, route) in game.trade_routes.iter() {
        if !route.is_operating(game) {
            continue;
        }
        let multiplier = if game
            .players
            .get(route.owner)
            .is_some_and(|p| has_trait(rules, p, Trait::Dharma))
        {
            2
        } else {
            1
        };
        *trade_pressure
            .entry((route.origin, route.destination))
            .or_default() += 100 * multiplier;
        *trade_pressure
            .entry((route.destination, route.origin))
            .or_default() += 50 * multiplier;
    }

    let speed = i64::from(crate::environment::speed_percent(game));
    let mut changed = false;
    for &source in &cities {
        let Some(city) = game
            .cities
            .get(source)
            .filter(|city| majority(city) == Some(religion))
        else {
            continue;
        };
        let source_plot = city.plot;
        let source_owner = city.owner;
        let source_player = game.players.get(source_owner).unwrap();
        let scripture_bonus = if source_player
            .religion
            .is_some_and(|faith| has(game, faith, "scripture"))
        {
            if source_player.technologies.contains("printing") {
                50
            } else {
                25
            }
        } else {
            0
        };
        let has_site = city.districts.iter().any(|district| {
            game.districts.get(*district).is_some_and(|district| {
                district_is(rules, &district.kind, "holy_site")
                    && crate::production::district_completed(district)
            })
        });
        let jerusalem = has_site
            && crate::diplomacy::has_suzerain_ability(
                game,
                source_owner,
                crate::diplomacy::SuzerainAbility::Jerusalem,
            );
        let base = if holy_city == Some(source) || jerusalem {
            400
        } else if has_site
            || game.world.wonders.iter().any(|(key, &city)| {
                city == source
                    && rules.wonders.get(key.as_str()).is_some_and(|w| {
                        w.effects
                            .contains(&crate::ordinary_content::WonderEffect::ProphetFoundingSite)
                    })
            })
        {
            200
        } else {
            100
        };
        let prayers_bonus = match city.production.as_ref() {
            Some(Production::Project(key)) if key == "holy_site_prayers" => 100,
            _ => 0,
        };
        let percent = crate::diplomacy::religious_pressure_percent(game, source)
            + scripture_bonus
            + prayers_bonus;
        let amount = base * percent / 100;
        // Finish this source before reading any later city's majority.
        for &destination in &cities {
            if destination == source {
                continue;
            }
            let nearby = game
                .cities
                .get(destination)
                .is_some_and(|city| near(game, source_plot, city.plot, range));
            let addition = PassivePressure {
                city: if nearby { i64::from(amount) } else { 0 },
                trade: trade_pressure
                    .get(&(source, destination))
                    .copied()
                    .unwrap_or(0),
            };
            if (addition.city > 0 || addition.trade > 0)
                && !crate::diplomacy::ignores_foreign_religious_pressure(
                    game,
                    destination,
                    religion,
                )
                && !crate::diplomacy::alliance_blocks_religious_pressure(
                    game,
                    destination,
                    religion,
                )
            {
                changed |= settle_passive_pressure(game, destination, religion, addition, speed);
            }
        }
    }
    changed
}

pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    reconcile(game);
    promotions::refresh_pilgrims(rules, game);
    grant_pending_units(rules, game);
    for city in game.cities.ids().collect::<Vec<_>>() {
        let old = game.systems.religion.population[&city];
        on_population_changed(game, city, old);
    }
    vec![]
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut out = vec![];
    let mut proposed_name = format!("Religion {}", actor.0);
    let mut suffix = 1;
    while game
        .world
        .religions
        .iter()
        .any(|(_, r)| r.name == proposed_name)
    {
        proposed_name = format!("Religion {} ({suffix})", actor.0);
        suffix += 1;
    }
    for b in beliefs() {
        if b.category == Category::Pantheon {
            out.push(Command::SelectPantheon {
                belief: b.key.into(),
            });
        }
    }
    let additional_choices: Vec<_> = beliefs()
        .into_iter()
        .filter(|b| {
            matches!(
                b.category,
                Category::Founder | Category::Worship | Category::Enhancer
            ) && available(rules, game, b.key, b.category)
        })
        .collect();
    let followers: Vec<_> = beliefs()
        .into_iter()
        .filter(|b| b.category == Category::Follower && available(rules, game, b.key, b.category))
        .collect();
    for &id in &p.units {
        let Some(u) = game.units.get(id) else {
            continue;
        };
        if !matches!(
            u.kind.as_str(),
            "great_prophet" | "missionary" | "apostle" | "inquisitor" | "guru"
        ) || u.owner != actor
            || u.hp <= 0
        {
            continue;
        }
        if u.kind == "great_prophet" {
            for &city in &p.cities {
                for a in &additional_choices {
                    for b in &followers {
                        out.push(Command::Found {
                            prophet: id,
                            city,
                            name: proposed_name.clone(),
                            additional_belief: a.key.into(),
                            follower: b.key.into(),
                        });
                    }
                }
            }
        }
        if u.kind == "apostle" {
            for promotion in promotion_choices(game, id) {
                out.push(Command::Promote {
                    apostle: id,
                    promotion,
                });
            }
            out.push(Command::ConvertBarbarians { apostle: id });
        }
        if u.kind == "great_prophet" {
            continue;
        }
        if u.kind == "apostle" {
            out.push(Command::LaunchInquisition { apostle: id });
            for b in beliefs() {
                if matches!(
                    b.category,
                    Category::Founder | Category::Worship | Category::Enhancer
                ) {
                    out.push(Command::Evangelize {
                        apostle: id,
                        belief: b.key.into(),
                    });
                }
            }
        }
        if u.kind == "guru" && u.charges > 0 && !u.movement.is_empty() {
            out.push(Command::Heal { guru: id });
        }
        if u.charges > 0
            && !u.movement.is_empty()
            && matches!(u.kind.as_str(), "missionary" | "apostle" | "inquisitor")
        {
            for (city, c) in game
                .cities
                .iter()
                .filter(|(_, c)| p.visible.contains(&c.plot))
            {
                if city_center_in_reach(actor, c.owner, game.board.distance(u.plot, c.plot)) {
                    if u.kind == "inquisitor" {
                        out.push(Command::RemoveHeresy { unit: id, city });
                    } else {
                        out.push(Command::Spread { unit: id, city });
                    }
                }
            }
        }
        if theological_attacker_ready(u) {
            for (defender, v) in game
                .units
                .iter()
                .filter(|(_, v)| p.visible.contains(&v.plot))
            {
                if game.board.distance(u.plot, v.plot) == Some(1) {
                    out.push(Command::TheologicalCombat {
                        attacker: id,
                        defender,
                    });
                }
            }
        }
    }
    for &military in &p.units {
        for (religious, u) in game
            .units
            .iter()
            .filter(|(_, u)| p.visible.contains(&u.plot))
        {
            let _ = u;
            out.push(Command::Condemn {
                military,
                religious,
            });
        }
    }
    for &city in &p.cities {
        for kind in PurchaseKind::ALL {
            out.push(Command::Purchase {
                city,
                kind: kind.key().into(),
            });
        }
    }
    out.retain(|cmd| validate(rules, game, actor, cmd).is_ok());
    out
}
/// Direct city yields from local religious effects.
/// Religious Community Gold is reported by Trade Route yield queries.
pub fn city_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    beliefs::city_yields(rules, game, city)
}
pub fn plot_yields(rules: &Ruleset, game: &Game, owner: PlayerId, plot: PlotId) -> Yields {
    beliefs::plot_yields(rules, game, owner, plot)
}
pub(crate) fn pagoda_favor(rules: &Ruleset, game: &Game, actor: PlayerId) -> i64 {
    game.cities
        .iter()
        .filter(|(id, c)| c.owner == actor && building(rules, game, *id, "pagoda"))
        .count() as i64
}
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    settle_end_turn(rules, game);
    settle_recurring_income(rules, game, actor);
    settle_passive_spread(rules, game, actor);
    vec![]
}

pub(crate) fn settle_end_turn(rules: &Ruleset, game: &mut Game) {
    grant_pending_units(rules, game);
    promotions::refresh_pilgrims(rules, game);
}

pub(crate) fn settle_recurring_income(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let alliance_faith = crate::diplomacy::alliance_religious_faith(game, actor);
    let founder = founder_recurring_yields(rules, game, actor);
    let difficulty = crate::setup::game_difficulty::modifiers(game, actor);
    let p = game.players.get_mut(actor).unwrap();
    credit_founder_gold(p, founder.gold, difficulty.production_gold);
    credit_recurring_faith(
        p,
        alliance_faith,
        founder.faith,
        difficulty.science_culture_faith,
    );
}

pub(crate) fn credit_founder_gold(player: &mut Player, founder: i32, percent: i32) {
    player.add_generated_gold_saturating(crate::query::apply_percent(founder, percent));
}

pub(crate) fn credit_recurring_faith(
    player: &mut Player,
    alliance: i32,
    founder: i32,
    percent: i32,
) {
    player.add_generated_faith_saturating(alliance);
    player.add_generated_faith_saturating(crate::query::apply_percent(founder, percent));
    player.faith = player.faith.max(0);
}
/// Pure founder income; Science/Culture are sampled with ordinary settlement inputs.
pub fn founder_recurring_yields(rules: &Ruleset, game: &Game, actor: PlayerId) -> Yields {
    crate::modifier::founder_recurring_yields(rules, game, actor)
}

pub use beliefs::{
    allows_building_faith_purchase, amenities, border_growth_percent, follower_belief_active,
    great_person_bonus, housing, population_growth_percent, worship_building_allowed,
};

/// Validate canonical cross references without inventing omitted beliefs or followers.
pub fn validate_state(_rules: &Ruleset, game: &Game) -> Result<(), String> {
    if game
        .systems
        .religion
        .pending_unit_grants
        .iter()
        .any(|reward| {
            reward
                .religion
                .is_some_and(|religion| !game.world.religions.contains(religion))
        })
    {
        return Err("pending religious reward has missing religion".into());
    }
    for (&id, choices) in &game.systems.religion.promotion_choices {
        if game.units.get(id).is_none_or(|u| u.kind != "apostle")
            || choices.is_empty()
            || choices.len() != choices.iter().collect::<BTreeSet<_>>().len()
            || choices
                .iter()
                .any(|s| !apostle_promotions().contains(&s.as_str()))
        {
            return Err("invalid pending apostle promotion".into());
        }
    }
    if game
        .systems
        .religion
        .last_majority
        .iter()
        .any(|(city, religion)| {
            !game.cities.contains(*city) || !game.world.religions.contains(*religion)
        })
    {
        return Err("invalid last city majority religion".into());
    }
    if game
        .systems
        .religion
        .secular_pressure
        .iter()
        .any(|(id, n)| *n < 0 || !game.cities.contains(*id))
        || game
            .systems
            .religion
            .fractional_pressure
            .iter()
            .any(|(id, rs)| {
                !game.cities.contains(*id)
                    || rs
                        .iter()
                        .any(|(r, n)| !game.world.religions.contains(*r) || !(0..100).contains(n))
            })
        || game
            .systems
            .religion
            .city_pressure_remainder
            .iter()
            .any(|(id, rs)| {
                !game.cities.contains(*id)
                    || rs.iter().any(|(religion, remainder)| {
                        !game.world.religions.contains(*religion)
                            || *remainder >= crate::environment::speed_percent(game)
                    })
            })
    {
        return Err("invalid persistent city pressure".into());
    }
    let mut claimed = BTreeSet::new();
    for (_, p) in game.players.iter() {
        if let Some(b) = &p.pantheon
            && !claimed.insert(b.clone())
        {
            return Err("duplicate pantheon".into());
        }
    }
    let mut beliefs_claimed = BTreeSet::new();
    for (_, r) in game.world.religions.iter() {
        if !game.players.contains(r.founder)
            || r.holy_city.is_some_and(|id| !game.cities.contains(id))
        {
            return Err("religion has dangling founder/holy city".into());
        }
        for key in &r.beliefs {
            if !beliefs_claimed.insert(key) {
                return Err("duplicate religion belief".into());
            }
        }
    }
    for (_, c) in game.cities.iter() {
        let mut buckets = BTreeSet::new();
        if c.religious_pressure_order
            .iter()
            .any(|id| !game.world.religions.contains(*id) || !buckets.insert(*id))
        {
            return Err("invalid religious pressure bucket order".into());
        }
        if c.religion_followers
            .values()
            .map(|&n| u64::from(n))
            .sum::<u64>()
            > u64::from(c.population)
            || c.religious_pressure
                .iter()
                .any(|(id, p)| *p < 0 || !game.world.religions.contains(*id))
        {
            return Err("invalid city religion state".into());
        }
    }
    if game
        .systems
        .religion
        .dar_e_mehr_since
        .keys()
        .any(|id| !game.cities.contains(*id))
    {
        return Err("Dar-e Mehr age references unknown city".into());
    }
    for (_, u) in game.units.iter() {
        if u.religion
            .is_some_and(|id| !game.world.religions.contains(id))
        {
            return Err("unit references unknown religion".into());
        }
    }
    Ok(())
}

/// Notify creation/repair, preserving the canonical era through capture and serialization.
pub fn building_completed(game: &mut Game, city: CityId, key: &str) {
    if key == "dar_e_mehr" {
        game.systems.religion.surviving_dar_e_mehr.remove(&city);
        game.systems
            .religion
            .dar_e_mehr_since
            .insert(city, game.world.era);
    }
}
pub fn building_repaired(game: &mut Game, city: CityId, key: &str) {
    if key == "dar_e_mehr" && game.systems.religion.surviving_dar_e_mehr.remove(&city) {
        return;
    }
    building_completed(game, city, key);
}
fn strength_bonus(rules: &Ruleset, game: &Game, u: &Unit) -> i32 {
    use crate::modifier::Effect;
    let modifier_bonus: i32 =
        crate::query::unit_modifier_effects(rules, game, u, crate::rules::UnitClass::Religious)
            .filter_map(|effect| {
                if let Effect::ReligiousStrength(n) = *effect {
                    Some(n)
                } else {
                    None
                }
            })
            .sum();
    let governor = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == u.owner && (c.plot == u.plot || c.territory.contains(&u.plot)))
        .map(|(id, _)| crate::diplomacy::religious_strength_bonus(game, id))
        .max()
        .unwrap_or(0);
    use crate::ordinary_content::{CombatCondition, PolicyEffect};
    let friendly = game
        .board
        .get(u.plot)
        .and_then(|t| t.owner)
        .is_some_and(|owner| {
            owner == u.owner
                || game
                    .diplomacy
                    .relation(u.owner, owner)
                    .is_some_and(|r| r.alliance)
        });
    let typed: i32 = crate::ordinary_content::active_policy_keys(rules, game, u.owner)
        .filter_map(|key| rules.policies.get(key))
        .flat_map(|r| {
            r.effects.iter().filter_map(move |e| match e {
                PolicyEffect::ReligiousCombatStrength(n)
                    if !r
                        .modifiers
                        .iter()
                        .any(|m| matches!(m.effect, Effect::ReligiousStrength(_))) =>
                {
                    Some(*n)
                }
                PolicyEffect::Combat(CombatCondition::ReligiousFriendly, n) if friendly => Some(*n),
                _ => None,
            })
        })
        .sum();
    modifier_bonus + governor + typed
}
