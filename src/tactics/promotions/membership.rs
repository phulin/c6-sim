use std::{collections::BTreeSet, fmt};

use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeSeq};

use crate::model::Key;

macro_rules! promotion_ids {
    ($($variant:ident => $key:literal),+ $(,)?) => {
        /// A stock unit promotion shared by rules and gameplay state.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u8)]
        pub enum PromotionId {
            $($variant),+
        }

        impl PromotionId {
            const ALL: &[Self] = &[$(Self::$variant),+];

            pub const fn key(self) -> &'static str {
                match self {
                    $(Self::$variant => $key),+
                }
            }

            pub fn from_key(key: &str) -> Option<Self> {
                match key {
                    $($key => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

// Lexical key order is used for snapshots. The separate promotion tree controls
// the order in which players see or inherit promotions.
promotion_ids! {
    AdvancedEngines => "advanced_engines",
    AdvancedRangefinding => "advanced_rangefinding",
    Alpine => "alpine",
    Ambush => "ambush",
    Amphibious => "amphibious",
    ArmorPiercing => "armor_piercing",
    ArrowStorm => "arrow_storm",
    AuxiliaryShips => "auxiliary_ships",
    Barding => "barding",
    Battlecry => "battlecry",
    Boarding => "boarding",
    Bombardment => "bombardment",
    BoxFormation => "box_formation",
    Breakthrough => "breakthrough",
    Camouflage => "camouflage",
    Caparison => "caparison",
    Chaplain => "chaplain",
    Charge => "charge",
    ChokePoints => "choke_points",
    CloseAirSupport => "close_air_support",
    CobraStrike => "cobra_strike",
    CockpitArmor => "cockpit_armor",
    CoincidenceRangefinding => "coincidence_rangefinding",
    Commando => "commando",
    Convoy => "convoy",
    Coursers => "coursers",
    CreepingAttack => "creeping_attack",
    CrewWeapons => "crew_weapons",
    DancingCrane => "dancing_crane",
    Debater => "debater",
    DeckCrews => "deck_crews",
    Depredation => "depredation",
    Disciples => "disciples",
    Dogfighting => "dogfighting",
    DoubleEnvelopment => "double_envelopment",
    DropTanks => "drop_tanks",
    Echelon => "echelon",
    EliteGuard => "elite_guard",
    Embolon => "embolon",
    Emplacement => "emplacement",
    EscortMobility => "escort_mobility",
    EvasiveManeuvers => "evasive_maneuvers",
    ExpertCrew => "expert_crew",
    ExpertMarksman => "expert_marksman",
    ExplodingPalms => "exploding_palms",
    FlightDeck => "flight_deck",
    FoldingWings => "folding_wings",
    ForwardObservers => "forward_observers",
    Garrison => "garrison",
    GrapeShot => "grape_shot",
    GroundCrews => "ground_crews",
    Guerrilla => "guerrilla",
    HangarDeck => "hangar_deck",
    HeathenConversion => "heathen_conversion",
    Helmsman => "helmsman",
    HoldTheLine => "hold_the_line",
    HomingTorpedoes => "homing_torpedoes",
    Incendiaries => "incendiaries",
    IndulgenceVendor => "indulgence_vendor",
    Interceptor => "interceptor",
    JangiKara => "jangi_kara",
    JangiMojeh => "jangi_mojeh",
    LineOfBattle => "line_of_battle",
    LongRange => "long_range",
    Loot => "loot",
    Marauding => "marauding",
    Martyr => "martyr",
    Observation => "observation",
    Orator => "orator",
    Pilgrim => "pilgrim",
    PreparatoryFire => "preparatory_fire",
    Proselytizer => "proselytizer",
    ProximityFuses => "proximity_fuses",
    Pursuit => "pursuit",
    Ranger => "ranger",
    ReactiveArmor => "reactive_armor",
    Redeploy => "redeploy",
    ReinforcedHull => "reinforced_hull",
    RollingBarrage => "rolling_barrage",
    Rout => "rout",
    Rutter => "rutter",
    Sanjo => "sanjo",
    Schiltron => "schiltron",
    ScoutPlanes => "scout_planes",
    Sentry => "sentry",
    ShadowStrike => "shadow_strike",
    Shells => "shells",
    Shrapnel => "shrapnel",
    SilentRunning => "silent_running",
    SpikingTheGuns => "spiking_the_guns",
    Spyglass => "spyglass",
    Square => "square",
    Strafe => "strafe",
    Supercarrier => "supercarrier",
    Superfortress => "superfortress",
    SupplyFleet => "supply_fleet",
    Suppression => "suppression",
    SweepingWind => "sweeping_wind",
    SwiftKeel => "swift_keel",
    TacticalMaintenance => "tactical_maintenance",
    TankBuster => "tank_buster",
    Tegh => "tegh",
    Thrust => "thrust",
    TorpedoBomber => "torpedo_bomber",
    Tortoise => "tortoise",
    Translator => "translator",
    TrehsoolMukh => "trehsool_mukh",
    TwilightVeil => "twilight_veil",
    UrbanWarfare => "urban_warfare",
    Volley => "volley",
    Wolfpack => "wolfpack",
    Zweihander => "zweihander",
}

const WORDS: usize = PromotionId::ALL.len().div_ceil(u64::BITS as usize);

impl PromotionId {
    fn bit(self) -> (usize, u64) {
        let index = self as usize;
        (
            index / u64::BITS as usize,
            1 << (index % u64::BITS as usize),
        )
    }
}

/// Unit promotions, serialized as a lexical array of rule names.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct PromotionSet {
    known: [u64; WORDS],
    // Authored snapshots can include names outside the stock promotion catalog.
    extra: BTreeSet<Key>,
}

impl PromotionSet {
    pub fn contains_id(&self, id: PromotionId) -> bool {
        let (word, mask) = id.bit();
        self.known[word] & mask != 0
    }

    pub fn insert_id(&mut self, id: PromotionId) -> bool {
        let (word, mask) = id.bit();
        let previous = self.known[word];
        self.known[word] |= mask;
        self.known[word] != previous
    }

    pub fn contains(&self, key: &str) -> bool {
        match PromotionId::from_key(key) {
            Some(id) => self.contains_id(id),
            None => self.extra.contains(key),
        }
    }

    pub fn insert(&mut self, key: Key) -> bool {
        match PromotionId::from_key(&key) {
            Some(id) => self.insert_id(id),
            None => self.extra.insert(key),
        }
    }

    pub fn remove(&mut self, key: &str) -> bool {
        match PromotionId::from_key(key) {
            Some(id) => {
                let (word, mask) = id.bit();
                let previous = self.known[word];
                self.known[word] &= !mask;
                self.known[word] != previous
            }
            None => self.extra.remove(key),
        }
    }

    pub fn clear(&mut self) {
        self.known.fill(0);
        self.extra.clear();
    }

    pub fn len(&self) -> usize {
        self.known
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum::<usize>()
            + self.extra.len()
    }

    pub fn is_empty(&self) -> bool {
        self.known.iter().all(|&word| word == 0) && self.extra.is_empty()
    }

    pub fn iter_ids(&self) -> impl Iterator<Item = PromotionId> {
        self.known
            .into_iter()
            .enumerate()
            .flat_map(|(word, mut bits)| {
                std::iter::from_fn(move || {
                    if bits == 0 {
                        return None;
                    }
                    let index = word * u64::BITS as usize + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    Some(PromotionId::ALL[index])
                })
            })
    }

    pub fn iter<'a>(&'a self) -> impl Iterator<Item = &'a str> {
        crate::ids::merge_names(
            self.iter_ids().map(|id| -> &'a str { id.key() }),
            self.extra.iter().map(Key::as_str),
        )
    }
}

impl fmt::Debug for PromotionSet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.iter()).finish()
    }
}

impl From<BTreeSet<Key>> for PromotionSet {
    fn from(keys: BTreeSet<Key>) -> Self {
        keys.into_iter().collect()
    }
}

impl<const N: usize> From<[Key; N]> for PromotionSet {
    fn from(keys: [Key; N]) -> Self {
        keys.into_iter().collect()
    }
}

impl FromIterator<Key> for PromotionSet {
    fn from_iter<T: IntoIterator<Item = Key>>(keys: T) -> Self {
        let mut set = Self::default();
        set.extend(keys);
        set
    }
}

impl Extend<Key> for PromotionSet {
    fn extend<T: IntoIterator<Item = Key>>(&mut self, keys: T) {
        for key in keys {
            self.insert(key);
        }
    }
}

impl Serialize for PromotionSet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.len()))?;
        for key in self.iter() {
            sequence.serialize_element(key)?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for PromotionSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(|keys| keys.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_ids_roundtrip_in_lexical_order() {
        assert!(
            PromotionId::ALL
                .windows(2)
                .all(|pair| pair[0].key() < pair[1].key())
        );
        for &id in PromotionId::ALL {
            assert_eq!(PromotionId::from_key(id.key()), Some(id));
        }
    }

    #[test]
    fn old_unit_snapshot_names_roundtrip_into_one_membership_set() {
        let mut snapshot = serde_json::to_value(crate::model::Unit::default()).unwrap();
        snapshot["promotions"] = serde_json::json!([
            "unknown",
            "zweihander",
            "battlecry",
            "bar",
            "pilgrim_visited",
            "battlecry",
            "martyr"
        ]);
        let mut unit: crate::model::Unit = serde_json::from_value(snapshot).unwrap();
        assert_eq!(unit.promotions.len(), 6);
        assert!(unit.promotions.iter_ids().eq([
            PromotionId::Battlecry,
            PromotionId::Martyr,
            PromotionId::Zweihander,
        ]));
        assert!(unit.promotions.contains_id(PromotionId::Battlecry));
        assert!(!unit.promotions.insert_id(PromotionId::Battlecry));
        assert!(!unit.promotions.insert("battlecry".into()));
        assert!(unit.promotions.contains("pilgrim_visited"));
        assert!(unit.promotions.remove("unknown"));
        assert!(!unit.promotions.remove("unknown"));
        assert_eq!(
            serde_json::to_value(&unit).unwrap()["promotions"],
            serde_json::json!([
                "bar",
                "battlecry",
                "martyr",
                "pilgrim_visited",
                "zweihander"
            ])
        );
        assert!(unit.promotions.remove("zweihander"));
        assert!(!unit.promotions.contains_id(PromotionId::Zweihander));
        unit.promotions.clear();
        assert!(unit.promotions.is_empty());
    }
}
