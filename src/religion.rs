//! Religion founding, beliefs, and conversion. See `docs/culture.md#religion`.
mod beliefs;
mod effects;
mod promotions;
mod purchase;
mod view;
use crate::lifecycle::remove_unit;
use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
use beliefs::definition;
pub use beliefs::{Belief, Category, beliefs, install_rules, unsupported_beliefs};
pub(crate) use beliefs::{housing_sources, represented_religions};
pub use effects::*;
pub(crate) use promotions::{CondemnPlan, prepare_condemn};
pub use promotions::{apostle_promotions, promotion_choices};
use purchase::PurchaseKind;
pub(crate) use purchase::{PurchasePlan, apply_purchase, prepare_purchase};
pub use purchase::{purchase_allowed, purchase_cost};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use view::{CityReligionFacts, Observation, action_options, observe};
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
    #[serde(default)]
    pub fractional_pressure: BTreeMap<CityId, BTreeMap<ReligionId, i32>>,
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
    city.religion_followers
        .iter()
        .find_map(|(&id, &n)| (n > city.population / 2).then_some(id))
}
/// Faith followed by strictly more than half of the player's currently owned cities.
/// Separate from founded faith and from an individual religious unit's faith.
pub fn empire_majority(game: &Game, actor: PlayerId) -> Option<ReligionId> {
    let player = game.players.get(actor)?;
    let mut counts = BTreeMap::new();
    let mut total = 0;
    for city in player
        .cities
        .iter()
        .filter_map(|id| game.cities.get(*id))
        .filter(|city| city.owner == actor)
    {
        total += 1;
        if let Some(religion) = majority(city) {
            *counts.entry(religion).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .find_map(|(religion, n)| (n > total / 2).then_some(religion))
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
fn building_faith(rules: &Ruleset, game: &Game, city: CityId, key: &str) -> i32 {
    game.cities
        .get(city)
        .into_iter()
        .flat_map(|c| c.districts.iter())
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| crate::production::district_operational(d))
        .flat_map(|d| d.operating_buildings())
        .filter(|actual| {
            crate::civilization::is_kind(
                rules,
                crate::civilization::ContentKind::Building,
                actual,
                key,
            )
        })
        .filter_map(|actual| rules.buildings.get(actual))
        .map(|b| b.yields.faith)
        .sum()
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
fn religious_kind(kind: &str) -> bool {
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

impl SpreadKind {
    fn from_command(cmd: &Command) -> Option<(Self, UnitId, CityId)> {
        match cmd {
            Command::Spread { unit, city } => Some((Self::Spread, *unit, *city)),
            Command::RemoveHeresy { unit, city } => Some((Self::RemoveHeresy, *unit, *city)),
            _ => None,
        }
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
    let allowed = match kind {
        SpreadKind::Spread => matches!(u.kind.as_str(), "missionary" | "apostle"),
        SpreadKind::RemoveHeresy => u.kind == "inquisitor" && c.owner == actor,
    };
    let religion = u
        .religion
        .filter(|_| {
            allowed
                && u.charges > 0
                && !u.movement.is_empty()
                && p.visible.contains(&c.plot)
                && city_center_in_reach(actor, c.owner, game.board.distance(u.plot, c.plot))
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
        .filter(|_| unit.charges > 0 && !unit.movement.is_empty())
        .ok_or(requirements)?;
    let mut targets = Vec::new();
    let mut damaged = false;
    for (id, target) in game.units.iter() {
        if target.religion == Some(faith)
            && friendly_religious(game, actor, target)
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
    if let Some((kind, unit, city)) = SpreadKind::from_command(cmd) {
        return prepare_spread(game, actor, unit, city, kind).map(|_| ());
    }
    if let Command::Heal { guru } = *cmd {
        return prepare_heal(game, actor, guru).map(|_| ());
    }
    if let Command::TheologicalCombat { attacker, defender } = *cmd {
        return prepare_theological_combat(rules, game, actor, attacker, defender).map(|_| ());
    }
    if let Command::Condemn {
        military,
        religious,
    } = *cmd
    {
        return prepare_condemn(rules, game, actor, military, religious).map(|_| ());
    }
    let p = living_major(game, actor)?;
    match cmd {
        Command::Promote { apostle, promotion } => {
            promotions::validate_promotion(game, actor, *apostle, promotion)?
        }
        Command::ConvertBarbarians { apostle } => {
            promotions::validate_conversion(rules, game, actor, *apostle)?
        }
        Command::Condemn { .. } => unreachable!("condemnation has a prepared action"),
        Command::SelectPantheon { belief } => {
            if matches!(belief.as_str(), "religious_settlements" | "fertility_rites") {
                let kind = if belief == "religious_settlements" {
                    "settler"
                } else {
                    "builder"
                };
                let city = p.capital.ok_or("pantheon reward requires a capital")?;
                if crate::query::deployment_plot(rules, game, city, kind).is_none() {
                    return Err("no legal capital deployment for pantheon reward".into());
                }
            }
            let cost = pantheon_faith_cost(crate::environment::speed_percent(game));
            if p.pantheon.is_some()
                || p.faith < cost
                || !available(rules, game, belief, Category::Pantheon)
            {
                return Err(format!(
                    "pantheon requires {} Faith and an unclaimed supported pantheon",
                    cost / 100
                ));
            }
        }
        Command::Found {
            prophet,
            city,
            name,
            additional_belief,
            follower,
        } => {
            let u = unit(game, actor, *prophet, Some("great_prophet"))?;
            let c = game
                .cities
                .get(*city)
                .filter(|c| c.owner == actor)
                .ok_or("owned city required")?;
            let on_site = wonder_founding_site(rules, game, *city, u.plot)
                || c.districts.iter().any(|id| {
                    game.districts.get(*id).is_some_and(|d| {
                        district_is(rules, &d.kind, "holy_site")
                            && crate::production::district_operational(d)
                            && d.plot == u.plot
                    })
                });
            let cap = religion_limit(game);
            if !crate::civilization::complete::can_found_religion(rules, game, actor)
                || p.pantheon.is_none()
                || p.religion.is_some()
                || !on_site
                || game.world.religions.len() >= cap
                || name.trim().is_empty()
                || name.len() > 80
                || game.world.religions.iter().any(|(_, r)| r.name == *name)
                || definition(additional_belief).is_none_or(|b| {
                    !matches!(
                        b.category,
                        Category::Founder | Category::Worship | Category::Enhancer
                    ) || !available(rules, game, additional_belief, b.category)
                })
                || !available(rules, game, follower, Category::Follower)
            {
                return Err("founding requires prophet at Holy Site, pantheon, religion slot, follower and an additional unclaimed founder/worship/enhancer belief".into());
            }
        }
        Command::Evangelize { apostle, belief } => {
            let u = unit(game, actor, *apostle, Some("apostle"))?;
            let id = u.religion.ok_or("unit has no religion")?;
            let r = game.world.religions.get(id).ok_or("unknown religion")?;
            let b = definition(belief).ok_or("unsupported belief")?;
            if r.founder != actor
                || (!game.cities.iter().any(|(_, c)| {
                    c.owner == actor && (c.plot == u.plot || c.territory.contains(&u.plot))
                }) && game
                    .board
                    .get(u.plot)
                    .is_none_or(|p| p.owner != Some(actor)))
                || u.charges < 3
                || !matches!(
                    b.category,
                    Category::Founder | Category::Worship | Category::Enhancer
                )
                || !available(rules, game, belief, b.category)
                || r.beliefs
                    .iter()
                    .any(|key| definition(key).is_some_and(|x| x.category == b.category))
            {
                return Err("evangelize requires founder apostle with three charges and an unfilled belief category".into());
            }
        }
        Command::LaunchInquisition { apostle } => {
            let u = unit(game, actor, *apostle, Some("apostle"))?;
            let id = u.religion.ok_or("unit has no religion")?;
            let needed =
                if crate::ordinary_content::active_policy_effects(rules, game, actor).any(|e| {
                    matches!(
                        e,
                        crate::ordinary_content::PolicyEffect::InquisitionOneCharge
                    )
                }) {
                    1
                } else {
                    3
                };
            if u.charges < needed
                || (!game.cities.iter().any(|(_, c)| {
                    c.owner == actor && (c.plot == u.plot || c.territory.contains(&u.plot))
                }) && game
                    .board
                    .get(u.plot)
                    .is_none_or(|p| p.owner != Some(actor)))
                || game
                    .world
                    .religions
                    .get(id)
                    .is_none_or(|r| r.founder != actor)
                || game.systems.religion.inquisitions.contains(&id)
            {
                return Err("founder apostle with sufficient charges required".into());
            }
        }
        Command::Spread { .. } | Command::RemoveHeresy { .. } => {
            unreachable!("active spread has a prepared action")
        }
        Command::Heal { .. } => unreachable!("healing has a prepared action"),
        Command::TheologicalCombat { .. } => unreachable!("combat has a prepared action"),
        Command::Purchase { city, kind } => purchase_allowed(rules, game, actor, *city, kind)?,
    }
    Ok(())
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
/// Largest-remainder proportional followers with a persistent secular pressure baseline.
/// This is a documented approximation, independent of capture owner and stable on growth.
pub fn recompute_followers(city: &mut City) {
    let secular = (city.population as i32).saturating_mul(50);
    recompute_with_secular(city, secular);
}
fn recompute_with_secular(city: &mut City, secular: i32) {
    city.religious_pressure.retain(|_, p| *p > 0);
    let total = i64::from(secular.max(1))
        + city
            .religious_pressure
            .values()
            .map(|&p| i64::from(p))
            .sum::<i64>();
    let pop = i64::from(city.population);
    let mut pieces: Vec<_> = city
        .religious_pressure
        .iter()
        .map(|(&id, &p)| {
            (
                Some(id),
                pop * i64::from(p) / total,
                pop * i64::from(p) % total,
            )
        })
        .collect();
    pieces.push((
        None,
        pop * i64::from(secular.max(1)) / total,
        pop * i64::from(secular.max(1)) % total,
    ));
    let assigned: i64 = pieces.iter().map(|x| x.1).sum();
    pieces.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    for x in pieces.iter_mut().take((pop - assigned) as usize) {
        x.1 += 1;
    }
    city.religion_followers = pieces
        .into_iter()
        .filter_map(|(id, n, _)| id.map(|id| (id, n as u32)))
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
    let c = game.cities.get_mut(city).unwrap();
    for (&id, p) in &mut c.religious_pressure {
        if id != religion {
            *p = (*p as i64 * i64::from(100 - remove_percent) / 100) as i32;
        }
    }
    let entry = c.religious_pressure.entry(religion).or_default();
    *entry = entry.saturating_add(amount).max(0);
    recompute_with_secular(c, secular);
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
            notify_spread_conversion(game, actor, city, religion);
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
/// Only an explicit Spread action invokes the spread promise/emergency policy.
/// Other sources retain conversion rewards without manufacturing that offense.
fn notify_spread_conversion(game: &mut Game, actor: PlayerId, city: CityId, religion: ReligionId) {
    crate::diplomacy::record_conversion(game, actor, city);
    let victims: Vec<_> = game
        .world
        .religions
        .iter()
        .filter(|(id, r)| *id != religion && r.holy_city == Some(city))
        .map(|(_, r)| r.founder)
        .collect();
    for victim in victims {
        crate::congress::holy_city_converted(game, city, victim, actor, religion);
    }
}
fn wonder_founding_site(rules: &Ruleset, game: &Game, city: CityId, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .and_then(|p| p.wonder.as_ref())
        .is_some_and(|key| {
            game.world.wonders.get(key) == Some(&city)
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
                if full_removal
                    && let Some(carry) = game.systems.religion.fractional_pressure.get_mut(&city)
                {
                    carry.retain(|id, _| *id == religion);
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
            + tactical_strength(rules, game, attacker, defender, false)
            + crate::diplomacy::alliance_religious_combat_bonus(game, a.owner, b.religion)
            - strength(defending_unit)
            - crate::diplomacy::alliance_religious_combat_bonus(game, b.owner, a.religion)
            - strength_bonus(rules, game, defending_unit)
            - tactical_strength(rules, game, defender, attacker, true);
        let roll = 24 + game.rng.gameplay.below(13).unwrap();
        let counterroll = 24 + game.rng.gameplay.below(13).unwrap();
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
                        let p = c.religious_pressure.entry(lost).or_default();
                        *p = (*p - 250).max(0);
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
    if let Command::Purchase { city, kind } = &cmd {
        return match prepare_purchase(rules, game, actor, *city, kind) {
            Ok(plan) => apply_purchase(rules, game, actor, plan),
            Err(error) => vec![format!("rejected religion command: {error}")],
        };
    }
    if let Some((kind, unit, city)) = SpreadKind::from_command(&cmd) {
        return match prepare_spread(game, actor, unit, city, kind) {
            Ok(plan) => plan.apply(rules, game, actor),
            Err(error) => vec![format!("rejected religion command: {error}")],
        };
    }
    if let Command::Heal { guru } = cmd {
        return match prepare_heal(game, actor, guru) {
            Ok(plan) => plan.apply(rules, game),
            Err(error) => vec![format!("rejected religion command: {error}")],
        };
    }
    if let Command::TheologicalCombat { attacker, defender } = cmd {
        return match prepare_theological_combat(rules, game, actor, attacker, defender) {
            Ok(plan) => plan.apply(rules, game),
            Err(error) => vec![format!("rejected religion command: {error}")],
        };
    }
    if let Command::Condemn {
        military,
        religious,
    } = cmd
    {
        return match prepare_condemn(rules, game, actor, military, religious) {
            Ok(plan) => plan.apply(rules, game),
            Err(error) => vec![format!("rejected religion command: {error}")],
        };
    }
    if let Err(error) = validate(rules, game, actor, &cmd) {
        return vec![format!("rejected religion command: {error}")];
    }
    match cmd {
        Command::Promote { apostle, promotion } => {
            promotions::promote(rules, game, apostle, promotion)
        }
        Command::ConvertBarbarians { apostle } => {
            promotions::convert_barbarians(rules, game, actor, apostle)
        }
        Command::Condemn { .. } => unreachable!("condemnation has a prepared action"),
        Command::SelectPantheon { belief } => {
            let cost = pantheon_faith_cost(crate::environment::speed_percent(game));
            if matches!(belief.as_str(), "religious_settlements" | "fertility_rites") {
                let kind = if belief == "religious_settlements" {
                    "settler"
                } else {
                    "builder"
                };
                let city = game.players.get(actor).unwrap().capital.unwrap();
                let plot = crate::query::deployment_plot(rules, game, city, kind).unwrap();
                crate::engine::create_unit_in_city(rules, game, actor, kind, plot, city);
            }
            let p = game.players.get_mut(actor).unwrap();
            p.faith -= cost;
            p.pantheon = Some(belief);
            crate::engine::emit_game_event(
                game,
                crate::engine::GameEvent::PantheonFounded { actor },
            );
            crate::environment::historic_moment(
                game,
                actor,
                crate::environment::HistoricMoment::PantheonFounded,
            );
        }
        Command::Found {
            prophet,
            city,
            name,
            additional_belief,
            follower,
        } => {
            let pantheon = game.players.get(actor).unwrap().pantheon.clone().unwrap();
            let id = game.world.religions.insert(Religion {
                founder: actor,
                name,
                beliefs: [pantheon, additional_belief, follower].into(),
                holy_city: Some(city),
            });
            game.players.get_mut(actor).unwrap().religion = Some(id);
            let cities: Vec<_> = game
                .cities
                .iter()
                .filter(|(cid, c)| {
                    c.owner == actor && (*cid == city || holy_site(rules, game, *cid))
                })
                .map(|(id, _)| id)
                .collect();
            for cid in cities {
                force_majority(game, cid, id);
            }
            let plot = game.units.get(prophet).unwrap().plot;
            remove_unit(rules, game, prophet);
            crate::culture::on_person_expenditure(rules, game, actor, plot);
            crate::engine::emit_game_event(
                game,
                crate::engine::GameEvent::ReligionFounded {
                    actor,
                    religion: id,
                    city,
                },
            );
            crate::environment::historic_moment(
                game,
                actor,
                crate::environment::HistoricMoment::ReligionFounded,
            );
        }
        Command::Evangelize { apostle, belief } => {
            let id = game.units.get(apostle).unwrap().religion.unwrap();
            game.world
                .religions
                .get_mut(id)
                .unwrap()
                .beliefs
                .insert(belief);
            remove_unit(rules, game, apostle);
            if game.world.religions.get(id).unwrap().beliefs.len() == 5 {
                crate::engine::emit_game_event(
                    game,
                    crate::engine::GameEvent::ReligionCompleted {
                        actor,
                        religion: id,
                    },
                );
                crate::environment::historic_moment(
                    game,
                    actor,
                    crate::environment::HistoricMoment::ReligionCompleted,
                );
            }
        }
        Command::LaunchInquisition { apostle } => {
            game.systems
                .religion
                .inquisitions
                .insert(game.units.get(apostle).unwrap().religion.unwrap());
            remove_unit(rules, game, apostle);
        }
        Command::Spread { .. } | Command::RemoveHeresy { .. } => {
            unreachable!("active spread has a prepared action")
        }
        Command::Heal { .. } => unreachable!("healing has a prepared action"),
        Command::TheologicalCombat { .. } => unreachable!("combat has a prepared action"),
        Command::Purchase { .. } => unreachable!("purchase has a prepared action"),
    }
    vec!["religion command completed".into()]
}
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    use crate::civilization::traits::{Trait, has as has_trait};
    use crate::production::district_projects;
    reconcile(game);
    promotions::refresh_pilgrims(rules, game);
    grant_pending_units(rules, game);
    struct CityPressureFacts {
        id: CityId,
        plot: PlotId,
        owner: PlayerId,
        majority: Option<ReligionId>,
    }
    // Freeze sources in city ID order for nearby pressure and trade-route lookups.
    let cities: Vec<_> = game
        .cities
        .iter()
        .map(|(id, city)| CityPressureFacts {
            id,
            plot: city.plot,
            owner: city.owner,
            majority: majority(city),
        })
        .collect();
    let mut religion_modifiers = BTreeMap::new();
    let mut additions: BTreeMap<(CityId, ReligionId), i32> = BTreeMap::new();
    for source in &cities {
        let Some(religion) = source.majority else {
            continue;
        };
        let (range, percent, holy_city) =
            *religion_modifiers.entry(religion).or_insert_with(|| {
                let faith = game.world.religions.get(religion).unwrap();
                let range = if faith.beliefs.contains("itinerant_preachers") {
                    13
                } else {
                    10
                };
                let percent = if faith.beliefs.contains("scripture") {
                    let printing = game
                        .players
                        .get(faith.founder)
                        .is_some_and(|p| p.technologies.contains("printing"));
                    if printing { 150 } else { 125 }
                } else {
                    100
                };
                (range, percent, faith.holy_city)
            });
        let has_site = holy_site(rules, game, source.id);
        let jerusalem = crate::diplomacy::has_suzerain_ability(
            game,
            source.owner,
            crate::diplomacy::SuzerainAbility::Jerusalem,
        ) && game
            .players
            .get(source.owner)
            .is_some_and(|p| p.religion == Some(religion))
            && has_site;
        let holy = holy_city == Some(source.id) || jerusalem;
        // Sample the selected order at round upkeep, after production settlement.
        let prayers_multiplier =
            if has_site && district_projects::active(rules, game, source.id, "holy_site_prayers") {
                2
            } else {
                1
            };
        // Holy Cities, Holy Sites, and ordinary cities have separate base rates.
        let base = if holy {
            400
        } else if has_site {
            200
        } else {
            100
        };
        let amount = base * prayers_multiplier * percent / 100
            * crate::diplomacy::religious_pressure_percent(game, source.id)
            / 100;
        for destination in &cities {
            let city = destination.id;
            if city != source.id
                && near(game, source.plot, destination.plot, range)
                && !crate::diplomacy::ignores_foreign_religious_pressure(game, city, religion)
                && !crate::diplomacy::alliance_blocks_religious_pressure(game, city, religion)
            {
                *additions.entry((city, religion)).or_default() += amount
                    * (100
                        + crate::diplomacy::alliance_religious_pressure_percent(
                            game,
                            source.owner,
                            city,
                        ))
                    / 100;
            }
        }
    }
    for (_, route) in game.trade_routes.iter() {
        let multiplier = if game
            .players
            .get(route.owner)
            .is_some_and(|p| has_trait(rules, p, Trait::Dharma))
        {
            2
        } else {
            1
        };
        for (source, dest, amount) in [
            (route.origin, route.destination, 100),
            (route.destination, route.origin, 50),
        ] {
            if let Ok(index) = cities.binary_search_by_key(&source, |city| city.id)
                && let Some(r) = cities[index].majority
                && !crate::diplomacy::alliance_blocks_religious_pressure(game, dest, r)
                && !crate::diplomacy::ignores_foreign_religious_pressure(game, dest, r)
            {
                *additions.entry((dest, r)).or_default() += amount * multiplier;
            }
        }
    }
    for ((city, r), amount) in additions {
        let carry = game
            .systems
            .religion
            .fractional_pressure
            .entry(city)
            .or_default()
            .entry(r)
            .or_default();
        let total = *carry + amount;
        *carry = total % 100;
        if total >= 100 {
            pressure(game, city, r, total / 100, 0);
        }
    }
    for CityPressureFacts { id: city, .. } in cities {
        let pop = game.cities.get(city).unwrap().population;
        let old = game
            .systems
            .religion
            .population
            .get(&city)
            .copied()
            .unwrap_or(pop);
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
/// Local follower and pantheon effects; founder income is credited separately each turn.
pub fn city_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    beliefs::city_yields(rules, game, city)
}
pub fn plot_yields(_rules: &Ruleset, game: &Game, owner: PlayerId, plot: PlotId) -> Yields {
    beliefs::plot_yields(_rules, game, owner, plot)
}
pub(crate) fn pagoda_favor(rules: &Ruleset, game: &Game, actor: PlayerId) -> i64 {
    game.cities
        .iter()
        .filter(|(id, c)| c.owner == actor && building(rules, game, *id, "pagoda"))
        .count() as i64
}
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    grant_pending_units(rules, game);
    let alliance_faith = crate::diplomacy::alliance_religious_faith(game, actor);
    if let Some(p) = game.players.get_mut(actor) {
        p.add_generated_faith_saturating(alliance_faith);
    }
    promotions::refresh_pilgrims(rules, game);
    let yields = founder_recurring_yields(rules, game, actor);
    let difficulty = crate::setup::game_difficulty::modifiers(game, actor);
    let p = game.players.get_mut(actor).unwrap();
    p.add_generated_gold(crate::query::apply_percent(
        yields.gold,
        difficulty.production_gold,
    ));
    p.add_generated_faith(crate::query::apply_percent(
        yields.faith,
        difficulty.science_culture_faith,
    ));
    // Recurring Science/Culture are frozen and credited with city income by settlement.
    vec![]
}
/// Pure founder income; Science/Culture are sampled with ordinary settlement inputs.
pub fn founder_recurring_yields(rules: &Ruleset, game: &Game, actor: PlayerId) -> Yields {
    let Some(religion) = effective_religion(game, actor) else {
        return Yields::ZERO;
    };
    let followers: u32 = game
        .cities
        .iter()
        .map(|(_, c)| c.religion_followers.get(&religion).copied().unwrap_or(0))
        .sum();
    let cities = game
        .cities
        .iter()
        .filter(|(_, c)| majority(c) == Some(religion))
        .count() as i32;
    let gold = if has(game, religion, "tithe") {
        cities * 300
    } else {
        0
    };
    let science = if has(game, religion, "cross_cultural_dialogue") {
        followers as i32 / 4 * 100
    } else {
        0
    };
    let culture = if has(game, religion, "world_church") {
        followers as i32 / 4 * 100
    } else {
        0
    };
    let pilgrimage = if has(game, religion, "pilgrimage") {
        cities * 200
    } else {
        0
    };
    let mut extra = Yields::ZERO;
    for (cid, c) in game
        .cities
        .iter()
        .filter(|(_, c)| majority(c) == Some(religion))
    {
        for id in &c.districts {
            if let Some(d) = game
                .districts
                .get(*id)
                .filter(|d| crate::production::district_operational(d))
            {
                if has(game, religion, "stewardship") {
                    if district_is(rules, &d.kind, "campus") {
                        extra.science += 100;
                    }
                    if district_is(rules, &d.kind, "commercial_hub") {
                        extra.gold += 100;
                    }
                }
                if has(game, religion, "lay_ministry") {
                    if district_is(rules, &d.kind, "theater_square") {
                        extra.culture += 100;
                    }
                    if district_is(rules, &d.kind, "holy_site") {
                        extra.faith += 100;
                    }
                }
            }
        }
        if has(game, religion, "sacred_places") && game.world.wonders.values().any(|&id| id == cid)
        {
            extra += Yields {
                gold: 200,
                science: 200,
                culture: 200,
                faith: 200,
                ..Yields::ZERO
            };
        }
    }
    Yields {
        gold: gold.saturating_add(extra.gold),
        faith: pilgrimage.saturating_add(extra.faith),
        science: science.saturating_add(extra.science),
        culture: culture.saturating_add(extra.culture),
        ..Yields::ZERO
    }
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
