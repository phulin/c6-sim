use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeSeq};

use crate::rules::stock_kinds::stock_kind;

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
    pub id: BeliefId,
    pub name: &'static str,
    pub category: Category,
}

stock_kind!(
    /// Identity of a stock religious belief, including Pantheons.
    BeliefId, "belief" {
        Cathedral = "cathedral",
        ChoralMusic = "choral_music",
        CityPatronGoddess = "city_patron_goddess",
        CrossCulturalDialogue = "cross_cultural_dialogue",
        Crusade = "crusade",
        DanceOfTheAurora = "dance_of_the_aurora",
        DarEMehr = "dar_e_mehr",
        DefenderOfTheFaith = "defender_of_the_faith",
        DesertFolklore = "desert_folklore",
        DivineInspiration = "divine_inspiration",
        DivineSpark = "divine_spark",
        EarthGoddess = "earth_goddess",
        FeedTheWorld = "feed_the_world",
        FertilityRites = "fertility_rites",
        FireGoddess = "fire_goddess",
        GodOfCraftsmen = "god_of_craftsmen",
        GodOfHealing = "god_of_healing",
        GodOfTheForge = "god_of_the_forge",
        GodOfTheOpenSky = "god_of_the_open_sky",
        GodOfTheSea = "god_of_the_sea",
        GodOfWar = "god_of_war",
        GoddessOfFestivals = "goddess_of_festivals",
        GoddessOfTheHunt = "goddess_of_the_hunt",
        Gurdwara = "gurdwara",
        HolyOrder = "holy_order",
        HolyWaters = "holy_waters",
        InitiationRites = "initiation_rites",
        ItinerantPreachers = "itinerant_preachers",
        JesuitEducation = "jesuit_education",
        LadyOfTheReedsAndMarshes = "lady_of_the_reeds_and_marshes",
        LayMinistry = "lay_ministry",
        MeetingHouse = "meeting_house",
        MissionaryZeal = "missionary_zeal",
        MonasticIsolation = "monastic_isolation",
        MonumentToTheGods = "monument_to_the_gods",
        Mosque = "mosque",
        Pagoda = "pagoda",
        PapalPrimacy = "papal_primacy",
        Pilgrimage = "pilgrimage",
        ReligiousColonization = "religious_colonization",
        ReligiousCommunity = "religious_community",
        ReligiousIdols = "religious_idols",
        ReligiousSettlements = "religious_settlements",
        ReligiousUnity = "religious_unity",
        Reliquaries = "reliquaries",
        RiverGoddess = "river_goddess",
        SacredPath = "sacred_path",
        SacredPlaces = "sacred_places",
        Scripture = "scripture",
        Stewardship = "stewardship",
        StoneCircles = "stone_circles",
        Stupa = "stupa",
        Synagogue = "synagogue",
        Tithe = "tithe",
        WarriorMonks = "warrior_monks",
        Wat = "wat",
        WorkEthic = "work_ethic",
        WorldChurch = "world_church",
        ZenMeditation = "zen_meditation",
    }
);

macro_rules! belief_catalog {
    ($($id:ident => ($name:literal, $category:ident)),+ $(,)?) => {
        impl BeliefId {
            pub(super) const CHOICE_ORDER: &[Self] = &[$(Self::$id),+];

            pub const fn definition(self) -> Belief {
                match self {
                    $(Self::$id => Belief { id: self, name: $name, category: Category::$category }),+
                }
            }
        }
    };
}

// Preserve the player-facing order of Pantheon, founding, and Evangelize choices.
belief_catalog! {
    CityPatronGoddess => ("City Patron Goddess", Pantheon),
    GodOfHealing => ("God of Healing", Pantheon),
    GodOfWar => ("God of War", Pantheon),
    GodOfTheForge => ("God of the Forge", Pantheon),
    InitiationRites => ("Initiation Rites", Pantheon),
    MonumentToTheGods => ("Monument to the Gods", Pantheon),
    PapalPrimacy => ("Papal Primacy", Founder),
    HolyWaters => ("Holy Waters", Enhancer),
    Reliquaries => ("Reliquaries", Follower),
    WarriorMonks => ("Warrior Monks", Follower),
    Crusade => ("Crusade", Enhancer),
    DefenderOfTheFaith => ("Defender of the Faith", Enhancer),
    MissionaryZeal => ("Missionary Zeal", Enhancer),
    ReligiousColonization => ("Religious Colonization", Enhancer),
    DivineSpark => ("Divine Spark", Pantheon),
    ReligiousSettlements => ("Religious Settlements", Pantheon),
    FertilityRites => ("Fertility Rites", Pantheon),
    GodOfTheSea => ("God of the Sea", Pantheon),
    GodOfTheOpenSky => ("God of the Open Sky", Pantheon),
    GoddessOfTheHunt => ("Goddess of the Hunt", Pantheon),
    StoneCircles => ("Stone Circles", Pantheon),
    ReligiousIdols => ("Religious Idols", Pantheon),
    RiverGoddess => ("River Goddess", Pantheon),
    EarthGoddess => ("Earth Goddess", Pantheon),
    FireGoddess => ("Fire Goddess", Pantheon),
    SacredPath => ("Sacred Path", Pantheon),
    DanceOfTheAurora => ("Dance of the Aurora", Pantheon),
    DesertFolklore => ("Desert Folklore", Pantheon),
    GodOfCraftsmen => ("God of Craftsmen", Pantheon),
    GoddessOfFestivals => ("Goddess of Festivals", Pantheon),
    LadyOfTheReedsAndMarshes => ("Lady of the Reeds and Marshes", Pantheon),
    Tithe => ("Tithe", Founder),
    CrossCulturalDialogue => ("Cross-Cultural Dialogue", Founder),
    WorldChurch => ("World Church", Founder),
    Pilgrimage => ("Pilgrimage", Founder),
    Stewardship => ("Stewardship", Founder),
    LayMinistry => ("Lay Ministry", Founder),
    SacredPlaces => ("Sacred Places", Founder),
    ReligiousUnity => ("Religious Unity", Founder),
    FeedTheWorld => ("Feed the World", Follower),
    DivineInspiration => ("Divine Inspiration", Follower),
    WorkEthic => ("Work Ethic", Follower),
    ReligiousCommunity => ("Religious Community", Follower),
    ZenMeditation => ("Zen Meditation", Follower),
    ChoralMusic => ("Choral Music", Follower),
    JesuitEducation => ("Jesuit Education", Follower),
    Gurdwara => ("Gurdwara", Worship),
    MeetingHouse => ("Meeting House", Worship),
    Mosque => ("Mosque", Worship),
    Pagoda => ("Pagoda", Worship),
    Synagogue => ("Synagogue", Worship),
    Wat => ("Wat", Worship),
    Stupa => ("Stupa", Worship),
    Cathedral => ("Cathedral", Worship),
    DarEMehr => ("Dar-e Mehr", Worship),
    HolyOrder => ("Holy Order", Enhancer),
    Scripture => ("Scripture", Enhancer),
    ItinerantPreachers => ("Itinerant Preachers", Enhancer),
    MonasticIsolation => ("Monastic Isolation", Enhancer),
}

/// Only selectable beliefs with implemented effects are registered.
pub fn beliefs() -> Vec<Belief> {
    BeliefId::CHOICE_ORDER
        .iter()
        .map(|id| id.definition())
        .collect()
}

const _: () = assert!(BeliefId::ALL.len() <= u64::BITS as usize);

impl BeliefId {
    pub const fn category(self) -> Category {
        self.definition().category
    }

    const fn bit(self) -> u64 {
        1 << self.index()
    }
}

/// A religion's selected beliefs, serialized as a lexical array of rule names.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct BeliefSet(u64);

impl BeliefSet {
    pub fn contains(&self, id: BeliefId) -> bool {
        self.0 & id.bit() != 0
    }

    pub fn insert(&mut self, id: BeliefId) -> bool {
        let previous = self.0;
        self.0 |= id.bit();
        self.0 != previous
    }

    pub fn remove(&mut self, id: BeliefId) -> bool {
        let previous = self.0;
        self.0 &= !id.bit();
        self.0 != previous
    }

    pub fn clear(&mut self) {
        self.0 = 0;
    }

    pub fn len(&self) -> usize {
        self.0.count_ones() as usize
    }

    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = BeliefId> + Clone + use<> {
        let mut bits = self.0;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let index = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            Some(BeliefId::ALL[index])
        })
    }
}

impl fmt::Debug for BeliefSet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.iter()).finish()
    }
}

impl<const N: usize> From<[BeliefId; N]> for BeliefSet {
    fn from(ids: [BeliefId; N]) -> Self {
        ids.into_iter().collect()
    }
}

impl FromIterator<BeliefId> for BeliefSet {
    fn from_iter<T: IntoIterator<Item = BeliefId>>(ids: T) -> Self {
        let mut set = Self::default();
        set.extend(ids);
        set
    }
}

impl Extend<BeliefId> for BeliefSet {
    fn extend<T: IntoIterator<Item = BeliefId>>(&mut self, ids: T) {
        for id in ids {
            self.insert(id);
        }
    }
}

impl Serialize for BeliefSet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.len()))?;
        for id in self.iter() {
            sequence.serialize_element(&id)?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for BeliefSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(|ids| ids.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Player, Religion};

    #[test]
    fn stock_beliefs_have_unique_ids_and_lexical_membership_order() {
        let mut beliefs = BeliefSet::default();
        for (index, &id) in BeliefId::ALL.iter().enumerate() {
            assert_eq!(BeliefId::from_key(id.as_str()), Some(id));
            assert_eq!(id.index(), index);
            assert!(beliefs.insert(id));
        }
        assert_eq!(beliefs.len(), BeliefId::ALL.len());
        assert!(beliefs.iter().map(BeliefId::as_str).is_sorted());
        assert!(beliefs.iter().eq(BeliefId::ALL.iter().copied()));
    }

    #[test]
    fn old_religion_snapshot_preserves_stock_belief_names_in_lexical_order() {
        let snapshot = serde_json::json!({
            "founder": 3,
            "name": "Chosen Faith",
            "beliefs": ["work_ethic", "god_of_war", "tithe", "crusade", "tithe"],
            "holy_city": null
        });
        let mut religion: Religion = serde_json::from_value(snapshot).unwrap();

        assert_eq!(religion.name, "Chosen Faith");
        assert_eq!(religion.beliefs.len(), 4);
        assert!(religion.beliefs.contains(BeliefId::WorkEthic));
        assert!(!religion.beliefs.insert(BeliefId::Tithe));
        assert_eq!(
            serde_json::to_value(&religion).unwrap()["beliefs"],
            serde_json::json!(["crusade", "god_of_war", "tithe", "work_ethic"]),
        );
        assert!(religion.beliefs.remove(BeliefId::WorkEthic));
        assert!(!religion.beliefs.contains(BeliefId::WorkEthic));
        religion.beliefs.clear();
        assert!(religion.beliefs.is_empty());
    }

    #[test]
    fn belief_rules_preserve_lexical_wire_keys() {
        use crate::rules::{BeliefDef, stock_kinds::KindMap};

        let encoded = r#"{"work_ethic":{"name":"Work Ethic","modifiers":[]},"tithe":{"name":"Tithe","modifiers":[]}}"#;
        let definitions: KindMap<BeliefId, BeliefDef> = serde_json::from_str(encoded).unwrap();
        assert_eq!(definitions[BeliefId::Tithe].name, "Tithe");
        let encoded = serde_json::to_string(&definitions).unwrap();
        assert!(encoded.starts_with(r#"{"tithe":"#));
        assert!(encoded.contains(r#","work_ethic":"#));
    }

    #[test]
    fn religion_command_beliefs_preserve_wire_keys_and_reject_unknown_names() {
        use crate::religion::Command;

        let wire = serde_json::json!({
            "Found": {
                "prophet": 1,
                "city": 2,
                "name": "Player-chosen faith",
                "founder": "tithe",
                "follower": "work_ethic"
            }
        });
        let parsed: Command = serde_json::from_value(wire).unwrap();
        assert!(matches!(
            parsed,
            Command::Found {
                additional_belief: BeliefId::Tithe,
                follower: BeliefId::WorkEthic,
                ..
            }
        ));
        let encoded = serde_json::to_value(parsed).unwrap();
        assert_eq!(encoded["Found"]["additional_belief"], "tithe");
        assert_eq!(encoded["Found"]["follower"], "work_ethic");
        assert_eq!(encoded["Found"]["name"], "Player-chosen faith");

        let invalid = r#"{"SelectPantheon":{"belief":"unknown_belief"}}"#;
        assert!(
            serde_json::from_str::<Command>(invalid)
                .unwrap_err()
                .to_string()
                .contains("unknown belief unknown_belief")
        );
    }

    #[test]
    fn old_player_snapshot_preserves_the_stock_pantheon_key() {
        let mut snapshot = serde_json::to_value(Player::default()).unwrap();
        snapshot["pantheon"] = serde_json::json!("god_of_the_sea");
        let player: Player = serde_json::from_value(snapshot.clone()).unwrap();
        assert_eq!(player.pantheon, Some(BeliefId::GodOfTheSea));
        assert_eq!(serde_json::to_value(player).unwrap(), snapshot);
    }
}
