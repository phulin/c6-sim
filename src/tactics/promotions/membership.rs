use std::{borrow::Cow, fmt};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error, ser::SerializeSeq};

macro_rules! promotion_ids {
    ($($variant:ident => $key:literal),+ $(,)?) => {
        /// A stock unit promotion shared by rules and gameplay state.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[repr(u8)]
        pub enum PromotionId {
            $(#[serde(rename = $key)] $variant),+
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

const PILGRIM_VISITED_KEY: &str = "pilgrim_visited";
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
    // The Pilgrim reward marker shares the saved array and contributes to progression counts.
    pub(crate) pilgrim_visited: bool,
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

    pub fn remove_id(&mut self, id: PromotionId) -> bool {
        let (word, mask) = id.bit();
        let previous = self.known[word];
        self.known[word] &= !mask;
        self.known[word] != previous
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn len(&self) -> usize {
        self.known
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum::<usize>()
            + usize::from(self.pilgrim_visited)
    }

    pub fn is_empty(&self) -> bool {
        self.known.iter().all(|&word| word == 0) && !self.pilgrim_visited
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

    fn snapshot_keys(&self) -> impl Iterator<Item = &'static str> {
        crate::ids::merge_names(
            self.iter_ids().map(PromotionId::key),
            self.pilgrim_visited
                .then_some(PILGRIM_VISITED_KEY)
                .into_iter(),
        )
    }
}

impl fmt::Display for PromotionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.key())
    }
}

impl fmt::Debug for PromotionSet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.snapshot_keys()).finish()
    }
}

impl<const N: usize> From<[PromotionId; N]> for PromotionSet {
    fn from(ids: [PromotionId; N]) -> Self {
        ids.into_iter().collect()
    }
}

impl FromIterator<PromotionId> for PromotionSet {
    fn from_iter<T: IntoIterator<Item = PromotionId>>(ids: T) -> Self {
        let mut set = Self::default();
        set.extend(ids);
        set
    }
}

impl Extend<PromotionId> for PromotionSet {
    fn extend<T: IntoIterator<Item = PromotionId>>(&mut self, ids: T) {
        for id in ids {
            self.insert_id(id);
        }
    }
}

impl Serialize for PromotionSet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.len()))?;
        for key in self.snapshot_keys() {
            sequence.serialize_element(key)?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for PromotionSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut set = Self::default();
        for key in Vec::<Cow<'de, str>>::deserialize(deserializer)? {
            if key == PILGRIM_VISITED_KEY {
                set.pilgrim_visited = true;
            } else {
                let id = PromotionId::from_key(&key)
                    .ok_or_else(|| D::Error::custom(format!("unknown unit promotion `{key}`")))?;
                set.insert_id(id);
            }
        }
        Ok(set)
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
    fn stock_snapshot_preserves_lexical_keys_and_pilgrim_reward_marker() {
        let mut snapshot = serde_json::to_value(crate::model::Unit::default()).unwrap();
        snapshot["promotions"] = serde_json::json!([
            "zweihander",
            "battlecry",
            "pilgrim_visited",
            "battlecry",
            "pilgrim",
            "martyr"
        ]);
        let mut unit: crate::model::Unit = serde_json::from_value(snapshot).unwrap();
        assert_eq!(unit.promotions.len(), 5);
        assert!(unit.promotions.iter_ids().eq([
            PromotionId::Battlecry,
            PromotionId::Martyr,
            PromotionId::Pilgrim,
            PromotionId::Zweihander,
        ]));
        assert!(unit.promotions.contains_id(PromotionId::Battlecry));
        assert!(!unit.promotions.insert_id(PromotionId::Battlecry));
        assert!(unit.promotions.pilgrim_visited);
        assert_eq!(
            serde_json::to_value(&unit).unwrap()["promotions"],
            serde_json::json!([
                "battlecry",
                "martyr",
                "pilgrim",
                "pilgrim_visited",
                "zweihander"
            ])
        );
        assert!(unit.promotions.remove_id(PromotionId::Zweihander));
        assert!(!unit.promotions.contains_id(PromotionId::Zweihander));
        unit.promotions.clear();
        assert!(unit.promotions.is_empty());
    }

    #[test]
    fn commands_keep_stock_promotion_wire_keys() {
        let tactical = crate::tactics::Command::Promote {
            unit: crate::ids::UnitId(7),
            promotion: PromotionId::EliteGuard,
        };
        let tactical_wire = serde_json::json!({"Promote": {"unit": 7, "promotion": "elite_guard"}});
        assert_eq!(serde_json::to_value(&tactical).unwrap(), tactical_wire);
        assert_eq!(
            serde_json::from_value::<crate::tactics::Command>(tactical_wire).unwrap(),
            tactical
        );

        let religious = crate::religion::Command::Promote {
            apostle: crate::ids::UnitId(9),
            promotion: PromotionId::HeathenConversion,
        };
        let religious_wire =
            serde_json::json!({"Promote": {"apostle": 9, "promotion": "heathen_conversion"}});
        assert_eq!(serde_json::to_value(&religious).unwrap(), religious_wire);
        assert_eq!(
            serde_json::from_value::<crate::religion::Command>(religious_wire).unwrap(),
            religious
        );
    }

    #[test]
    fn unknown_promotion_names_are_rejected() {
        let names = serde_json::json!(["authored_ability"]);
        let error = serde_json::from_value::<PromotionSet>(names).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("unknown unit promotion `authored_ability`")
        );
        assert!(
            serde_json::from_value::<PromotionId>(serde_json::json!("pilgrim_visited")).is_err()
        );
    }
}
