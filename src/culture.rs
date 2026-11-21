//! Typed, deterministic, approximate culture simulation. No native parity claim.
mod archaeology;
pub use archaeology::*;
mod corporations;
mod dominance;
pub use dominance::{DominanceFacts, culturally_dominates};
mod options;
mod people;
pub use corporations::*;
pub use options::*;
mod roster;
mod tourism;
pub use people::*;
pub use tourism::*;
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
    Product,
}
/// Immutable stock-catalog eligibility; rewards remain separate effects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivationSite {
    #[default]
    Ordinary,
    FriendlyForeignCampus,
    OwnedTheaterWithArtifacts,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersonDef {
    #[serde(default)]
    pub activation_site: ActivationSite,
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
    FoundReligion,
    Effects(Vec<PersonEffect>),
}
pub use roster::roster;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub corporations: CorporationState,
    #[serde(default)]
    pub people_effects: PeopleState,
    #[serde(default)]
    pub work_created_turn: BTreeMap<u32, u32>,
    #[serde(default)]
    pub archaeologist_museum: BTreeMap<UnitId, CityId>,
    #[serde(default)]
    pub initial_major_count: Option<u32>,
    #[serde(default)]
    pub rock_bands: crate::rock_bands::State,
    #[serde(default)]
    pub destroyed_works: BTreeSet<u32>,
    pub claimed: BTreeSet<String>,
    pub skipped: BTreeSet<String>,
    pub trade_capacity: BTreeMap<PlayerId, u32>,
    pub naturalists_purchased: BTreeMap<PlayerId, u32>,
    pub passed: BTreeMap<PlayerId, BTreeSet<String>>,
    pub people: Vec<Person>,
    pub works: Vec<Work>,
    pub sites: BTreeMap<PlotId, Site>,
    /// Depleted by extraction or neutral destruction; never respawned.
    pub exhausted_sites: BTreeSet<PlotId>,
    pub parks: Vec<Park>,
    pub lifetime_culture: BTreeMap<PlayerId, i64>,
    pub tourism_by_target: BTreeMap<PlayerId, BTreeMap<PlayerId, i64>>,
}

pub(crate) fn unit_removed(game: &mut Game, unit: UnitId) {
    let state = &mut game.systems.culture;
    state.rock_bands.bands.remove(&unit);
    state.archaeologist_museum.remove(&unit);
    state.people_effects.unit_experience_percent.remove(&unit);
    state.people_effects.unit_movement.remove(&unit);
    for person in &mut state.people {
        if person.location == PersonLocation::Unit(unit) {
            person.location = PersonLocation::Retired;
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Person {
    pub definition: String,
    pub owner: PlayerId,
    pub charges: u32,
    pub location: PersonLocation,
    #[serde(default)]
    pub activations: u32,
    #[serde(default)]
    pub charge_grants: BTreeMap<ChargeGrantSource, ChargeGrantState>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Slot {
    pub city: CityId,
    pub building: String,
    pub index: u8,
}
/// One authoritative location: reserves are owned assets without physical slots.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkLocation {
    Slotted(Slot),
    Reserve { owner: PlayerId },
}
impl From<Slot> for WorkLocation {
    fn from(slot: Slot) -> Self { Self::Slotted(slot) }
}
impl PartialEq<Slot> for WorkLocation {
    fn eq(&self, slot: &Slot) -> bool { self.slot() == Some(slot) }
}
impl WorkLocation {
    pub fn slot(&self) -> Option<&Slot> {
        match self { Self::Slotted(slot) => Some(slot), Self::Reserve { .. } => None }
    }
    pub fn city(&self) -> Option<CityId> { self.slot().map(|s| s.city) }
    pub fn building(&self) -> Option<&str> { self.slot().map(|s| s.building.as_str()) }
    pub fn owner(&self, game: &Game) -> Option<PlayerId> {
        match self {
            Self::Slotted(slot) => game.cities.get(slot.city).map(|c| c.owner),
            Self::Reserve { owner } => Some(*owner),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Work {
    pub name: String,
    pub creator: String,
    pub kind: WorkKind,
    pub era: Era,
    pub origin: PlayerId,
    pub location: WorkLocation,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SiteKind {
    Antiquity,
    Shipwreck,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Site {
    pub kind: SiteKind,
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
    Plot(PlotId),
    District(DistrictId),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    TransferPerson {
        person: u32,
        city: CityId,
    },
    BuildIndustry {
        unit: UnitId,
        plot: PlotId,
    },
    CreateCorporation {
        person: u32,
        plot: PlotId,
    },
    PlaceProduct {
        city: CityId,
        to: Slot,
    },
    MovePerson {
        person: u32,
        to: PlotId,
    },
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
    people::race_candidate(game, class)
}
fn owned(game: &Game, actor: PlayerId, city: CityId) -> bool {
    game.cities.get(city).is_some_and(|c| c.owner == actor)
}
fn building(game: &Game, city: CityId, key: &str) -> bool {
    if key == "palace" {
        return crate::capital::has_palace(game, city);
    }
    if game.world.wonders.get(key) == Some(&city) {
        return true;
    }
    game.cities.get(city).is_some_and(|c| {
        c.districts.iter().any(|d| {
            game.districts
                .get(*d)
                .is_some_and(|d| d.building_operational(key))
        })
    })
}
pub fn slots(game: &Game, city: CityId) -> Vec<Slot> {
    city_slots(game, city, false)
}
/// Physical inventory survives a building's temporary pillage status.
pub(super) fn inventory_slots(game: &Game, city: CityId) -> Vec<Slot> {
    city_slots(game, city, true)
}
fn city_slots(game: &Game, city: CityId, include_pillaged: bool) -> Vec<Slot> {
    let mut out = vec![];
    for (key, n) in [
        (
            "palace",
            if game
                .cities
                .get(city)
                .and_then(|c| game.players.get(c.owner))
                .is_some_and(|p| p.civilization == "kongo")
            {
                5
            } else {
                1
            },
        ),
        ("apadana", 2),
        ("great_library", 2),
        ("bolshoi_theatre", 2),
        ("broadway", 3),
        ("sydney_opera_house", 3),
        ("national_history_museum", 4),
        ("cathedral", 1),
        ("mont_st_michel", 2),
        ("st_basils_cathedral", 3),
        ("prasat", 1),
        ("stave_church", 1),
        ("queens_bibliotheque", 6),
        (
            "bank",
            city_bonus(game, city, CityBonusKind::MediciBankSlots) as u8,
        ),
        (
            "grand_bazaar",
            city_bonus(game, city, CityBonusKind::MediciBankSlots) as u8,
        ),
        (
            "stock_exchange",
            if game.systems.culture.corporations.enabled {
                3
            } else {
                0
            },
        ),
        (
            "seaport",
            if game.systems.culture.corporations.enabled {
                3
            } else {
                0
            },
        ),
        ("hermitage", 4),
        ("oxford_university", 2),
        ("amphitheater", 2),
        ("art_museum", 3),
        ("archaeological_museum", 3),
        ("broadcast_center", 1),
        ("film_studio", 1),
        ("temple", 1),
        (
            "market",
            if game
                .cities
                .get(city)
                .and_then(|c| game.players.get(c.owner))
                .is_some_and(|p| p.leader == "sundiata_keita")
            {
                2
            } else {
                0
            },
        ),
    ] {
        if building(game, city, key)
            || (include_pillaged
                && game.cities.get(city).is_some_and(|c| {
                    c.districts.iter().any(|id| {
                        game.districts
                            .get(*id)
                            .is_some_and(|d| d.buildings.is_installed(key))
                    })
                }))
        {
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
    match slot.building.as_str() {
        "palace" | "apadana" | "national_history_museum" | "bank" | "grand_bazaar" => {
            return kind != WorkKind::Product;
        }
        "stock_exchange" | "seaport" => return kind == WorkKind::Product,
        "great_library" | "market" => return kind == WorkKind::Writing,
        "bolshoi_theatre" => {
            return if slot.index == 0 {
                kind == WorkKind::Writing
            } else {
                kind == WorkKind::Music
            };
        }
        "broadway" => {
            return if slot.index == 0 {
                kind == WorkKind::Writing
            } else {
                kind == WorkKind::Music
            };
        }
        "sydney_opera_house" => return kind == WorkKind::Music,
        "cathedral" => return kind == WorkKind::Art(ArtKind::Religious),
        "mont_st_michel" | "st_basils_cathedral" | "prasat" | "stave_church" => {
            return kind == WorkKind::Relic;
        }
        "queens_bibliotheque" => {
            return match slot.index {
                0 | 1 => kind == WorkKind::Writing,
                2 | 3 => matches!(kind, WorkKind::Art(_)),
                _ => kind == WorkKind::Music,
            };
        }
        _ => {}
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
            | ("broadcast_center" | "film_studio", WorkKind::Music)
            | ("temple", WorkKind::Relic)
    )
}
fn slot_valid(game: &Game, actor: PlayerId, slot: &Slot, kind: WorkKind) -> bool {
    owned(game, actor, slot.city) && slots(game, slot.city).contains(slot) && accepts(slot, kind)
}
pub fn can_place_work(game: &Game, actor: PlayerId, slot: &Slot, kind: WorkKind) -> bool {
    slot_valid(game, actor, slot, kind)
}
fn free(game: &Game, slot: &Slot) -> bool {
    !game.systems.culture.works.iter().enumerate().any(|(i, w)| {
        !game.systems.culture.destroyed_works.contains(&(i as u32)) && w.location == *slot
    })
}
/// Settle positive earned points as class progress or generated Faith.
pub(crate) fn earn_person_points(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    amount: i32,
) {
    if amount <= 0
        || !game
            .players
            .get(actor)
            .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
    {
        return;
    }
    // Project definitions can also use custom point keys without a recruitment race.
    let class = Class::ALL.into_iter().find(|class| class.key() == key);
    if let Some(class) = class
        && (!eligible_to_earn_person(rules, game, actor, class) || !race_is_open(game, class))
    {
        game.players
            .get_mut(actor)
            .unwrap()
            .add_generated_faith_saturating(amount);
        return;
    }
    credit_person_points(game, actor, key, class, amount);
}

/// Restore points from recruitment, even when that recruitment closes the race.
pub(crate) fn refund_person_points(game: &mut Game, actor: PlayerId, class: Class, amount: i32) {
    credit_person_points(game, actor, class.key(), Some(class), amount);
}

fn credit_person_points(
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    class: Option<Class>,
    amount: i32,
) {
    let Some(player) = game.players.get_mut(actor) else {
        return;
    };
    let points = player.great_people_points.entry(key.into()).or_default();
    let before = *points;
    *points = points.saturating_add(amount);
    let credited = points.saturating_sub(before);
    if let Some(class) = class {
        crate::congress::on_gp_points(game, actor, class, credited);
    }
}

pub fn patronage_cost(game: &Game, actor: PlayerId, d: &PersonDef) -> i32 {
    let n = game
        .players
        .get(actor)
        .and_then(|p| p.great_people_points.get(d.class.key()))
        .copied()
        .unwrap_or(0);
    ((recruitment_cost(game, actor, d) - n)
        .max(0)
        .saturating_mul(15)
        .saturating_add(20000))
        * crate::civilization::complete::gp_patronage_percent(game, actor, d.class)
        / 100
}
pub fn faith_patronage_cost(rules: &Ruleset, game: &Game, actor: PlayerId, d: &PersonDef) -> i32 {
    let n = game
        .players
        .get(actor)
        .and_then(|p| p.great_people_points.get(d.class.key()))
        .copied()
        .unwrap_or(0);
    let price = 15000 + (recruitment_cost(game, actor, d) - n).max(0) * 10;
    let discount: i32 = crate::ordinary_content::wonder_effects(rules, game, actor)
        .filter_map(|(_, _, effect)| match effect {
            crate::ordinary_content::WonderEffect::GreatPersonPatronageDiscount(percent) => {
                Some(*percent)
            }
            _ => None,
        })
        .sum();
    price * (100 - discount).max(0) / 100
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
        Command::BuildIndustry { unit, plot } => {
            can_build_industry(rules, game, actor, *unit, *plot)
        }
        Command::CreateCorporation { person, plot } => {
            can_create_corporation(rules, game, actor, *person, *plot)
        }
        Command::PlaceProduct { city, to } => can_place_product(game, actor, *city, to),
        Command::TransferPerson { person, city } => {
            game.systems
                .culture
                .people
                .get(*person as usize)
                .is_some_and(|p| p.owner == actor)
                && transfer_person_destination(rules, game, *person, *city).is_some()
        }
        Command::MovePerson { person, to } => people::can_move(rules, game, actor, *person, *to),
        Command::PurchaseNaturalist { city } => {
            owned(game, actor, *city)
                && p.civics.contains("conservation")
                && p.faith >= naturalist_cost(rules, game, actor)
                && crate::query::deployment_plot(rules, game, *city, "naturalist").is_some()
        }
        Command::Recruit { class, payment } => candidate(game, *class).is_some_and(|d| {
            !p.cities.is_empty()
                && eligible_to_earn_person(rules, game, actor, *class)
                && (*class != Class::Prophet
                    || (!p.units.iter().any(|u| {
                        game.units
                            .get(*u)
                            .is_some_and(|u| u.kind == "great_prophet")
                    }) && p.capital.is_some_and(|c| {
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
                        p.great_people_points.get(class.key()).copied().unwrap_or(0)
                            >= recruitment_cost(game, actor, d)
                    }
                    Payment::Gold => {
                        patronage_available(game, actor, d)
                            && p.gold >= patronage_cost(game, actor, d)
                    }
                    Payment::Faith => {
                        patronage_available(game, actor, d)
                            && p.faith >= faith_patronage_cost(rules, game, actor, d)
                    }
                }
        }),
        Command::Pass { class } => candidate(game, *class).is_some_and(|d| {
            p.great_people_points.get(class.key()).copied().unwrap_or(0)
                >= recruitment_cost(game, actor, d)
                && !game
                    .systems
                    .culture
                    .passed
                    .get(&actor)
                    .is_some_and(|s| s.contains(&d.id))
        }),
        Command::Activate { person, target } => {
            people::can_activate(rules, game, actor, *person, target)
        }
        Command::MoveWork { work, to } => game
            .systems
            .culture
            .works
            .get(*work as usize)
            .is_some_and(|w| {
                w.location.owner(game) == Some(actor)
                    && slot_valid(game, actor, to, w.kind)
                    && free(game, to)
                    && work_move_allowed(game, *work)
            }),
        Command::SwapWorks { first, second } => {
            first != second
                && work_move_allowed(game, *first)
                && work_move_allowed(game, *second)
                && game
                    .systems
                    .culture
                    .works
                    .get(*first as usize)
                    .zip(game.systems.culture.works.get(*second as usize))
                    .is_some_and(|(a, b)| {
                        a.location.slot().is_some_and(|s| slot_valid(game, actor, s, b.kind))
                            && b.location.slot().is_some_and(|s| slot_valid(game, actor, s, a.kind))
                    })
        }
        Command::Excavate {
            unit,
            site,
            origin,
            to,
        } => {
            site_revealed(game, actor, *site)
                && archaeologist_destination(game, *unit, to)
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
                        && !u.movement.is_empty()
                        && u.plot == *site
                })
                && game.board.get(*site).is_some_and(|t| {
                    crate::query::movement::territorial_entry_allowed(rules, game, *unit, t.owner)
                })
        }
        Command::FoundPark { unit, city, plots } => {
            park_valid(rules, game, actor, *unit, *city, plots)
        }
    };
    if valid {
        Ok(())
    } else {
        Err("culture command prerequisites unmet or ability unsupported".into())
    }
}
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    match cmd {
        Command::BuildIndustry { unit, plot } => build_industry(rules, game, actor, unit, plot),
        Command::CreateCorporation { person, plot } => {
            create_corporation(rules, game, person, plot)
        }
        Command::PlaceProduct { city, to } => place_product(game, actor, city, to),
        Command::TransferPerson { person, city } => {
            let plot = transfer_person_destination(rules, game, person, city).unwrap();
            if let PersonLocation::Unit(unit) =
                game.systems.culture.people[person as usize].location
            {
                crate::tactics::detach_unit(rules, game, unit);
            }
            move_person_to(game, person, plot, crate::MovementPoints::ZERO);
        }
        Command::MovePerson { person, to } => {
            let cost = person_move_cost(rules, game, person, to);
            let movement = person_position(game, person).unwrap().1;
            move_person_step(rules, game, person, to, movement.spend(cost));
        }
        Command::PurchaseNaturalist { city } => {
            let cost = naturalist_cost(rules, game, actor);
            let plot = crate::query::deployment_plot(rules, game, city, "naturalist").unwrap();
            crate::lifecycle::insert_unit(
                game,
                Unit {
                    owner: actor,
                    kind: "naturalist".into(),
                    plot,
                    hp: 100,
                    movement: crate::MovementPoints::from_whole(rules.units["naturalist"].movement),
                    charges: 1,
                    ..Unit::default()
                },
            );
            let p = game.players.get_mut(actor).unwrap();
            p.faith -= cost;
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
            let recruitment_points = recruitment_cost(game, actor, d);
            people::advance_race(game, class);
            let faith_cost = faith_patronage_cost(rules, game, actor, d);
            let p = game.players.get_mut(actor).unwrap();
            match payment {
                Payment::Points => {
                    *p.great_people_points.entry(class.key().into()).or_default() -=
                        recruitment_points
                }
                Payment::Gold => {
                    p.gold -= cost;
                    p.great_people_points.insert(class.key().into(), 0);
                }
                Payment::Faith => {
                    p.faith -= faith_cost;
                    p.great_people_points.insert(class.key().into(), 0);
                }
            };
            let charges = match &d.ability {
                Ability::Works(w) => w.len() as u32,
                Ability::FoundReligion => 0,
                _ => people::definition_charges(d),
            } + crate::civilization::complete::gp_extra_charges(game, actor, class);
            let mut linked_unit = None;
            if class == Class::Prophet {
                let city = game.players.get(actor).unwrap().capital.unwrap();
                let plot =
                    crate::query::deployment_plot(rules, game, city, "great_prophet").unwrap();
                let def = &rules.units["great_prophet"];
                let unit = crate::lifecycle::insert_unit(
                    game,
                    Unit {
                        owner: actor,
                        kind: "great_prophet".into(),
                        plot,
                        hp: 100,
                        movement: crate::MovementPoints::from_whole(def.movement),
                        charges: 1,
                        ..Unit::default()
                    },
                );
                linked_unit = Some(unit);
            }
            game.systems.culture.claimed.insert(d.id.clone());
            let index = game.systems.culture.people.len() as u32;
            game.systems.culture.people.push(Person {
                definition: d.id.clone(),
                owner: actor,
                charges,
                location: linked_unit.map(PersonLocation::Unit).unwrap_or_else(|| {
                    PersonLocation::OnMap {
                        embarked: false,
                        plot: game
                            .players
                            .get(actor)
                            .and_then(|p| p.capital)
                            .and_then(|c| game.cities.get(c))
                            .unwrap()
                            .plot,
                        movement: crate::MovementPoints::ZERO,
                    }
                }),
                activations: 0,
                charge_grants: BTreeMap::new(),
            });
            refresh_people_charge_grants(rules, game, actor);
            people::on_recruit(game, actor, d, recruitment_points);
            if linked_unit.is_none() {
                let allowances = people::person_movement_allowances(rules, game, actor);
                people::reset_person_movement(
                    &mut game.systems.culture,
                    index,
                    allowances[class as usize],
                );
            }
            if class == Class::Prophet && remaining_prophets(game) == 1 {
                let arabia = game
                    .players
                    .iter()
                    .find(|(_, p)| p.alive && p.civilization == "arabia" && p.religion.is_none())
                    .map(|(id, _)| id);
                if let Some(arabia) = arabia {
                    let _ = grant_person(rules, game, arabia, Class::Prophet);
                }
            }
        }
        Command::Pass { class } => {
            let d = candidate(game, class).unwrap();
            let sacrifice = recruitment_cost(game, actor, d) / 5;
            *game
                .players
                .get_mut(actor)
                .unwrap()
                .great_people_points
                .entry(class.key().into())
                .or_default() -= sacrifice;
            *game
                .systems
                .culture
                .people_effects
                .pass_discounts
                .entry(d.id.clone())
                .or_default() += sacrifice;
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
                people::advance_race(game, class);
            }
        }
        Command::Activate { person, target } => {
            let owned_person = game.systems.culture.people[person as usize].clone();
            let d = roster()
                .iter()
                .find(|d| d.id == owned_person.definition)
                .unwrap();
            let plot = owned_person.position(game).unwrap().0;
            let claim = people::person_expenditure_city(rules, game, actor, plot);
            people::activate(rules, game, actor, person, &owned_person, d, target);
            people::spend_person_charge(rules, game, person, claim);
        }

        Command::MoveWork { work, to } => {
            game.systems.culture.works[work as usize].location = to.into();
            game.systems
                .culture
                .work_created_turn
                .insert(work, game.turn);
        }
        Command::SwapWorks { first, second } => {
            let a = game.systems.culture.works[first as usize].location.clone();
            let b = game.systems.culture.works[second as usize].location.clone();
            game.systems.culture.works[first as usize].location = b;
            game.systems.culture.works[second as usize].location = a;
            game.systems
                .culture
                .work_created_turn
                .insert(first, game.turn);
            game.systems
                .culture
                .work_created_turn
                .insert(second, game.turn);
        }
        Command::Excavate {
            unit,
            site,
            origin,
            to,
        } => {
            // Territory, not chosen artifact origin, determines the affected civilization.
            let victim = game.board.get(site).and_then(|p| p.owner).filter(|&owner| {
                owner != actor
                    && game
                        .players
                        .get(owner)
                        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
                    && !crate::systems::is_at_war(game, actor, owner)
            });
            let s = exhaust_site(game, site).unwrap();
            if s.kind == SiteKind::Shipwreck {
                crate::environment::historic_moment(
                    game,
                    actor,
                    crate::environment::HistoricMoment::FirstShipwreck,
                );
            }
            crate::environment::historic_moment(
                game,
                actor,
                crate::environment::HistoricMoment::Artifact {
                    id: u64::from(site.0),
                },
            );
            game.systems.culture.works.push(Work {
                name: format!("Artifact from site {}", site.0),
                creator: format!("site_{}", site.0),
                kind: WorkKind::Artifact,
                era: s.era,
                origin,
                location: to.into(),
            });
            consume_unit(rules, game, unit);
            if let Some(victim) = victim {
                crate::diplomacy::record_diplomatic_incident(
                    game,
                    actor,
                    victim,
                    crate::diplomacy::PromiseKind::StopDigging,
                );
            }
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
            crate::environment::historic_moment(
                game,
                actor,
                crate::environment::HistoricMoment::NationalPark { plot: plots[0] },
            );
            let retain = game
                .units
                .get(unit)
                .and_then(|u| rules.units.get(&u.kind))
                .is_some_and(|d| d.class != UnitClass::Civilian);
            if retain {
                let u = game.units.get_mut(unit).unwrap();
                u.charges -= 1;
                u.mark_activity();
                u.movement = crate::MovementPoints::ZERO;
            } else {
                consume_unit(rules, game, unit);
            }
        }
    }
    reconcile_archaeologists(rules, game);
    vec!["culture action completed".into()]
}
fn consume_unit(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let u = game.units.get_mut(id).unwrap();
    u.charges -= 1;
    u.mark_activity();
    u.movement = crate::MovementPoints::ZERO;
    if u.charges == 0 {
        crate::lifecycle::remove_unit(rules, game, id);
    }
}

pub fn naturalist_cost(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    let base = 60000i32.saturating_add(
        game.systems
            .culture
            .naturalists_purchased
            .get(&actor)
            .copied()
            .unwrap_or(0)
            .min(100000) as i32
            * 10000,
    );
    let base = (i64::from(base) * i64::from(crate::environment::speed_percent(game)) / 100)
        .clamp(0, i64::from(i32::MAX)) as i32;
    let percent = 100 + crate::ordinary_content::land_unit_cost_increase(rules, game, actor);
    let base = (i64::from(base)
        * i64::from((100 - crate::government::purchase_discount(rules, game, actor, true)).max(0))
        / 100)
        .clamp(0, i64::from(i32::MAX)) as i32;
    (i64::from(base) * i64::from(percent) / 100).clamp(0, i64::from(i32::MAX)) as i32
}
pub fn unit_available(game: &Game, city: CityId, kind: &str) -> bool {
    match kind {
        "naturalist" => false,
        "archaeologist" => archaeologist_available(game, city),
        _ => true,
    }
}

/// Capacity loss on a surviving conversion preserves identity in an unslotted,
/// recipient-owned reserve. It is not a native storage-mechanics assertion.
pub(crate) fn normalize_captured_works(
    game: &mut Game, city: CityId, owner: PlayerId,
    keys: &BTreeMap<String, String>,
) {
    let capacity = inventory_slots(game, city);
    for (index, work) in game.systems.culture.works.iter_mut().enumerate() {
        if game.systems.culture.destroyed_works.contains(&(index as u32)) { continue; }
        let Some(slot) = work.location.slot() else { continue; };
        if slot.city != city { continue; }
        let mut next = slot.clone();
        if let Some(key) = keys.get(&next.building) { next.building = key.clone(); }
        work.location = if capacity.contains(&next) && accepts(&next, work.kind) {
            WorkLocation::Slotted(next)
        } else {
            WorkLocation::Reserve { owner }
        };
    }
}

/// Reject invalid or colliding logical work slots before infrastructure mutation.
/// Actual removed buildings retain their existing separate tombstone profile.
pub(crate) fn preflight_captured_works(
    game: &Game, city: CityId, keys: &BTreeMap<String, String>, removed: &BTreeSet<String>,
) -> Result<(), String> {
    let slots = inventory_slots(game, city);
    let mut destinations = BTreeSet::new();
    for (id, work) in game.systems.culture.works.iter().enumerate() {
        if game.systems.culture.destroyed_works.contains(&(id as u32)) { continue; }
        let Some(slot) = work.location.slot().filter(|s| s.city == city) else { continue; };
        if removed.contains(&slot.building) { continue; }
        if !slots.contains(slot) || !accepts(slot, work.kind) {
            return Err("invalid captured Great Work slot".into());
        }
        let mut next = slot.clone();
        if let Some(key) = keys.get(&next.building) { next.building = key.clone(); }
        if !destinations.insert(next) { return Err("captured Great Work rekey collision".into()); }
    }
    Ok(())
}
