use std::{collections::BTreeSet, fmt, ops::Deref};

use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeSeq};

use crate::model::Key;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Category {
    Pantheon,
    Founder,
    Follower,
    Worship,
    Enhancer,
}

#[derive(Clone, Copy, Debug)]
pub struct Belief {
    pub key: &'static str,
    pub name: &'static str,
    pub category: Category,
}

macro_rules! belief_catalog {
    ($($id:ident => ($key:literal, $name:literal, $category:ident)),+ $(,)?) => {
        /// Identity of a stock religious belief, including Pantheons.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u8)]
        pub enum BeliefId {
            $($id),+
        }

        impl BeliefId {
            pub(super) const ALL: &[Self] = &[$(Self::$id),+];

            pub const fn definition(self) -> Belief {
                match self {
                    $(Self::$id => Belief { key: $key, name: $name, category: Category::$category }),+
                }
            }

            pub fn from_key(key: &str) -> Option<Self> {
                match key {
                    $($key => Some(Self::$id),)+
                    _ => None,
                }
            }
        }
    };
}

// Catalog order controls player-facing choices and Worship replacement precedence.
belief_catalog! {
    CityPatronGoddess => ("city_patron_goddess", "City Patron Goddess", Pantheon),
    GodOfHealing => ("god_of_healing", "God of Healing", Pantheon),
    GodOfWar => ("god_of_war", "God of War", Pantheon),
    GodOfTheForge => ("god_of_the_forge", "God of the Forge", Pantheon),
    InitiationRites => ("initiation_rites", "Initiation Rites", Pantheon),
    MonumentToTheGods => ("monument_to_the_gods", "Monument to the Gods", Pantheon),
    PapalPrimacy => ("papal_primacy", "Papal Primacy", Founder),
    HolyWaters => ("holy_waters", "Holy Waters", Enhancer),
    Reliquaries => ("reliquaries", "Reliquaries", Follower),
    WarriorMonks => ("warrior_monks", "Warrior Monks", Follower),
    Crusade => ("crusade", "Crusade", Enhancer),
    DefenderOfTheFaith => ("defender_of_the_faith", "Defender of the Faith", Enhancer),
    MissionaryZeal => ("missionary_zeal", "Missionary Zeal", Enhancer),
    ReligiousColonization => ("religious_colonization", "Religious Colonization", Enhancer),
    DivineSpark => ("divine_spark", "Divine Spark", Pantheon),
    ReligiousSettlements => ("religious_settlements", "Religious Settlements", Pantheon),
    FertilityRites => ("fertility_rites", "Fertility Rites", Pantheon),
    GodOfTheSea => ("god_of_the_sea", "God of the Sea", Pantheon),
    GodOfTheOpenSky => ("god_of_the_open_sky", "God of the Open Sky", Pantheon),
    GoddessOfTheHunt => ("goddess_of_the_hunt", "Goddess of the Hunt", Pantheon),
    StoneCircles => ("stone_circles", "Stone Circles", Pantheon),
    ReligiousIdols => ("religious_idols", "Religious Idols", Pantheon),
    RiverGoddess => ("river_goddess", "River Goddess", Pantheon),
    EarthGoddess => ("earth_goddess", "Earth Goddess", Pantheon),
    FireGoddess => ("fire_goddess", "Fire Goddess", Pantheon),
    SacredPath => ("sacred_path", "Sacred Path", Pantheon),
    DanceOfTheAurora => ("dance_of_the_aurora", "Dance of the Aurora", Pantheon),
    DesertFolklore => ("desert_folklore", "Desert Folklore", Pantheon),
    GodOfCraftsmen => ("god_of_craftsmen", "God of Craftsmen", Pantheon),
    GoddessOfFestivals => ("goddess_of_festivals", "Goddess of Festivals", Pantheon),
    LadyOfTheReedsAndMarshes => ("lady_of_the_reeds_and_marshes", "Lady of the Reeds and Marshes", Pantheon),
    Tithe => ("tithe", "Tithe", Founder),
    CrossCulturalDialogue => ("cross_cultural_dialogue", "Cross-Cultural Dialogue", Founder),
    WorldChurch => ("world_church", "World Church", Founder),
    Pilgrimage => ("pilgrimage", "Pilgrimage", Founder),
    Stewardship => ("stewardship", "Stewardship", Founder),
    LayMinistry => ("lay_ministry", "Lay Ministry", Founder),
    SacredPlaces => ("sacred_places", "Sacred Places", Founder),
    ReligiousUnity => ("religious_unity", "Religious Unity", Founder),
    FeedTheWorld => ("feed_the_world", "Feed the World", Follower),
    DivineInspiration => ("divine_inspiration", "Divine Inspiration", Follower),
    WorkEthic => ("work_ethic", "Work Ethic", Follower),
    ReligiousCommunity => ("religious_community", "Religious Community", Follower),
    ZenMeditation => ("zen_meditation", "Zen Meditation", Follower),
    ChoralMusic => ("choral_music", "Choral Music", Follower),
    JesuitEducation => ("jesuit_education", "Jesuit Education", Follower),
    Gurdwara => ("gurdwara", "Gurdwara", Worship),
    MeetingHouse => ("meeting_house", "Meeting House", Worship),
    Mosque => ("mosque", "Mosque", Worship),
    Pagoda => ("pagoda", "Pagoda", Worship),
    Synagogue => ("synagogue", "Synagogue", Worship),
    Wat => ("wat", "Wat", Worship),
    Stupa => ("stupa", "Stupa", Worship),
    Cathedral => ("cathedral", "Cathedral", Worship),
    DarEMehr => ("dar_e_mehr", "Dar-e Mehr", Worship),
    HolyOrder => ("holy_order", "Holy Order", Enhancer),
    Scripture => ("scripture", "Scripture", Enhancer),
    ItinerantPreachers => ("itinerant_preachers", "Itinerant Preachers", Enhancer),
    MonasticIsolation => ("monastic_isolation", "Monastic Isolation", Enhancer),
}

/// Only selectable beliefs with implemented effects are registered.
pub fn beliefs() -> Vec<Belief> {
    BeliefId::ALL.iter().map(|id| id.definition()).collect()
}

const BELIEF_COUNT: usize = BeliefId::ALL.len();
const _: () = assert!(BELIEF_COUNT <= u64::BITS as usize);

impl BeliefId {
    pub const fn key(self) -> &'static str {
        self.definition().key
    }

    pub const fn category(self) -> Category {
        self.definition().category
    }

    const fn bit(self) -> u64 {
        LEXICAL_BITS[self as usize]
    }
}

// Assign bits in snapshot key order so iteration only visits set bits.
const LEXICAL_IDS: [BeliefId; BELIEF_COUNT] = {
    let mut ids = [BeliefId::ALL[0]; BELIEF_COUNT];
    let mut index = 0;
    while index < BELIEF_COUNT {
        let id = BeliefId::ALL[index];
        let mut position = index;
        while position > 0 && key_less(id.key().as_bytes(), ids[position - 1].key().as_bytes()) {
            ids[position] = ids[position - 1];
            position -= 1;
        }
        ids[position] = id;
        index += 1;
    }
    ids
};

const fn key_less(left: &[u8], right: &[u8]) -> bool {
    let mut index = 0;
    while index < left.len() && index < right.len() {
        if left[index] != right[index] {
            return left[index] < right[index];
        }
        index += 1;
    }
    left.len() < right.len()
}

const LEXICAL_BITS: [u64; BELIEF_COUNT] = {
    let mut bits = [0; BELIEF_COUNT];
    let mut index = 0;
    while index < BELIEF_COUNT {
        bits[LEXICAL_IDS[index] as usize] = 1 << index;
        index += 1;
    }
    bits
};

/// A belief name stored as a stock identity when the catalog recognizes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeliefKey(BeliefIdentity);

#[derive(Clone, Debug, PartialEq, Eq)]
enum BeliefIdentity {
    Stock(BeliefId),
    Other(Key),
}

impl BeliefKey {
    pub fn as_str(&self) -> &str {
        match &self.0 {
            BeliefIdentity::Stock(id) => id.key(),
            BeliefIdentity::Other(key) => key,
        }
    }

    pub fn id(&self) -> Option<BeliefId> {
        match self.0 {
            BeliefIdentity::Stock(id) => Some(id),
            BeliefIdentity::Other(_) => None,
        }
    }
}

impl Deref for BeliefKey {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl From<BeliefId> for BeliefKey {
    fn from(id: BeliefId) -> Self {
        Self(BeliefIdentity::Stock(id))
    }
}

impl From<&str> for BeliefKey {
    fn from(key: &str) -> Self {
        match BeliefId::from_key(key) {
            Some(id) => id.into(),
            None => Self(BeliefIdentity::Other(key.into())),
        }
    }
}

impl From<Key> for BeliefKey {
    fn from(key: Key) -> Self {
        match BeliefId::from_key(&key) {
            Some(id) => id.into(),
            None => Self(BeliefIdentity::Other(key)),
        }
    }
}

impl Serialize for BeliefKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for BeliefKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Key::deserialize(deserializer).map(Self::from)
    }
}

/// A religion's selected beliefs, serialized as a lexical array of rule names.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct BeliefSet {
    known: u64,
    // Authored snapshots can retain keys outside the stock catalog.
    other: BTreeSet<Key>,
}

impl BeliefSet {
    pub fn contains_id(&self, id: BeliefId) -> bool {
        self.known & id.bit() != 0
    }

    pub fn insert_id(&mut self, id: BeliefId) -> bool {
        let previous = self.known;
        self.known |= id.bit();
        self.known != previous
    }

    pub fn contains(&self, key: &str) -> bool {
        match BeliefId::from_key(key) {
            Some(id) => self.contains_id(id),
            None => self.other.contains(key),
        }
    }

    pub fn insert(&mut self, key: Key) -> bool {
        self.insert_key(key.into())
    }

    pub(super) fn insert_key(&mut self, key: BeliefKey) -> bool {
        match key.0 {
            BeliefIdentity::Stock(id) => self.insert_id(id),
            BeliefIdentity::Other(key) => self.other.insert(key),
        }
    }

    pub fn remove(&mut self, key: &str) -> bool {
        match BeliefId::from_key(key) {
            Some(id) => {
                let previous = self.known;
                self.known &= !id.bit();
                self.known != previous
            }
            None => self.other.remove(key),
        }
    }

    pub fn clear(&mut self) {
        self.known = 0;
        self.other.clear();
    }

    pub fn len(&self) -> usize {
        self.known.count_ones() as usize + self.other.len()
    }

    pub fn is_empty(&self) -> bool {
        self.known == 0 && self.other.is_empty()
    }

    pub fn iter_ids(&self) -> impl Iterator<Item = BeliefId> + Clone + use<> {
        let mut bits = self.known;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let index = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            Some(LEXICAL_IDS[index])
        })
    }

    pub fn iter<'a>(&'a self) -> impl Iterator<Item = &'a str> {
        crate::ids::merge_names(
            self.iter_ids().map(|id| -> &'a str { id.key() }),
            self.other.iter().map(Key::as_str),
        )
    }
}

impl fmt::Debug for BeliefSet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.iter()).finish()
    }
}

impl<const N: usize> From<[Key; N]> for BeliefSet {
    fn from(keys: [Key; N]) -> Self {
        keys.into_iter().collect()
    }
}

impl FromIterator<Key> for BeliefSet {
    fn from_iter<T: IntoIterator<Item = Key>>(keys: T) -> Self {
        let mut set = Self::default();
        set.extend(keys);
        set
    }
}

impl Extend<Key> for BeliefSet {
    fn extend<T: IntoIterator<Item = Key>>(&mut self, keys: T) {
        for key in keys {
            self.insert(key);
        }
    }
}

impl Serialize for BeliefSet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.len()))?;
        for key in self.iter() {
            sequence.serialize_element(key)?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for BeliefSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(|keys| keys.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Player, Religion};

    #[test]
    fn stock_beliefs_have_unique_ids_and_lexical_membership_order() {
        let mut beliefs = BeliefSet::default();
        for &id in BeliefId::ALL {
            assert_eq!(BeliefId::from_key(id.key()), Some(id));
            assert!(beliefs.insert_id(id));
        }
        assert_eq!(beliefs.len(), BELIEF_COUNT);
        assert!(beliefs.iter().is_sorted());
        assert!(beliefs.iter_ids().eq(LEXICAL_IDS));
    }

    #[test]
    fn old_religion_snapshot_preserves_stock_and_authored_belief_names() {
        let snapshot = serde_json::json!({
            "founder": 3,
            "name": "Chosen Faith",
            "beliefs": ["work_ethic", "authored_belief", "tithe", "topical_belief", "tithe"],
            "holy_city": null
        });
        let mut religion: Religion = serde_json::from_value(snapshot).unwrap();

        assert_eq!(religion.beliefs.len(), 4);
        assert!(religion.beliefs.contains_id(BeliefId::WorkEthic));
        assert!(religion.beliefs.contains("topical_belief"));
        assert!(!religion.beliefs.insert_id(BeliefId::Tithe));
        assert!(!religion.beliefs.insert("authored_belief".into()));
        assert_eq!(
            serde_json::to_value(&religion).unwrap()["beliefs"],
            serde_json::json!(["authored_belief", "tithe", "topical_belief", "work_ethic"]),
        );
        assert!(religion.beliefs.remove("topical_belief"));
        assert!(religion.beliefs.remove("work_ethic"));
        assert!(!religion.beliefs.contains_id(BeliefId::WorkEthic));
        religion.beliefs.clear();
        assert!(religion.beliefs.is_empty());
    }

    #[test]
    fn old_player_snapshot_accepts_stock_and_authored_pantheon_names() {
        let snapshot = serde_json::to_value(Player::default()).unwrap();
        for (key, id) in [
            ("god_of_the_sea", Some(BeliefId::GodOfTheSea)),
            ("authored_pantheon", None),
        ] {
            let mut snapshot = snapshot.clone();
            snapshot["pantheon"] = serde_json::json!(key);
            let player: Player = serde_json::from_value(snapshot.clone()).unwrap();
            assert_eq!(player.pantheon.as_deref(), Some(key));
            assert_eq!(player.pantheon.as_ref().and_then(BeliefKey::id), id);
            assert_eq!(serde_json::to_value(player).unwrap(), snapshot);
        }
    }
}
