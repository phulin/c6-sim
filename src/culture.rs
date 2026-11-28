//! Typed, deterministic, approximate culture simulation. No native parity claim.
mod archaeology;
pub use archaeology::*;
mod corporations;
mod decisions;
pub(crate) use decisions::Decisions;
pub use decisions::{DecisionChoice, DecisionScope};
mod dominance;
pub use dominance::{DominanceFacts, culturally_dominates, settle_dominance};
mod national_parks;
pub use national_parks::naturalist_cost;
pub(crate) use national_parks::{NaturalistPurchase, ParkDesignation, naturalist_cost_in_city};
mod options;
mod people;
pub use corporations::*;
mod roster;
mod site_history;
pub(crate) use site_history::{
    CombatResultDamage, initialize_stock_archaeology, on_archaeology_event,
    on_stock_archaeology_civic_completed, record_outpost, record_stock_combat,
    record_tribal_village,
};
pub use site_history::{SiteHistory, SiteHistorySource};
mod tourism;
pub use people::*;
mod points;
pub use points::GreatPersonPoints;
pub use tourism::*;
mod turns;
mod work_moves;
use crate::{ids::*, model::*, rules::*, yields::Yields};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use turns::*;
pub use work_moves::work_move_allowed;
pub(crate) use work_moves::{WorkRelocation, owned_work};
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
    // Historical lowercase key order, used by save maps and legacy Congress ties.
    pub(crate) const KEY_ORDER: [Self; Self::ALL.len()] = [
        Self::Admiral,
        Self::Artist,
        Self::Engineer,
        Self::General,
        Self::Merchant,
        Self::Musician,
        Self::Prophet,
        Self::Scientist,
        Self::Writer,
    ];

    pub(crate) fn key_order(self) -> usize {
        Self::KEY_ORDER
            .iter()
            .position(|&class| class == self)
            .unwrap()
    }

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

    fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "general" => Self::General,
            "admiral" => Self::Admiral,
            "engineer" => Self::Engineer,
            "merchant" => Self::Merchant,
            "prophet" => Self::Prophet,
            "scientist" => Self::Scientist,
            "writer" => Self::Writer,
            "artist" => Self::Artist,
            "musician" => Self::Musician,
            _ => return None,
        })
    }
}
// Project definitions, Patronage targets and point balances use lower-case save keys.
pub(crate) mod class_key {
    use super::Class;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(crate) fn serialize<S: Serializer>(
        class: &Class,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(class.key())
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Class, D::Error> {
        let key = String::deserialize(deserializer)?;
        Class::from_key(&key)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown Great Person class: {key}")))
    }

    #[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
    pub(super) struct SavedClass(#[serde(deserialize_with = "deserialize")] pub Class);

    pub(crate) mod optional {
        use super::*;

        pub(crate) fn serialize<S: Serializer>(
            class: &Option<Class>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            class.map(Class::key).serialize(serializer)
        }

        pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<Class>, D::Error> {
            Option::<SavedClass>::deserialize(deserializer).map(|class| class.map(|saved| saved.0))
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
    OwnedHarbor,
    OwnedCityCenter,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersonDef {
    #[serde(default)]
    pub activation_site: ActivationSite,
    pub id: PersonDefId,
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
pub use roster::{PersonDefId, PersonSet, roster};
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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pending_artifact_choices: BTreeMap<UnitId, PendingArtifactChoice>,
    #[serde(default)]
    pub initial_major_count: Option<u32>,
    #[serde(default)]
    pub rock_bands: crate::rock_bands::State,
    #[serde(default)]
    pub destroyed_works: BTreeSet<u32>,
    pub claimed: PersonSet,
    pub skipped: PersonSet,
    pub trade_capacity: BTreeMap<PlayerId, u32>,
    pub naturalists_purchased: BTreeMap<PlayerId, u32>,
    pub passed: BTreeMap<PlayerId, PersonSet>,
    pub people: Vec<Person>,
    pub works: Vec<Work>,
    pub sites: BTreeMap<PlotId, Site>,
    /// Historical details retained by stable Great Work ID, even after transfer.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub artifact_provenance: BTreeMap<u32, ArtifactProvenance>,
    /// Era-local catalog ordinal by Great Work ID, including destroyed instances.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub artifact_catalog_variants: BTreeMap<u32, u8>,
    /// One candidate per plot retained from older snapshots.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub site_history: BTreeMap<PlotId, SiteHistory>,
    /// Stock source records in match order, retained until their site kind is generated.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stock_site_history: Vec<(PlotId, SiteHistory)>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub generated_site_kinds: BTreeSet<SiteKind>,
    /// Depleted by extraction or neutral destruction; never respawned.
    pub exhausted_sites: BTreeSet<PlotId>,
    pub parks: Vec<Park>,
    /// Original designator keyed by the park's southern plot.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub park_designators: BTreeMap<PlotId, PlayerId>,
    /// Missing in older snapshots without settled park Amenities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_park_amenities: Option<BTreeMap<CityId, ParkAmenityState>>,
    pub lifetime_culture: BTreeMap<PlayerId, LifetimeCulture>,
    /// Lifetime Tourism in whole hundredths, by source and destination.
    pub tourism_by_target: BTreeMap<PlayerId, BTreeMap<PlayerId, i64>>,
    /// Units of 1/6400 Tourism below the whole hundredths in `tourism_by_target`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tourism_remainder_by_target: BTreeMap<PlayerId, BTreeMap<PlayerId, u8>>,
    /// Recipient, then origin of the settled visitor count. None marks an older save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visiting_tourists_by_origin: Option<BTreeMap<PlayerId, BTreeMap<PlayerId, i64>>>,
    /// Signed stock balance by origin, including departures still awaiting resettlement.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub remaining_domestic_tourists: BTreeMap<PlayerId, i64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cultural_dominance: BTreeMap<PlayerId, BTreeSet<PlayerId>>,
}

pub(crate) fn unit_removed(game: &mut Game, unit: UnitId) {
    let state = &mut game.systems.culture;
    state.rock_bands.bands.remove(&unit);
    state.archaeologist_museum.remove(&unit);
    if let Some(pending) = state.pending_artifact_choices.remove(&unit) {
        // The orphaned Artifact retains its global identity for catalog counts.
        state.destroyed_works.insert(pending.work);
    }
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
    pub definition: PersonDefId,
    pub owner: PlayerId,
    pub charges: u32,
    pub location: PersonLocation,
    #[serde(default)]
    pub activations: u32,
    #[serde(default)]
    pub charge_grants: BTreeMap<ChargeGrantSource, ChargeGrantState>,
}
/// The physical building or World Wonder providing a Great Work slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotOwner {
    Building(BuildingKind),
    Wonder(WonderKind),
}

impl From<BuildingKind> for SlotOwner {
    fn from(kind: BuildingKind) -> Self {
        Self::Building(kind)
    }
}

impl From<WonderKind> for SlotOwner {
    fn from(kind: WonderKind) -> Self {
        Self::Wonder(kind)
    }
}

impl SlotOwner {
    pub fn building(self) -> Option<BuildingKind> {
        match self {
            Self::Building(kind) => Some(kind),
            Self::Wonder(_) => None,
        }
    }

    // Preserve the old lexical order of mixed slot keys. Only numeric ranks are
    // compared at runtime, using the two stock catalogs' lexical index orders.
    const BUILDINGS_BEFORE_WONDER: [usize; WonderKind::ALL.len()] = {
        const fn comes_before(left: &str, right: &str) -> bool {
            let (left, right) = (left.as_bytes(), right.as_bytes());
            let mut i = 0;
            while i < left.len() && i < right.len() {
                if left[i] != right[i] {
                    return left[i] < right[i];
                }
                i += 1;
            }
            left.len() < right.len()
        }

        let mut ranks = [0; WonderKind::ALL.len()];
        let mut wonder = 0;
        let mut building = 0;
        while wonder < WonderKind::ALL.len() {
            while building < BuildingKind::ALL.len()
                && comes_before(
                    BuildingKind::ALL[building].as_str(),
                    WonderKind::ALL[wonder].as_str(),
                )
            {
                building += 1;
            }
            ranks[wonder] = building;
            wonder += 1;
        }
        ranks
    };
}

impl Ord for SlotOwner {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (*self, *other) {
            (Self::Building(a), Self::Building(b)) => a.cmp(&b),
            (Self::Wonder(a), Self::Wonder(b)) => a.cmp(&b),
            (Self::Building(building), Self::Wonder(wonder)) => {
                if building.index() < Self::BUILDINGS_BEFORE_WONDER[wonder.index()] {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            }
            (Self::Wonder(_), Self::Building(_)) => other.cmp(self).reverse(),
        }
    }
}

impl PartialOrd for SlotOwner {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Serialize for SlotOwner {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Building(kind) => kind.serialize(serializer),
            Self::Wonder(kind) => kind.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for SlotOwner {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
        match (BuildingKind::from_key(&key), WonderKind::from_key(&key)) {
            (Some(kind), None) => Ok(Self::Building(kind)),
            (None, Some(kind)) => Ok(Self::Wonder(kind)),
            _ => Err(serde::de::Error::custom(format!(
                "invalid Great Work slot owner {key}"
            ))),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Slot {
    pub city: CityId,
    #[serde(rename = "building")]
    pub owner: SlotOwner,
    pub index: u8,
}
/// One authoritative location for each Great Work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkLocation {
    Slotted(Slot),
    Reserve { owner: PlayerId },
    CarriedByArchaeologist { unit: UnitId },
}
impl From<Slot> for WorkLocation {
    fn from(slot: Slot) -> Self {
        Self::Slotted(slot)
    }
}
impl PartialEq<Slot> for WorkLocation {
    fn eq(&self, slot: &Slot) -> bool {
        self.slot() == Some(slot)
    }
}
impl WorkLocation {
    pub fn slot(&self) -> Option<&Slot> {
        match self {
            Self::Slotted(slot) => Some(slot),
            Self::Reserve { .. } | Self::CarriedByArchaeologist { .. } => None,
        }
    }
    pub fn city(&self) -> Option<CityId> {
        self.slot().map(|s| s.city)
    }
    pub fn slot_owner(&self) -> Option<SlotOwner> {
        self.slot().map(|slot| slot.owner)
    }
    pub fn building(&self) -> Option<BuildingKind> {
        self.slot_owner().and_then(SlotOwner::building)
    }
    /// Owner of an installed or reserve work. Carried Artifacts enter the
    /// Archaeologist's collection when their origin is chosen.
    pub fn owner(&self, game: &Game) -> Option<PlayerId> {
        match self {
            Self::Slotted(slot) => game.cities.get(slot.city).map(|c| c.owner),
            Self::Reserve { owner } => Some(*owner),
            Self::CarriedByArchaeologist { .. } => None,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SiteKind {
    Antiquity,
    Shipwreck,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Site {
    pub kind: SiteKind,
    pub era: Era,
    pub civilizations: Vec<PlayerId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<ArtifactProvenance>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Park {
    pub city: CityId,
    pub plots: [PlotId; 4],
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct ParkAmenityState {
    pub points: i32,
    pub luxury_priority_points: i32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Payment {
    Points,
    Gold,
    Faith,
}
impl Payment {
    fn balance(&self, player: &Player, class: Class) -> i32 {
        match self {
            Self::Points => player.great_people_points.balance(class),
            Self::Gold => player.gold.cents(),
            Self::Faith => player.faith.hundredths(),
        }
    }

    fn can_afford(&self, player: &Player, class: Class, cost: i32) -> bool {
        if *self == Self::Faith {
            player.faith.can_afford(cost)
        } else {
            self.balance(player, class) >= cost
        }
    }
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
    SkipPerson {
        person: u32,
    },
    SleepPerson {
        person: u32,
    },
    WakePerson {
        person: u32,
    },
    DisbandPerson {
        person: u32,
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
    Dig {
        unit: UnitId,
        site: PlotId,
    },
    ChooseArtifactOrigin {
        origin: PlayerId,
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
fn work_building_present(game: &Game, city: CityId, owner: SlotOwner) -> bool {
    match owner {
        SlotOwner::Building(BuildingKind::Palace) => crate::capital::has_palace(game, city),
        SlotOwner::Building(kind) => installed_building_district(game, city, kind).is_some(),
        SlotOwner::Wonder(kind) => game.world.wonders.get(&kind) == Some(&city),
    }
}

fn installed_building_district(game: &Game, city: CityId, key: BuildingKind) -> Option<&District> {
    game.cities
        .get(city)?
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .find(|district| {
            district.city == city
                && crate::production::district_completed(district)
                && district.buildings.is_installed(key)
        })
}

fn work_slot_plot(game: &Game, slot: &Slot) -> Option<PlotId> {
    let city = game.cities.get(slot.city)?;
    match slot.owner {
        SlotOwner::Building(BuildingKind::Palace) => Some(city.plot),
        SlotOwner::Building(kind) => {
            installed_building_district(game, slot.city, kind).map(|district| district.plot)
        }
        SlotOwner::Wonder(kind) if game.world.wonders.get(&kind) == Some(&slot.city) => game
            .board
            .ids()
            .find(|&id| {
                game.board
                    .get(id)
                    .is_some_and(|tile| tile.owner == Some(city.owner) && tile.wonder == Some(kind))
            })
            .or(Some(city.plot)),
        SlotOwner::Wonder(_) => None,
    }
}

fn building_operational(game: &Game, city: CityId, kind: BuildingKind) -> bool {
    installed_building_district(game, city, kind).is_some_and(|d| d.building_operational(kind))
}

/// Great Work capacity survives pillage of its completed storage site.
pub fn slots(game: &Game, city: CityId) -> Vec<Slot> {
    let mut out = vec![];
    for (owner, n) in [
        (
            SlotOwner::Building(BuildingKind::Palace),
            if game
                .cities
                .get(city)
                .and_then(|c| game.players.get(c.owner))
                .is_some_and(|p| p.major_civilization() == Some(CivilizationKind::Kongo))
            {
                5
            } else {
                1
            },
        ),
        (SlotOwner::Wonder(WonderKind::Apadana), 2),
        (SlotOwner::Wonder(WonderKind::GreatLibrary), 2),
        (SlotOwner::Wonder(WonderKind::BolshoiTheatre), 2),
        (SlotOwner::Wonder(WonderKind::Broadway), 3),
        (SlotOwner::Wonder(WonderKind::SydneyOperaHouse), 3),
        (SlotOwner::Building(BuildingKind::NationalHistoryMuseum), 4),
        (SlotOwner::Building(BuildingKind::Cathedral), 1),
        (SlotOwner::Wonder(WonderKind::MontStMichel), 2),
        (SlotOwner::Wonder(WonderKind::StBasilsCathedral), 3),
        (SlotOwner::Building(BuildingKind::Prasat), 1),
        (SlotOwner::Building(BuildingKind::StaveChurch), 1),
        (SlotOwner::Building(BuildingKind::QueensBibliotheque), 6),
        (
            SlotOwner::Building(BuildingKind::Bank),
            city_bonus(game, city, CityBonusKind::MediciBankSlots) as u8,
        ),
        (
            SlotOwner::Building(BuildingKind::GrandBazaar),
            city_bonus(game, city, CityBonusKind::MediciBankSlots) as u8,
        ),
        (
            SlotOwner::Building(BuildingKind::StockExchange),
            if game.systems.culture.corporations.enabled {
                3
            } else {
                0
            },
        ),
        (
            SlotOwner::Building(BuildingKind::Seaport),
            if game.systems.culture.corporations.enabled {
                3
            } else {
                0
            },
        ),
        (SlotOwner::Wonder(WonderKind::Hermitage), 4),
        (SlotOwner::Wonder(WonderKind::OxfordUniversity), 2),
        (SlotOwner::Building(BuildingKind::Amphitheater), 2),
        (SlotOwner::Building(BuildingKind::ArtMuseum), 3),
        (SlotOwner::Building(BuildingKind::ArchaeologicalMuseum), 3),
        (SlotOwner::Building(BuildingKind::BroadcastCenter), 1),
        (SlotOwner::Building(BuildingKind::FilmStudio), 1),
        (SlotOwner::Building(BuildingKind::Temple), 1),
        (
            SlotOwner::Building(BuildingKind::Market),
            if game
                .cities
                .get(city)
                .and_then(|c| game.players.get(c.owner))
                .is_some_and(|p| p.leader == Some(LeaderKind::SundiataKeita))
            {
                2
            } else {
                0
            },
        ),
    ] {
        if n > 0 && work_building_present(game, city, owner) {
            for index in 0..n {
                out.push(Slot { city, owner, index });
            }
        }
    }
    out
}
fn accepts(slot: &Slot, kind: WorkKind) -> bool {
    if let SlotOwner::Wonder(wonder) = slot.owner {
        return match wonder {
            WonderKind::Apadana => kind != WorkKind::Product,
            WonderKind::GreatLibrary | WonderKind::OxfordUniversity => kind == WorkKind::Writing,
            WonderKind::BolshoiTheatre | WonderKind::Broadway => {
                if slot.index == 0 {
                    kind == WorkKind::Writing
                } else {
                    kind == WorkKind::Music
                }
            }
            WonderKind::SydneyOperaHouse => kind == WorkKind::Music,
            WonderKind::MontStMichel | WonderKind::StBasilsCathedral => kind == WorkKind::Relic,
            WonderKind::Hermitage => matches!(kind, WorkKind::Art(_)),
            _ => false,
        };
    }
    let building = slot.owner.building().expect("building slot");
    match building {
        BuildingKind::Palace
        | BuildingKind::NationalHistoryMuseum
        | BuildingKind::Bank
        | BuildingKind::GrandBazaar => {
            return kind != WorkKind::Product;
        }
        BuildingKind::StockExchange | BuildingKind::Seaport => return kind == WorkKind::Product,
        BuildingKind::Market => return kind == WorkKind::Writing,
        BuildingKind::Cathedral => return kind == WorkKind::Art(ArtKind::Religious),
        BuildingKind::Prasat | BuildingKind::StaveChurch => return kind == WorkKind::Relic,
        BuildingKind::QueensBibliotheque => {
            return match slot.index {
                0 | 1 => kind == WorkKind::Writing,
                2 | 3 => matches!(kind, WorkKind::Art(_)),
                _ => kind == WorkKind::Music,
            };
        }
        _ => {}
    }
    matches!(
        (building, kind),
        (BuildingKind::Amphitheater, WorkKind::Writing)
            | (BuildingKind::ArtMuseum, WorkKind::Art(_))
            | (BuildingKind::ArchaeologicalMuseum, WorkKind::Artifact)
            | (
                BuildingKind::BroadcastCenter | BuildingKind::FilmStudio,
                WorkKind::Music
            )
            | (BuildingKind::Temple, WorkKind::Relic)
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
fn earns_great_people_points(game: &Game, actor: PlayerId) -> bool {
    game.players
        .get(actor)
        .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
}

/// Apply a specialized point grant through its existing conversion rules.
pub(crate) fn earn_person_points(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    class: Class,
    amount: i32,
) {
    if amount <= 0 || !earns_great_people_points(game, actor) {
        return;
    }
    if !eligible_to_earn_person(rules, game, actor, class) || !race_is_open(game, class) {
        game.players
            .get_mut(actor)
            .unwrap()
            .add_generated_faith(amount);
        return;
    }
    credit_person_points(rules, game, actor, class, amount);
}

/// Add a project award to the bank and to this activation's recorded earnings.
pub(crate) fn award_project_person_points(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    class: Class,
    amount: i32,
) {
    if amount <= 0
        || !earns_great_people_points(game, actor)
        || crate::congress::great_person_points_blocked(game, class)
    {
        return;
    }
    let accrued = game
        .systems
        .culture
        .people_effects
        .points_earned_since_activation
        .entry(actor)
        .or_default()
        .entry(class)
        .or_default();
    *accrued = accrued.saturating_add(amount);
    credit_person_points(rules, game, actor, class, amount);
}

fn credit_person_points(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    class: Class,
    amount: i32,
) {
    let Some(player) = game.players.get_mut(actor) else {
        return;
    };
    let points = &mut player.great_people_points;
    let before = points.balance(class);
    let exact_before = points.exact_balance(class);
    let units = i64::from(amount) * GreatPersonPoints::UNITS_PER_HUNDREDTH;
    points.set_exact_balance(class, exact_before + units);
    let credited = points.balance(class).saturating_sub(before);
    // Truncate the actual increase after applying the bank's bounds, once per credit.
    let whole_points =
        (points.exact_balance(class) - exact_before) / GreatPersonPoints::UNITS_PER_POINT;
    crate::congress::on_gp_points_delta(game, actor, class, credited, whole_points);
    if credited != 0 {
        on_person_points_changed(rules, game, actor, class);
    }
}

struct RecruitmentQuote {
    class: Class,
    points: i32,
    balance: i64,
    rival_claim: bool,
}

impl RecruitmentQuote {
    fn for_candidate(game: &Game, actor: PlayerId, id: PersonDefId) -> Self {
        let definition = id.definition();
        let candidate_cost = people::stock_candidate_cost(game, id);
        Self {
            class: definition.class,
            points: candidate_cost
                .unwrap_or_else(|| people::stock_race_base_cost(game, definition)),
            balance: game.players.get(actor).map_or(0, |player| {
                people::stock_person_points(game, actor, player, definition.class)
            }),
            rival_claim: candidate_cost.is_some()
                && people::stock_claimant(game, definition).is_some_and(|holder| holder != actor),
        }
    }

    fn gold(&self, game: &Game, actor: PlayerId) -> i32 {
        let percent = crate::civilization::complete::gp_patronage_percent(game, actor, self.class);
        self.stock_patronage(200, 15, 100 - percent)
    }

    fn faith(&self, rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
        let discount: i32 = crate::ordinary_content::wonder_effects(rules, game, actor)
            .filter_map(|(_, _, effect)| match effect {
                crate::ordinary_content::WonderEffect::GreatPersonPatronageDiscount(percent) => {
                    Some(*percent)
                }
                _ => None,
            })
            .sum();
        self.stock_patronage(150, 10, discount)
    }

    fn stock_patronage(&self, base: i64, per_missing_point: i64, discount: i32) -> i32 {
        if self.rival_claim {
            return i32::MAX;
        }
        let missing = (i64::from(self.points / 100)
            - self.balance.div_euclid(GreatPersonPoints::UNITS_PER_POINT))
        .max(0);
        let price = base + per_missing_point * missing;
        let rate = i64::from(discount.max(0)) * 256 / 100;
        let discounted = price - price * rate / 256;
        discounted.clamp(1, i64::from(i32::MAX / 100)) as i32 * 100
    }

    fn can_pay_points(&self) -> bool {
        self.balance >= i64::from(self.points) * GreatPersonPoints::UNITS_PER_HUNDREDTH
    }

    fn price(&self, rules: &Ruleset, game: &Game, actor: PlayerId, payment: &Payment) -> i32 {
        match payment {
            Payment::Points => self.points,
            Payment::Gold => self.gold(game, actor),
            Payment::Faith => self.faith(rules, game, actor),
        }
    }
}

pub fn patronage_cost(game: &Game, actor: PlayerId, d: &PersonDef) -> i32 {
    RecruitmentQuote::for_candidate(game, actor, d.id).gold(game, actor)
}
pub fn faith_patronage_cost(rules: &Ruleset, game: &Game, actor: PlayerId, d: &PersonDef) -> i32 {
    RecruitmentQuote::for_candidate(game, actor, d.id).faith(rules, game, actor)
}

const COMMAND_PREREQUISITES: &str = "culture command prerequisites unmet or ability unsupported";

fn living_major(game: &Game, actor: PlayerId) -> Result<&Player, String> {
    let player = game.players.get(actor).ok_or("unknown culture actor")?;
    if !player.alive || player.kind != PlayerKind::Major {
        return Err("living major required".into());
    }
    Ok(player)
}

pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    living_major(game, actor)?;
    let valid = match cmd {
        Command::BuildIndustry { unit, plot } => {
            can_build_industry(rules, game, actor, *unit, *plot)
        }
        Command::CreateCorporation { person, plot } => {
            can_create_corporation(rules, game, actor, *person, *plot)
        }
        Command::PlaceProduct { city, to } => can_place_product(game, actor, *city, to),
        Command::TransferPerson { person, city } => {
            return PersonTransfer::prepare(rules, game, actor, *person, *city).map(|_| ());
        }
        Command::MovePerson { person, to } => {
            return PersonMove::prepare(rules, game, actor, *person, *to).map(|_| ());
        }
        Command::SkipPerson { .. } | Command::SleepPerson { .. } | Command::WakePerson { .. } => {
            return PersonWaitPlan::prepare(rules, game, actor, cmd).map(|_| ());
        }
        Command::DisbandPerson { person } => {
            return validate_person_disband(rules, game, actor, *person);
        }
        Command::PurchaseNaturalist { city } => {
            return NaturalistPurchase::prepare(rules, game, actor, *city).map(|_| ());
        }
        Command::Recruit { class, payment } => {
            return prepare_recruitment(rules, game, actor, *class, payment).map(|_| ());
        }
        Command::Pass { class } => {
            return PersonPass::prepare(rules, game, actor, *class).map(|_| ());
        }
        Command::Activate { person, target } => {
            return PersonActivation::prepare(rules, game, actor, *person, target).map(|_| ());
        }
        Command::MoveWork { .. } | Command::SwapWorks { .. } => {
            return WorkRelocation::prepare(game, actor, cmd).map(|_| ());
        }
        Command::Excavate { .. } | Command::Dig { .. } => {
            return Excavation::prepare(rules, game, actor, cmd).map(|_| ());
        }
        Command::ChooseArtifactOrigin { origin } => {
            return ArtifactOriginSelection::prepare(rules, game, actor, *origin).map(|_| ());
        }
        Command::FoundPark { unit, city, plots } => {
            return ParkDesignation::prepare(rules, game, actor, *unit, *city, *plots).map(|_| ());
        }
    };
    if valid {
        Ok(())
    } else {
        Err(COMMAND_PREREQUISITES.into())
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
            return match PersonTransfer::prepare(rules, game, actor, person, city) {
                Ok(plan) => plan.apply(rules, game),
                Err(error) => vec![error],
            };
        }
        Command::MovePerson { person, to } => {
            return match PersonMove::prepare(rules, game, actor, person, to) {
                Ok(plan) => plan.apply(rules, game),
                Err(error) => vec![error],
            };
        }
        Command::SkipPerson { .. } | Command::SleepPerson { .. } | Command::WakePerson { .. } => {
            return match PersonWaitPlan::prepare(rules, game, actor, &cmd) {
                Ok(plan) => {
                    plan.apply(game);
                    Vec::new()
                }
                Err(error) => vec![error],
            };
        }
        Command::DisbandPerson { person } => {
            if let Err(error) = validate_person_disband(rules, game, actor, person) {
                return vec![error];
            }
            retire_person(rules, game, person as usize);
            return Vec::new();
        }
        Command::PurchaseNaturalist { city } => {
            return match NaturalistPurchase::prepare(rules, game, actor, city) {
                Ok(purchase) => purchase.apply(rules, game),
                Err(error) => vec![error],
            };
        }
        Command::Recruit { class, payment } => {
            return RecruitmentPlan::unchecked(rules, game, actor, class, payment)
                .apply(rules, game);
        }
        Command::Pass { class } => {
            return match PersonPass::prepare(rules, game, actor, class) {
                Ok(plan) => plan.apply(rules, game),
                Err(error) => vec![error],
            };
        }
        Command::Activate { person, target } => {
            return match PersonActivation::prepare(rules, game, actor, person, &target) {
                Ok(activation) => activation.apply(rules, game),
                Err(error) => vec![error],
            };
        }
        Command::MoveWork { .. } | Command::SwapWorks { .. } => {
            return match WorkRelocation::prepare(game, actor, &cmd) {
                Ok(plan) => plan.apply(rules, game),
                Err(error) => vec![error],
            };
        }
        Command::Excavate { .. } | Command::Dig { .. } => {
            return match Excavation::prepare(rules, game, actor, &cmd) {
                Ok(excavation) => excavation.apply(rules, game),
                Err(error) => vec![error],
            };
        }
        Command::ChooseArtifactOrigin { origin } => {
            return match ArtifactOriginSelection::prepare(rules, game, actor, origin) {
                Ok(selection) => selection.apply(rules, game),
                Err(error) => vec![error],
            };
        }
        Command::FoundPark { unit, city, plots } => {
            return match ParkDesignation::prepare(rules, game, actor, unit, city, plots) {
                Ok(designation) => designation.apply(rules, game),
                Err(error) => vec![error],
            };
        }
    }
    complete_action(rules, game)
}

fn complete_action(rules: &Ruleset, game: &mut Game) -> Vec<String> {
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

pub fn unit_available(game: &Game, city: CityId, kind: UnitKind) -> bool {
    match kind {
        UnitKind::Naturalist => false,
        UnitKind::Archaeologist => archaeologist_available(game, city),
        _ => true,
    }
}

/// Capacity loss on a surviving conversion preserves identity in an unslotted,
/// recipient-owned reserve. It is not a native storage-mechanics assertion.
pub(crate) fn normalize_captured_works(
    game: &mut Game,
    city: CityId,
    owner: PlayerId,
    keys: &BTreeMap<BuildingKind, BuildingKind>,
) {
    let capacity = slots(game, city);
    for (index, work) in game.systems.culture.works.iter_mut().enumerate() {
        if game
            .systems
            .culture
            .destroyed_works
            .contains(&(index as u32))
        {
            continue;
        }
        let Some(slot) = work.location.slot() else {
            continue;
        };
        if slot.city != city {
            continue;
        }
        let mut next = slot.clone();
        if let Some(key) = next.owner.building().and_then(|kind| keys.get(&kind)) {
            next.owner = SlotOwner::Building(*key);
        }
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
    game: &Game,
    city: CityId,
    replacement: impl Fn(BuildingKind) -> Option<BuildingKind>,
    removed: impl Fn(BuildingKind) -> bool,
) -> Result<(), String> {
    let mut capacity = None;
    let mut destinations = BTreeSet::new();
    for (id, work) in game.systems.culture.works.iter().enumerate() {
        let Some(slot) = work.location.slot().filter(|s| s.city == city) else {
            continue;
        };
        if game.systems.culture.destroyed_works.contains(&(id as u32))
            || slot.owner.building().is_some_and(&removed)
        {
            continue;
        }
        if !capacity
            .get_or_insert_with(|| slots(game, city))
            .contains(slot)
            || !accepts(slot, work.kind)
        {
            return Err("invalid captured Great Work slot".into());
        }
        let owner = slot
            .owner
            .building()
            .and_then(&replacement)
            .map_or(slot.owner, SlotOwner::Building);
        if !destinations.insert((owner, slot.index)) {
            return Err("captured Great Work rekey collision".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod slot_owner_tests {
    use super::*;

    #[test]
    fn legacy_building_field_round_trips_both_stock_slot_owners() {
        for (wire, owner) in [
            (
                r#"{"city":2,"building":"library","index":0}"#,
                BuildingKind::Library.into(),
            ),
            (
                r#"{"city":2,"building":"great_library","index":0}"#,
                WonderKind::GreatLibrary.into(),
            ),
        ] {
            let slot: Slot = serde_json::from_str(wire).unwrap();
            assert_eq!(slot.owner, owner);
            assert_eq!(serde_json::to_string(&slot).unwrap(), wire);
        }
    }

    #[test]
    fn mixed_slots_keep_the_original_lexical_order() {
        let mut owners: Vec<_> = BuildingKind::ALL
            .iter()
            .copied()
            .map(SlotOwner::from)
            .chain(WonderKind::ALL.iter().copied().map(SlotOwner::from))
            .collect();
        owners.sort_unstable();
        let keys: Vec<_> = owners
            .iter()
            .map(|owner| serde_json::to_string(owner).unwrap())
            .collect();
        assert!(keys.windows(2).all(|neighbors| neighbors[0] < neighbors[1]));
    }
}
