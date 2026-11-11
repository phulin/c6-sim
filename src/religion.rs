//! Deterministic, approximate religion rules; see docs/religion.md for scope.
mod beliefs;
mod effects;
mod promotions;
mod view;
use crate::lifecycle::remove_unit;
use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
pub(crate) use beliefs::housing_sources;
pub use beliefs::{Belief, Category, beliefs, install_rules, unsupported_beliefs};
pub use effects::*;
pub use promotions::{apostle_promotions, promotion_choices};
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
fn definition(key: &str) -> Option<Belief> {
    beliefs().into_iter().find(|b| b.key == key)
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
pub fn purchase_cost(rules: &Ruleset, game: &Game, city: CityId, kind: &str) -> Option<i32> {
    let c = game.cities.get(city)?;
    let religion = majority(c)?;
    let actor = c.owner;
    if !matches!(
        kind,
        "missionary" | "apostle" | "guru" | "inquisitor" | "warrior_monk"
    ) {
        return None;
    }
    let base = i64::from(rules.units.get(kind)?.faith_cost);
    if base <= 0 {
        return None;
    }
    let count = i64::from(
        game.systems
            .religion
            .purchase_counts
            .get(&actor)
            .and_then(|v| v.get(kind))
            .copied()
            .unwrap_or(0),
    );
    let mut cost = base
        + if kind == "warrior_monk" {
            0
        } else {
            count * 500
        };
    if game
        .players
        .get(actor)
        .is_some_and(|p| p.active_government() == Some("theocracy"))
    {
        cost = cost * 85 / 100;
    }
    let wonder_discount: i32 = crate::ordinary_content::wonder_effects(rules, game, actor)
        .filter_map(|(_, _, effect)| match effect {
            crate::ordinary_content::WonderEffect::ReligiousUnitPurchaseDiscount(key, percent)
                if key == kind =>
            {
                Some(*percent)
            }
            _ => None,
        })
        .sum();
    cost = cost * i64::from((100 - wonder_discount).max(0)) / 100;
    if kind == "warrior_monk" {
        cost =
            cost * i64::from(
                (100 - crate::diplomacy::citystate_unit_purchase_discount(game, city)).max(0),
            ) / 100;
    }
    cost = cost * i64::from(crate::environment::speed_percent(game)) / 100;
    if has(game, religion, "holy_order")
        && effective_religion(game, actor) == Some(religion)
        && matches!(kind, "missionary" | "apostle")
    {
        cost = cost * 70 / 100;
    }
    let policy = crate::ordinary_content::unit_production_cost_percent(rules, game, actor, kind);
    i32::try_from(cost * i64::from(100 + policy) / 100).ok()
}

pub fn purchase_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    kind: &str,
) -> Result<(), String> {
    let c = game
        .cities
        .get(city)
        .filter(|c| c.owner == actor)
        .ok_or("owned city required")?;
    let religion = majority(c).ok_or("city requires a majority religion")?;
    if !holy_site(rules, game, city)
        || !building(
            rules,
            game,
            city,
            if kind == "missionary" {
                "shrine"
            } else {
                "temple"
            },
        )
    {
        return Err("active Holy Site and shrine/temple required".into());
    }
    if kind == "inquisitor" && !game.systems.religion.inquisitions.contains(&religion) {
        return Err("religion has not launched an inquisition".into());
    }
    if kind == "warrior_monk" && !beliefs::follower_belief_active(game, city, "warrior_monks") {
        return Err("Warrior Monks belief required".into());
    }
    let cost = purchase_cost(rules, game, city, kind).ok_or("unsupported religious unit")?;
    if game.players.get(actor).is_none_or(|p| p.faith < cost) {
        return Err("insufficient faith".into());
    }
    if kind == "warrior_monk" {
        return crate::query::deployment_plot(rules, game, city, kind)
            .map(|_| ())
            .ok_or("no legal Warrior Monk deployment".into());
    }
    if game.units.iter().any(|(_, u)| {
        u.plot == c.plot
            && matches!(
                u.kind.as_str(),
                "missionary" | "apostle" | "guru" | "inquisitor"
            )
    }) {
        return Err("religious unit occupies city".into());
    }
    Ok(())
}
pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    let p = game
        .players
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
        .ok_or("living major player required")?;
    match cmd {
        Command::Promote { apostle, promotion } => {
            promotions::validate_promotion(game, actor, *apostle, promotion)?
        }
        Command::ConvertBarbarians { apostle } => {
            promotions::validate_conversion(rules, game, actor, *apostle)?
        }
        Command::Condemn {
            military,
            religious,
        } => promotions::validate_condemn(rules, game, actor, *military, *religious)?,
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
            if p.pantheon.is_some()
                || p.faith < 2500
                || !available(rules, game, belief, Category::Pantheon)
            {
                return Err(
                    "pantheon requires 25 faith and an unclaimed supported pantheon".into(),
                );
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
        Command::Spread { unit: id, city } | Command::RemoveHeresy { unit: id, city } => {
            let u = unit(game, actor, *id, None)?;
            let c = game.cities.get(*city).ok_or("unknown city")?;
            let allowed = if matches!(cmd, Command::RemoveHeresy { .. }) {
                u.kind == "inquisitor" && c.owner == actor
            } else {
                matches!(u.kind.as_str(), "missionary" | "apostle")
            };
            if !allowed
                || u.religion.is_none()
                || u.charges == 0
                || u.movement.is_empty()
                || !near(game, u.plot, c.plot, 1)
                || !p.visible.contains(&c.plot)
            {
                return Err("visible adjacent city and religious charge required".into());
            }
        }
        Command::Heal { guru } => {
            let u = unit(game, actor, *guru, Some("guru"))?;
            if u.charges == 0
                || u.religion.is_none()
                || u.movement.is_empty()
                || !game.units.iter().any(|(_, v)| {
                    friendly_religious(game, actor, v)
                        && v.religion == u.religion
                        && v.hp < 100
                        && near(game, u.plot, v.plot, 1)
                })
            {
                return Err("guru requires charge and nearby damaged unit of same religion".into());
            }
        }
        Command::TheologicalCombat { attacker, defender } => {
            let a = unit(game, actor, *attacker, None)?;
            let b = game.units.get(*defender).ok_or("unknown defender")?;
            let inquisitor_ok = a.kind == "inquisitor";
            if !(a.kind == "apostle" || inquisitor_ok)
                || a.attacks_remaining == 0
                || a.movement.is_empty()
                || a.religion.is_none()
                || b.hp <= 0
                || b.religion.is_none()
                || a.religion == b.religion
                || a.owner == b.owner
                || crate::diplomacy::alliance_no_religious_pressure(game, a.owner, b.owner)
                || (a.embarked && b.embarked)
                || game.board.get(b.plot).is_some_and(|p| {
                    p.city
                        .and_then(|id| game.cities.get(id))
                        .is_some_and(|c| c.owner != actor)
                        || p.district
                            .and_then(|id| game.districts.get(id))
                            .is_some_and(|d| {
                                district_is(rules, &d.kind, "encampment")
                                    && game.cities.get(d.city).is_some_and(|c| c.owner != actor)
                            })
                })
                || !matches!(
                    b.kind.as_str(),
                    "missionary" | "apostle" | "guru" | "inquisitor"
                )
                || !near(game, a.plot, b.plot, 1)
                || !p.visible.contains(&b.plot)
            {
                return Err("adjacent visible opposing religious unit and apostle/inquisitor attack required".into());
            }
        }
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
    let Some(religion) = game.cities.get(city).and_then(majority) else {
        return;
    };
    // Unchanged-majority calls are not conversions and must not consume histories.
    if before == Some(religion) {
        return;
    }
    crate::engine::emit_game_event(
        game,
        crate::engine::GameEvent::ReligionConverted {
            actor: converter,
            source,
            city,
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

pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    // Defense in depth for direct library callers: failed commands are atomic.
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
        Command::Condemn {
            military,
            religious,
        } => promotions::condemn(rules, game, military, religious),
        Command::SelectPantheon { belief } => {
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
            p.faith -= 2500;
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
        Command::Spread { unit, city } => {
            let u = game.units.get(unit).unwrap().clone();
            let id = u.religion.unwrap();
            let before = majority(game.cities.get(city).unwrap());
            let foreign = game.cities.get(city).unwrap().owner != actor;
            let multiplier = if foreign && u.promotions.contains("translator") {
                3
            } else {
                1
            };
            let amount = (i64::from(u.religious_strength.max(1)) * i64::from(u.hp) * 2 * multiplier
                / 100)
                .clamp(0, i64::from(i32::MAX)) as i32;
            pressure_by(
                game,
                city,
                id,
                amount,
                if u.promotions.contains("proselytizer") {
                    75
                } else if u.kind == "apostle" {
                    25
                } else {
                    10
                },
                Some(actor),
                ConversionSource::Spread,
            );
            if before != Some(id)
                && majority(game.cities.get(city).unwrap()) == Some(id)
                && u.promotions.contains("indulgence_vendor")
                && game.systems.religion.indulgence_cities.insert((unit, city))
            {
                game.players
                    .get_mut(actor)
                    .unwrap()
                    .add_generated_gold(10000);
            }
            charge(rules, game, unit);
        }
        Command::RemoveHeresy { unit, city } => {
            let id = game.units.get(unit).unwrap().religion.unwrap();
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
                carry.retain(|religion, _| *religion == id);
            }
            pressure_by(
                game,
                city,
                id,
                0,
                if full_removal { 100 } else { 75 },
                Some(actor),
                ConversionSource::RemoveHeresy,
            );
            charge(rules, game, unit);
        }
        Command::Heal { guru } => {
            let u = game.units.get(guru).unwrap().clone();
            let ids: Vec<_> = game
                .units
                .iter()
                .filter(|(_, v)| {
                    friendly_religious(game, actor, v)
                        && v.religion == u.religion
                        && near(game, u.plot, v.plot, 1)
                })
                .map(|(id, _)| id)
                .collect();
            for id in ids {
                let v = game.units.get_mut(id).unwrap();
                v.hp = (v.hp + 40).min(100);
            }
            charge(rules, game, guru);
        }
        Command::TheologicalCombat { attacker, defender } => {
            let a = game.units.get(attacker).unwrap().clone();
            let b = game.units.get(defender).unwrap().clone();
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
                &a,
                Some(b.owner),
            );
            let civ_b = crate::civilization::complete::religious_strength_bonus(
                rules,
                game,
                &b,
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
            let delta = strength(&a) + civ_a - civ_b + aura_a - aura_b
                + strength_bonus(rules, game, &a)
                + tactical_strength(rules, game, attacker, defender, false)
                + crate::diplomacy::alliance_religious_combat_bonus(
                    game,
                    a.owner,
                    b.religion.unwrap(),
                )
                - strength(&b)
                - crate::diplomacy::alliance_religious_combat_bonus(
                    game,
                    b.owner,
                    a.religion.unwrap(),
                )
                - strength_bonus(rules, game, &b)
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
            if game.units.get(defender).unwrap().hp <= 0 && game.units.get(attacker).unwrap().hp > 0
            {
                game.units.get_mut(attacker).unwrap().mark_activity();
                game.units.get_mut(attacker).unwrap().plot = b.plot;
            }
            for (id, loser, winner) in [(attacker, &a, &b), (defender, &b, &a)] {
                if game.units.get(id).is_some_and(|u| u.hp <= 0) {
                    let lost = loser.religion.unwrap();
                    let won = winner.religion.unwrap();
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
                    if loser.promotions.contains("martyr") {
                        let city = game.players.get(loser.owner).and_then(|p| p.capital);
                        crate::culture::create_relic(game, loser.owner, city);
                    }
                    remove_unit(rules, game, id);
                }
            }
            crate::engine::emit_game_event(
                game,
                crate::engine::GameEvent::TheologicalCombat {
                    actor,
                    attacker,
                    defender,
                    defender_owner: b.owner,
                    defender_killed: !game.units.contains(defender),
                    plot: b.plot,
                },
            );
        }
        Command::Purchase { city, kind } => {
            let cost = purchase_cost(rules, game, city, &kind).unwrap();
            let c = game.cities.get(city).unwrap();
            let religion = majority(c).unwrap();
            let plot = if kind == "warrior_monk" {
                crate::query::deployment_plot(rules, game, city, &kind).unwrap()
            } else {
                c.plot
            };
            let id = crate::engine::create_unit_in_city(rules, game, actor, &kind, plot, city);
            let u = game.units.get_mut(id).unwrap();
            u.religion = Some(religion);
            game.players.get_mut(actor).unwrap().faith -= cost;
            *game
                .systems
                .religion
                .purchase_counts
                .entry(actor)
                .or_default()
                .entry(kind.clone())
                .or_default() += 1;
            unit_created(rules, game, id, city);

            if let Some(stats) = crate::query::unit_stats(rules, game, id) {
                game.units
                    .get_mut(id)
                    .unwrap()
                    .reset_movement(stats.movement);
            }
        }
    }
    vec!["religion command completed".into()]
}
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    reconcile(game);
    promotions::refresh_pilgrims(rules, game);
    grant_pending_units(rules, game);
    let sources: Vec<_> = game
        .cities
        .iter()
        .filter_map(|(id, c)| majority(c).map(|r| (id, c.plot, r)))
        .collect();
    let cities: Vec<_> = game.cities.ids().collect();
    // Freeze all sources before applying pressure, avoiding iteration-order propagation.
    let mut additions: BTreeMap<(CityId, ReligionId), i32> = BTreeMap::new();
    for &(source, origin, religion) in &sources {
        let range = if has(game, religion, "itinerant_preachers") {
            13
        } else {
            10
        };
        let founder = game.world.religions.get(religion).unwrap().founder;
        let printing = game
            .players
            .get(founder)
            .is_some_and(|p| p.technologies.contains("printing"));
        let percent = if has(game, religion, "scripture") {
            if printing { 150 } else { 125 }
        } else {
            100
        };
        let source_owner = game.cities.get(source).unwrap().owner;
        let jerusalem = crate::diplomacy::has_suzerain_ability(
            game,
            source_owner,
            crate::diplomacy::SuzerainAbility::Jerusalem,
        ) && game
            .players
            .get(source_owner)
            .is_some_and(|p| p.religion == Some(religion))
            && holy_site(rules, game, source);
        let holy =
            game.world.religions.get(religion).unwrap().holy_city == Some(source) || jerusalem;
        let base =
            100 * if holy { 4 } else { 1 } * if holy_site(rules, game, source) { 2 } else { 1 };
        let amount =
            base * percent / 100 * crate::diplomacy::religious_pressure_percent(game, source) / 100;
        for &city in &cities {
            if city != source
                && near(game, origin, game.cities.get(city).unwrap().plot, range)
                && !crate::diplomacy::ignores_foreign_religious_pressure(game, city, religion)
                && !crate::diplomacy::alliance_blocks_religious_pressure(game, city, religion)
            {
                *additions.entry((city, religion)).or_default() += amount
                    * (100
                        + crate::diplomacy::alliance_religious_pressure_percent(
                            game,
                            source_owner,
                            city,
                        ))
                    / 100;
            }
        }
    }
    for (_, route) in game.trade_routes.iter() {
        for (source, dest, amount) in [
            (route.origin, route.destination, 100),
            (route.destination, route.origin, 50),
        ] {
            if let Some(r) = sources
                .iter()
                .find_map(|&(id, _, r)| (id == source).then_some(r))
            {
                let india = game
                    .players
                    .get(route.owner)
                    .is_some_and(|p| p.civilization == "india");
                if !crate::diplomacy::alliance_blocks_religious_pressure(game, dest, r)
                    && !crate::diplomacy::ignores_foreign_religious_pressure(game, dest, r)
                {
                    *additions.entry((dest, r)).or_default() += amount * if india { 2 } else { 1 };
                }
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
    for city in cities {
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
                if near(game, u.plot, c.plot, 1) {
                    if u.kind == "inquisitor" {
                        out.push(Command::RemoveHeresy { unit: id, city });
                    } else {
                        out.push(Command::Spread { unit: id, city });
                    }
                }
            }
        }
        if u.attacks_remaining > 0
            && !u.movement.is_empty()
            && matches!(u.kind.as_str(), "apostle" | "inquisitor")
        {
            for (defender, v) in game
                .units
                .iter()
                .filter(|(_, v)| p.visible.contains(&v.plot))
            {
                if near(game, u.plot, v.plot, 1) {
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
        for kind in [
            "missionary",
            "apostle",
            "guru",
            "inquisitor",
            "warrior_monk",
        ] {
            out.push(Command::Purchase {
                city,
                kind: kind.into(),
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
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    grant_pending_units(rules, game);
    // Buildings and healing apply to owners regardless of whether they founded a faith.
    let alliance_faith = crate::diplomacy::alliance_religious_faith(game, actor);
    let favor = game
        .cities
        .iter()
        .filter(|(id, c)| c.owner == actor && building(rules, game, *id, "pagoda"))
        .count() as i32;
    crate::congress::add_favor(game, actor, favor);
    if let Some(p) = game.players.get_mut(actor) {
        p.add_generated_faith_saturating(alliance_faith);
    }
    promotions::refresh_pilgrims(rules, game);
    let yields = founder_recurring_yields(rules, game, actor);
    let p = game.players.get_mut(actor).unwrap();
    p.add_generated_gold(yields.gold);
    p.add_generated_faith(yields.faith);
    // Recurring Science is frozen and credited with city income by settlement.
    crate::research::credit_yields(rules, game, actor, 0, yields.culture);
    vec![]
}
/// Pure founder income, sampled with the settlement's ordinary Science inputs.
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
    use crate::modifier::{Context, Effect, Target};
    let Some(p) = game.players.get(u.owner) else {
        return 0;
    };
    let context = Context {
        terrain: game.board.get(u.plot).map(|p| p.terrain),
        technologies: Some(&p.technologies),
        civics: Some(&p.civics),
        unit_class: Some("religious"),
        at_war: game
            .players
            .ids()
            .any(|id| crate::systems::is_at_war(game, u.owner, id)),
        ..Context::default()
    };
    let mut modifiers: Vec<_> = p
        .modifiers
        .iter()
        .chain(crate::civilization::modifiers(rules, p))
        .collect();
    if let Some(gov) = p
        .active_government()
        .and_then(|key| rules.governments.get(key))
    {
        modifiers.extend(gov.modifiers.iter());
    }
    for policy in &p.policies {
        if let Some(def) = rules.policies.get(policy) {
            modifiers.extend(def.modifiers.iter());
        }
    }
    let modifier_bonus: i32 = modifiers
        .into_iter()
        .filter(|m| m.target == Target::Unit && m.condition.matches(&context))
        .filter_map(|m| {
            if let Effect::ReligiousStrength(n) = m.effect {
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
    let fallback_government = if p.active_government() == Some("theocracy")
        && !rules.governments.get(&p.government).is_some_and(|g| {
            g.modifiers
                .iter()
                .any(|m| matches!(m.effect, Effect::ReligiousStrength(_)))
        }) {
        5
    } else {
        0
    };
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
    let typed: i32 = p
        .policies
        .iter()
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
    modifier_bonus + governor + fallback_government + typed
}
