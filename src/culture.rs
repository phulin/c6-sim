//! Typed, deterministic, approximate culture simulation. No native parity claim.
mod roster;
mod turns;
use crate::{ids::*, model::*, rules::*, yields::Yields};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use turns::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Class {
    General,
    Admiral,
    Engineer,
    Merchant,
    Prophet,
    Scientist,
    Writer,
    Artist,
    Musician,
}
impl Class {
    pub const ALL: [Self; 9] = [
        Self::General,
        Self::Admiral,
        Self::Engineer,
        Self::Merchant,
        Self::Prophet,
        Self::Scientist,
        Self::Writer,
        Self::Artist,
        Self::Musician,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Admiral => "admiral",
            Self::Engineer => "engineer",
            Self::Merchant => "merchant",
            Self::Prophet => "prophet",
            Self::Scientist => "scientist",
            Self::Writer => "writer",
            Self::Artist => "artist",
            Self::Musician => "musician",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArtKind {
    Unclassified,
    Religious,
    Portrait,
    Landscape,
    Sculpture,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkKind {
    Writing,
    Art(ArtKind),
    Music,
    Artifact,
    Relic,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersonDef {
    pub id: String,
    pub name: String,
    pub class: Class,
    pub era: Era,
    pub cost: i32,
    pub ability: Ability,
    pub limitations: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Ability {
    Works(Vec<(String, WorkKind)>),
    Boost(String),
    Boosts(Vec<String>),
    WonderProduction(i32),
    Gold(i32),
    FoundReligion,
    NavalPromotion,
    TradeCapacity(u32),
    Unsupported(String),
}
pub use roster::roster;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub claimed: BTreeSet<String>,
    pub skipped: BTreeSet<String>,
    pub trade_capacity: BTreeMap<PlayerId, u32>,
    pub naturalists_purchased: BTreeMap<PlayerId, u32>,
    pub passed: BTreeMap<PlayerId, BTreeSet<String>>,
    pub people: Vec<Person>,
    pub works: Vec<Work>,
    pub sites: BTreeMap<PlotId, Site>,
    pub excavated: BTreeSet<PlotId>,
    pub parks: Vec<Park>,
    pub lifetime_culture: BTreeMap<PlayerId, i64>,
    pub tourism_by_target: BTreeMap<PlayerId, BTreeMap<PlayerId, i64>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Person {
    pub definition: String,
    pub owner: PlayerId,
    pub charges: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Slot {
    pub city: CityId,
    pub building: String,
    pub index: u8,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Work {
    pub name: String,
    pub creator: String,
    pub kind: WorkKind,
    pub era: Era,
    pub origin: PlayerId,
    pub location: Slot,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Site {
    pub era: Era,
    pub civilizations: Vec<PlayerId>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Park {
    pub city: CityId,
    pub plots: [PlotId; 4],
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Payment {
    Points,
    Gold,
    Faith,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    City(CityId),
    Slot(Slot),
    Unit(UnitId),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    PurchaseNaturalist {
        city: CityId,
    },
    Recruit {
        class: Class,
        payment: Payment,
    },
    Pass {
        class: Class,
    },
    Activate {
        person: u32,
        target: Target,
    },
    MoveWork {
        work: u32,
        to: Slot,
    },
    SwapWorks {
        first: u32,
        second: u32,
    },
    Excavate {
        unit: UnitId,
        site: PlotId,
        origin: PlayerId,
        to: Slot,
    },
    FoundPark {
        unit: UnitId,
        city: CityId,
        plots: [PlotId; 4],
    },
}
pub fn candidate(game: &Game, class: Class) -> Option<&'static PersonDef> {
    roster().iter().find(|d| {
        d.class == class
            && !game.systems.culture.claimed.contains(&d.id)
            && !game.systems.culture.skipped.contains(&d.id)
    })
}
fn owned(game: &Game, actor: PlayerId, city: CityId) -> bool {
    game.cities.get(city).is_some_and(|c| c.owner == actor)
}
fn building(game: &Game, city: CityId, key: &str) -> bool {
    if key == "palace" {
        return game.cities.get(city).is_some_and(|c| c.capital);
    }
    if game.world.wonders.get(key) == Some(&city) {
        return true;
    }
    game.cities.get(city).is_some_and(|c| {
        c.districts.iter().any(|d| {
            game.districts
                .get(*d)
                .is_some_and(|d| !d.pillaged && d.buildings.contains(key))
        })
    })
}
pub fn slots(game: &Game, city: CityId) -> Vec<Slot> {
    let mut out = vec![];
    for (key, n) in [
        ("palace", 1),
        ("hermitage", 4),
        ("oxford_university", 2),
        ("amphitheater", 2),
        ("art_museum", 3),
        ("archaeological_museum", 3),
        ("broadcast_center", 1),
        ("temple", 1),
    ] {
        if building(game, city, key) {
            for index in 0..n {
                out.push(Slot {
                    city,
                    building: key.into(),
                    index,
                });
            }
        }
    }
    out
}
fn accepts(slot: &Slot, kind: WorkKind) -> bool {
    if slot.building == "palace" {
        return true;
    }
    if slot.building == "hermitage" {
        return matches!(kind, WorkKind::Art(_));
    }
    if slot.building == "oxford_university" {
        return kind == WorkKind::Writing;
    }
    matches!(
        (slot.building.as_str(), kind),
        ("amphitheater", WorkKind::Writing)
            | ("art_museum", WorkKind::Art(_))
            | ("archaeological_museum", WorkKind::Artifact)
            | ("broadcast_center", WorkKind::Music)
            | ("temple", WorkKind::Relic)
    )
}
fn slot_valid(game: &Game, actor: PlayerId, slot: &Slot, kind: WorkKind) -> bool {
    owned(game, actor, slot.city) && slots(game, slot.city).contains(slot) && accepts(slot, kind)
}
fn free(game: &Game, slot: &Slot) -> bool {
    !game
        .systems
        .culture
        .works
        .iter()
        .any(|w| w.location == *slot)
}
pub fn patronage_cost(game: &Game, actor: PlayerId, d: &PersonDef) -> i32 {
    let n = game
        .players
        .get(actor)
        .and_then(|p| p.great_people_points.get(d.class.key()))
        .copied()
        .unwrap_or(0);
    (d.cost - n).max(0).saturating_mul(2).saturating_add(20000)
}
pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    let p = game.players.get(actor).ok_or("unknown culture actor")?;
    if !p.alive || p.kind != PlayerKind::Major {
        return Err("living major required".into());
    }
    let valid = match cmd {
        Command::PurchaseNaturalist { city } => {
            owned(game, actor, *city)
                && p.civics.contains("conservation")
                && p.faith >= naturalist_cost(game, actor)
                && crate::query::deployment_plot(rules, game, *city, "naturalist").is_some()
        }
        Command::Recruit { class, payment } => candidate(game, *class).is_some_and(|d| {
            !p.cities.is_empty()
                && (*class != Class::Prophet
                    || (p.religion.is_none()
                        && !p.units.iter().any(|u| {
                            game.units
                                .get(*u)
                                .is_some_and(|u| u.kind == "great_prophet")
                        })
                        && game.world.religions.len()
                            < game
                                .players
                                .iter()
                                .filter(|(_, q)| q.kind == PlayerKind::Major)
                                .count()
                                .div_ceil(2)
                                .max(1)
                        && p.capital.is_some_and(|c| {
                            crate::query::deployment_plot(rules, game, c, "great_prophet").is_some()
                        })))
                && !game
                    .systems
                    .culture
                    .passed
                    .get(&actor)
                    .is_some_and(|s| s.contains(&d.id))
                && match payment {
                    Payment::Points => {
                        p.great_people_points.get(class.key()).copied().unwrap_or(0) >= d.cost
                    }
                    Payment::Gold => p.gold >= patronage_cost(game, actor, d),
                    Payment::Faith => p.faith >= patronage_cost(game, actor, d),
                }
        }),
        Command::Pass { class } => candidate(game, *class).is_some_and(|d| {
            p.great_people_points.get(class.key()).copied().unwrap_or(0) >= d.cost
                && !game
                    .systems
                    .culture
                    .passed
                    .get(&actor)
                    .is_some_and(|s| s.contains(&d.id))
        }),
        Command::Activate { person, target } => game
            .systems
            .culture
            .people
            .get(*person as usize)
            .filter(|x| x.owner == actor && x.charges > 0)
            .and_then(|person| {
                roster()
                    .iter()
                    .find(|d| d.id == person.definition)
                    .map(|d| (person, d))
            })
            .is_some_and(|(person, d)| match (&d.ability, target) {
                (Ability::Works(works), Target::Slot(s)) => works
                    .len()
                    .checked_sub(person.charges as usize)
                    .and_then(|i| works.get(i))
                    .is_some_and(|w| slot_valid(game, actor, s, w.1) && free(game, s)),
                (Ability::Boost(key), Target::City(c)) => {
                    owned(game, actor, *c)
                        && building(game, *c, "library")
                        && rules.technologies.contains_key(key)
                        && !p.technologies.contains(key)
                        && !p.boosted_techs.contains(key)
                }
                (Ability::Boosts(keys), Target::City(c)) => {
                    owned(game, actor, *c)
                        && building(game, *c, "library")
                        && keys.iter().any(|key| {
                            rules.technologies.contains_key(key)
                                && !p.technologies.contains(key)
                                && !p.boosted_techs.contains(key)
                        })
                }
                (Ability::WonderProduction(_), Target::City(c)) => {
                    owned(game, actor, *c)
                        && game.cities.get(*c).is_some_and(|c| {
                            matches!(c.production, Some(Production::Wonder { .. }))
                        })
                }
                (Ability::Gold(_) | Ability::TradeCapacity(_), Target::City(c)) => {
                    owned(game, actor, *c) && building(game, *c, "market")
                }
                (Ability::NavalPromotion, Target::Unit(u)) => game.units.get(*u).is_some_and(|u| {
                    u.owner == actor
                        && rules
                            .units
                            .get(&u.kind)
                            .is_some_and(|d| d.domain == Domain::Sea)
                }),
                _ => false,
            }),
        Command::MoveWork { work, to } => game
            .systems
            .culture
            .works
            .get(*work as usize)
            .is_some_and(|w| {
                owned(game, actor, w.location.city)
                    && slot_valid(game, actor, to, w.kind)
                    && free(game, to)
            }),
        Command::SwapWorks { first, second } => {
            first != second
                && game
                    .systems
                    .culture
                    .works
                    .get(*first as usize)
                    .zip(game.systems.culture.works.get(*second as usize))
                    .is_some_and(|(a, b)| {
                        slot_valid(game, actor, &a.location, b.kind)
                            && slot_valid(game, actor, &b.location, a.kind)
                    })
        }
        Command::Excavate {
            unit,
            site,
            origin,
            to,
        } => {
            p.civics.contains("natural_history")
                && slot_valid(game, actor, to, WorkKind::Artifact)
                && free(game, to)
                && p.visible.contains(site)
                && game
                    .systems
                    .culture
                    .sites
                    .get(site)
                    .is_some_and(|s| s.civilizations.contains(origin))
                && game.units.get(*unit).is_some_and(|u| {
                    u.owner == actor
                        && u.kind == "archaeologist"
                        && u.charges > 0
                        && u.movement > 0
                        && u.plot == *site
                })
                && game
                    .board
                    .get(*site)
                    .is_some_and(|t| t.owner.is_none_or(|o| o == actor))
        }
        Command::FoundPark { unit, city, plots } => park_valid(game, actor, *unit, *city, plots),
    };
    if valid {
        Ok(())
    } else {
        Err("culture command prerequisites unmet or ability unsupported".into())
    }
}
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    match cmd {
        Command::PurchaseNaturalist { city } => {
            let cost = naturalist_cost(game, actor);
            let plot = crate::query::deployment_plot(rules, game, city, "naturalist").unwrap();
            let id = game.units.insert(Unit {
                owner: actor,
                kind: "naturalist".into(),
                plot,
                hp: 100,
                movement: rules.units["naturalist"].movement,
                charges: 1,
                ..Unit::default()
            });
            let p = game.players.get_mut(actor).unwrap();
            p.faith -= cost;
            p.units.push(id);
            *game
                .systems
                .culture
                .naturalists_purchased
                .entry(actor)
                .or_default() += 1;
        }
        Command::Recruit { class, payment } => {
            let d = candidate(game, class).unwrap();
            let cost = patronage_cost(game, actor, d);
            let p = game.players.get_mut(actor).unwrap();
            match payment {
                Payment::Points => {
                    *p.great_people_points.entry(class.key().into()).or_default() -= d.cost
                }
                Payment::Gold => p.gold -= cost,
                Payment::Faith => p.faith -= cost,
            };
            let charges = match &d.ability {
                Ability::Works(w) => w.len() as u32,
                Ability::FoundReligion => 0,
                Ability::WonderProduction(_) => 2,
                _ => 1,
            };
            if class == Class::Prophet {
                let city = game.players.get(actor).unwrap().capital.unwrap();
                let plot =
                    crate::query::deployment_plot(rules, game, city, "great_prophet").unwrap();
                let def = &rules.units["great_prophet"];
                let unit = game.units.insert(Unit {
                    owner: actor,
                    kind: "great_prophet".into(),
                    plot,
                    hp: 100,
                    movement: def.movement,
                    charges: 1,
                    ..Unit::default()
                });
                game.players.get_mut(actor).unwrap().units.push(unit);
            }
            game.systems.culture.claimed.insert(d.id.clone());
            game.world.great_people_claimed.insert(d.id.clone());
            game.systems.culture.people.push(Person {
                definition: d.id.clone(),
                owner: actor,
                charges,
            });
            use crate::research_boosts::{Event, Historical};
            let event = match class {
                Class::Scientist => Some(Historical::GreatScientistRecruited),
                Class::Artist => Some(Historical::GreatArtistRecruited),
                Class::Musician => Some(Historical::GreatMusicianRecruited),
                Class::Merchant => Some(Historical::GreatMerchantRecruited),
                Class::Prophet => Some(Historical::GreatProphetRecruited),
                _ => None,
            };
            if let Some(event) = event {
                crate::research_boosts::record(game, actor, Event::Occurred(event));
            }
        }
        Command::Pass { class } => {
            let d = candidate(game, class).unwrap();
            game.systems
                .culture
                .passed
                .entry(actor)
                .or_default()
                .insert(d.id.clone());
            if game
                .players
                .iter()
                .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
                .all(|(id, _)| {
                    game.systems
                        .culture
                        .passed
                        .get(&id)
                        .is_some_and(|s| s.contains(&d.id))
                })
            {
                game.systems.culture.skipped.insert(d.id.clone());
            }
        }
        Command::Activate { person, target } => {
            let owned_person = game.systems.culture.people[person as usize].clone();
            let d = roster()
                .iter()
                .find(|d| d.id == owned_person.definition)
                .unwrap();
            match (d.ability.clone(), target) {
                (Ability::Works(works), Target::Slot(location)) => {
                    let (name, kind) = works[works.len() - owned_person.charges as usize].clone();
                    game.systems.culture.works.push(Work {
                        name,
                        kind,
                        creator: d.id.clone(),
                        era: d.era,
                        origin: actor,
                        location,
                    });
                }
                (Ability::Boost(key), _) => {
                    game.players
                        .get_mut(actor)
                        .unwrap()
                        .boosted_techs
                        .insert(key);
                }
                (Ability::Boosts(keys), _) => {
                    let p = game.players.get_mut(actor).unwrap();
                    for key in keys {
                        if rules.technologies.contains_key(&key) && !p.technologies.contains(&key) {
                            p.boosted_techs.insert(key);
                        }
                    }
                }
                (Ability::WonderProduction(n), Target::City(c)) => {
                    game.cities.get_mut(c).unwrap().production_progress += n
                }
                (Ability::Gold(n), _) => game.players.get_mut(actor).unwrap().gold += n,
                (Ability::NavalPromotion, Target::Unit(u)) => {
                    let u = game.units.get_mut(u).unwrap();
                    u.experience = u.experience.max(15 * (u.promotions.len() as u32 + 1));
                }
                (Ability::TradeCapacity(n), Target::City(_)) => {
                    *game
                        .systems
                        .culture
                        .trade_capacity
                        .entry(actor)
                        .or_default() += n;
                }
                _ => unreachable!("apply requires successful validation"),
            }
            game.systems.culture.people[person as usize].charges -= 1;
        }
        Command::MoveWork { work, to } => game.systems.culture.works[work as usize].location = to,
        Command::SwapWorks { first, second } => {
            let a = game.systems.culture.works[first as usize].location.clone();
            let b = game.systems.culture.works[second as usize].location.clone();
            game.systems.culture.works[first as usize].location = b;
            game.systems.culture.works[second as usize].location = a;
        }
        Command::Excavate {
            unit,
            site,
            origin,
            to,
        } => {
            let s = game.systems.culture.sites.remove(&site).unwrap();
            game.systems.culture.excavated.insert(site);
            game.systems.culture.works.push(Work {
                name: format!("Artifact from site {}", site.0),
                creator: format!("site_{}", site.0),
                kind: WorkKind::Artifact,
                era: s.era,
                origin,
                location: to,
            });
            consume_unit(game, actor, unit);
            crate::research_boosts::record(
                game,
                actor,
                crate::research_boosts::Event::Occurred(
                    crate::research_boosts::Historical::ArtifactExtracted,
                ),
            );
        }
        Command::FoundPark { unit, city, plots } => {
            game.systems.culture.parks.push(Park { city, plots });
            consume_unit(game, actor, unit);
        }
    }
    vec!["culture action completed".into()]
}
fn consume_unit(game: &mut Game, actor: PlayerId, id: UnitId) {
    let u = game.units.get_mut(id).unwrap();
    u.charges -= 1;
    u.movement = 0;
    if u.charges == 0 {
        game.units.remove(id);
        game.players
            .get_mut(actor)
            .unwrap()
            .units
            .retain(|u| *u != id);
    }
}

pub fn naturalist_cost(game: &Game, actor: PlayerId) -> i32 {
    60000i32.saturating_add(
        game.systems
            .culture
            .naturalists_purchased
            .get(&actor)
            .copied()
            .unwrap_or(0)
            .min(100000) as i32
            * 10000,
    )
}
pub fn unit_available(game: &Game, city: CityId, kind: &str) -> bool {
    match kind {
        "naturalist" => false,
        "archaeologist" => building(game, city, "archaeological_museum"),
        _ => true,
    }
}
