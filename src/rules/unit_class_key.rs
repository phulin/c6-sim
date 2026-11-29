use super::UnitClass;
use serde::{Deserialize, Deserializer, Serializer};

// Congress ties outside the opening roster use alphabetical save keys.
const BY_KEY: [UnitClass; 17] = [
    UnitClass::AirBomber,
    UnitClass::AirFighter,
    UnitClass::AntiCavalry,
    UnitClass::Civilian,
    UnitClass::GiantDeathRobot,
    UnitClass::HeavyCavalry,
    UnitClass::LightCavalry,
    UnitClass::Melee,
    UnitClass::NavalCarrier,
    UnitClass::NavalMelee,
    UnitClass::NavalRaider,
    UnitClass::NavalRanged,
    UnitClass::Ranged,
    UnitClass::Recon,
    UnitClass::Religious,
    UnitClass::Siege,
    UnitClass::Support,
];

pub(crate) fn order(class: UnitClass) -> usize {
    BY_KEY
        .iter()
        .position(|&candidate| candidate == class)
        .unwrap()
}

pub(crate) fn key(class: UnitClass) -> &'static str {
    match class {
        UnitClass::Melee => "melee",
        UnitClass::Ranged => "ranged",
        UnitClass::AntiCavalry => "anti_cavalry",
        UnitClass::LightCavalry => "light_cavalry",
        UnitClass::HeavyCavalry => "heavy_cavalry",
        UnitClass::Siege => "siege",
        UnitClass::Recon => "recon",
        UnitClass::NavalMelee => "naval_melee",
        UnitClass::NavalRanged => "naval_ranged",
        UnitClass::NavalRaider => "naval_raider",
        UnitClass::NavalCarrier => "naval_carrier",
        UnitClass::GiantDeathRobot => "giant_death_robot",
        UnitClass::AirFighter => "air_fighter",
        UnitClass::AirBomber => "air_bomber",
        UnitClass::Civilian => "civilian",
        UnitClass::Religious => "religious",
        UnitClass::Support => "support",
    }
}

pub(crate) fn parse(saved: &str) -> Option<UnitClass> {
    BY_KEY.into_iter().find(|&class| key(class) == saved)
}

pub(crate) fn serialize<S: Serializer>(
    class: &UnitClass,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(key(*class))
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<UnitClass, D::Error> {
    let saved = String::deserialize(deserializer)?;
    parse(&saved).ok_or_else(|| serde::de::Error::custom(format!("unknown unit class: {saved}")))
}
