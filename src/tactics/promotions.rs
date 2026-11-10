//! Ordinary military promotion trees. Prerequisites are alternatives, not cumulative requirements.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromotionDef {
    pub key: &'static str,
    pub class: UnitClass,
    pub prerequisites: &'static [&'static str],
}
pub const PROMOTIONS: &[PromotionDef] = &[
    PromotionDef {
        key: "battlecry",
        class: UnitClass::Melee,
        prerequisites: &[],
    },
    PromotionDef {
        key: "tortoise",
        class: UnitClass::Melee,
        prerequisites: &[],
    },
    PromotionDef {
        key: "commando",
        class: UnitClass::Melee,
        prerequisites: &["battlecry", "amphibious"],
    },
    PromotionDef {
        key: "amphibious",
        class: UnitClass::Melee,
        prerequisites: &["tortoise", "commando"],
    },
    PromotionDef {
        key: "zweihander",
        class: UnitClass::Melee,
        prerequisites: &["commando", "amphibious"],
    },
    PromotionDef {
        key: "urban_warfare",
        class: UnitClass::Melee,
        prerequisites: &["commando", "amphibious"],
    },
    PromotionDef {
        key: "elite_guard",
        class: UnitClass::Melee,
        prerequisites: &["zweihander", "urban_warfare"],
    },
    PromotionDef {
        key: "volley",
        class: UnitClass::Ranged,
        prerequisites: &[],
    },
    PromotionDef {
        key: "garrison",
        class: UnitClass::Ranged,
        prerequisites: &[],
    },
    PromotionDef {
        key: "arrow_storm",
        class: UnitClass::Ranged,
        prerequisites: &["volley"],
    },
    PromotionDef {
        key: "incendiaries",
        class: UnitClass::Ranged,
        prerequisites: &["garrison"],
    },
    PromotionDef {
        key: "suppression",
        class: UnitClass::Ranged,
        prerequisites: &["arrow_storm", "incendiaries"],
    },
    PromotionDef {
        key: "emplacement",
        class: UnitClass::Ranged,
        prerequisites: &["arrow_storm", "incendiaries"],
    },
    PromotionDef {
        key: "expert_marksman",
        class: UnitClass::Ranged,
        prerequisites: &["suppression", "emplacement"],
    },
    PromotionDef {
        key: "echelon",
        class: UnitClass::AntiCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        key: "thrust",
        class: UnitClass::AntiCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        key: "square",
        class: UnitClass::AntiCavalry,
        prerequisites: &["echelon"],
    },
    PromotionDef {
        key: "schiltron",
        class: UnitClass::AntiCavalry,
        prerequisites: &["thrust"],
    },
    PromotionDef {
        key: "redeploy",
        class: UnitClass::AntiCavalry,
        prerequisites: &["square", "schiltron"],
    },
    PromotionDef {
        key: "choke_points",
        class: UnitClass::AntiCavalry,
        prerequisites: &["square", "schiltron"],
    },
    PromotionDef {
        key: "hold_the_line",
        class: UnitClass::AntiCavalry,
        prerequisites: &["redeploy", "choke_points"],
    },
    PromotionDef {
        key: "caparison",
        class: UnitClass::LightCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        key: "coursers",
        class: UnitClass::LightCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        key: "depredation",
        class: UnitClass::LightCavalry,
        prerequisites: &["caparison"],
    },
    PromotionDef {
        key: "double_envelopment",
        class: UnitClass::LightCavalry,
        prerequisites: &["coursers"],
    },
    PromotionDef {
        key: "spiking_the_guns",
        class: UnitClass::LightCavalry,
        prerequisites: &["depredation", "double_envelopment"],
    },
    PromotionDef {
        key: "pursuit",
        class: UnitClass::LightCavalry,
        prerequisites: &["depredation", "double_envelopment"],
    },
    PromotionDef {
        key: "escort_mobility",
        class: UnitClass::LightCavalry,
        prerequisites: &["spiking_the_guns", "pursuit"],
    },
    PromotionDef {
        key: "charge",
        class: UnitClass::HeavyCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        key: "barding",
        class: UnitClass::HeavyCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        key: "marauding",
        class: UnitClass::HeavyCavalry,
        prerequisites: &["charge", "rout"],
    },
    PromotionDef {
        key: "rout",
        class: UnitClass::HeavyCavalry,
        prerequisites: &["barding", "marauding"],
    },
    PromotionDef {
        key: "armor_piercing",
        class: UnitClass::HeavyCavalry,
        prerequisites: &["marauding", "rout"],
    },
    PromotionDef {
        key: "reactive_armor",
        class: UnitClass::HeavyCavalry,
        prerequisites: &["rout"],
    },
    PromotionDef {
        key: "breakthrough",
        class: UnitClass::HeavyCavalry,
        prerequisites: &["armor_piercing", "reactive_armor"],
    },
    PromotionDef {
        key: "grape_shot",
        class: UnitClass::Siege,
        prerequisites: &[],
    },
    PromotionDef {
        key: "crew_weapons",
        class: UnitClass::Siege,
        prerequisites: &[],
    },
    PromotionDef {
        key: "shrapnel",
        class: UnitClass::Siege,
        prerequisites: &["grape_shot"],
    },
    PromotionDef {
        key: "shells",
        class: UnitClass::Siege,
        prerequisites: &["crew_weapons"],
    },
    PromotionDef {
        key: "advanced_rangefinding",
        class: UnitClass::Siege,
        prerequisites: &["shrapnel", "shells"],
    },
    PromotionDef {
        key: "expert_crew",
        class: UnitClass::Siege,
        prerequisites: &["shrapnel", "shells"],
    },
    PromotionDef {
        key: "forward_observers",
        class: UnitClass::Siege,
        prerequisites: &["advanced_rangefinding", "expert_crew"],
    },
    PromotionDef {
        key: "ranger",
        class: UnitClass::Recon,
        prerequisites: &[],
    },
    PromotionDef {
        key: "alpine",
        class: UnitClass::Recon,
        prerequisites: &[],
    },
    PromotionDef {
        key: "sentry",
        class: UnitClass::Recon,
        prerequisites: &["ranger", "alpine"],
    },
    PromotionDef {
        key: "guerrilla",
        class: UnitClass::Recon,
        prerequisites: &["ranger", "alpine"],
    },
    PromotionDef {
        key: "spyglass",
        class: UnitClass::Recon,
        prerequisites: &["sentry"],
    },
    PromotionDef {
        key: "ambush",
        class: UnitClass::Recon,
        prerequisites: &["guerrilla"],
    },
    PromotionDef {
        key: "camouflage",
        class: UnitClass::Recon,
        prerequisites: &["spyglass", "ambush"],
    },
    PromotionDef {
        key: "helmsman",
        class: UnitClass::NavalMelee,
        prerequisites: &[],
    },
    PromotionDef {
        key: "embolon",
        class: UnitClass::NavalMelee,
        prerequisites: &[],
    },
    PromotionDef {
        key: "rutter",
        class: UnitClass::NavalMelee,
        prerequisites: &["helmsman"],
    },
    PromotionDef {
        key: "reinforced_hull",
        class: UnitClass::NavalMelee,
        prerequisites: &["embolon"],
    },
    PromotionDef {
        key: "convoy",
        class: UnitClass::NavalMelee,
        prerequisites: &["rutter", "reinforced_hull"],
    },
    PromotionDef {
        key: "auxiliary_ships",
        class: UnitClass::NavalMelee,
        prerequisites: &["rutter", "reinforced_hull"],
    },
    PromotionDef {
        key: "creeping_attack",
        class: UnitClass::NavalMelee,
        prerequisites: &["convoy", "auxiliary_ships"],
    },
    PromotionDef {
        key: "line_of_battle",
        class: UnitClass::NavalRanged,
        prerequisites: &[],
    },
    PromotionDef {
        key: "bombardment",
        class: UnitClass::NavalRanged,
        prerequisites: &[],
    },
    PromotionDef {
        key: "preparatory_fire",
        class: UnitClass::NavalRanged,
        prerequisites: &["line_of_battle"],
    },
    PromotionDef {
        key: "rolling_barrage",
        class: UnitClass::NavalRanged,
        prerequisites: &["bombardment"],
    },
    PromotionDef {
        key: "supply_fleet",
        class: UnitClass::NavalRanged,
        prerequisites: &["preparatory_fire", "rolling_barrage"],
    },
    PromotionDef {
        key: "proximity_fuses",
        class: UnitClass::NavalRanged,
        prerequisites: &["preparatory_fire", "rolling_barrage"],
    },
    PromotionDef {
        key: "coincidence_rangefinding",
        class: UnitClass::NavalRanged,
        prerequisites: &["supply_fleet", "proximity_fuses"],
    },
    PromotionDef {
        key: "loot",
        class: UnitClass::NavalRaider,
        prerequisites: &[],
    },
    PromotionDef {
        key: "boarding",
        class: UnitClass::NavalRaider,
        prerequisites: &[],
    },
    PromotionDef {
        key: "swift_keel",
        class: UnitClass::NavalRaider,
        prerequisites: &["loot", "homing_torpedoes"],
    },
    PromotionDef {
        key: "homing_torpedoes",
        class: UnitClass::NavalRaider,
        prerequisites: &["boarding", "swift_keel"],
    },
    PromotionDef {
        key: "observation",
        class: UnitClass::NavalRaider,
        prerequisites: &["swift_keel"],
    },
    PromotionDef {
        key: "silent_running",
        class: UnitClass::NavalRaider,
        prerequisites: &["homing_torpedoes"],
    },
    PromotionDef {
        key: "wolfpack",
        class: UnitClass::NavalRaider,
        prerequisites: &["observation", "silent_running"],
    },
    PromotionDef {
        key: "flight_deck",
        class: UnitClass::NavalCarrier,
        prerequisites: &[],
    },
    PromotionDef {
        key: "scout_planes",
        class: UnitClass::NavalCarrier,
        prerequisites: &[],
    },
    PromotionDef {
        key: "hangar_deck",
        class: UnitClass::NavalCarrier,
        prerequisites: &["flight_deck", "advanced_engines"],
    },
    PromotionDef {
        key: "advanced_engines",
        class: UnitClass::NavalCarrier,
        prerequisites: &["scout_planes", "hangar_deck"],
    },
    PromotionDef {
        key: "folding_wings",
        class: UnitClass::NavalCarrier,
        prerequisites: &["hangar_deck", "deck_crews"],
    },
    PromotionDef {
        key: "deck_crews",
        class: UnitClass::NavalCarrier,
        prerequisites: &["advanced_engines", "folding_wings"],
    },
    PromotionDef {
        key: "supercarrier",
        class: UnitClass::NavalCarrier,
        prerequisites: &["folding_wings", "deck_crews"],
    },
    PromotionDef {
        key: "dogfighting",
        class: UnitClass::AirFighter,
        prerequisites: &[],
    },
    PromotionDef {
        key: "cockpit_armor",
        class: UnitClass::AirFighter,
        prerequisites: &[],
    },
    PromotionDef {
        key: "interceptor",
        class: UnitClass::AirFighter,
        prerequisites: &["dogfighting"],
    },
    PromotionDef {
        key: "strafe",
        class: UnitClass::AirFighter,
        prerequisites: &["cockpit_armor"],
    },
    PromotionDef {
        key: "ground_crews",
        class: UnitClass::AirFighter,
        prerequisites: &["interceptor"],
    },
    PromotionDef {
        key: "tank_buster",
        class: UnitClass::AirFighter,
        prerequisites: &["strafe"],
    },
    PromotionDef {
        key: "drop_tanks",
        class: UnitClass::AirFighter,
        prerequisites: &["ground_crews", "tank_buster"],
    },
    PromotionDef {
        key: "box_formation",
        class: UnitClass::AirBomber,
        prerequisites: &[],
    },
    PromotionDef {
        key: "evasive_maneuvers",
        class: UnitClass::AirBomber,
        prerequisites: &[],
    },
    PromotionDef {
        key: "torpedo_bomber",
        class: UnitClass::AirBomber,
        prerequisites: &["box_formation", "evasive_maneuvers"],
    },
    PromotionDef {
        key: "close_air_support",
        class: UnitClass::AirBomber,
        prerequisites: &["box_formation", "evasive_maneuvers"],
    },
    PromotionDef {
        key: "tactical_maintenance",
        class: UnitClass::AirBomber,
        prerequisites: &["torpedo_bomber"],
    },
    PromotionDef {
        key: "long_range",
        class: UnitClass::AirBomber,
        prerequisites: &["close_air_support"],
    },
    PromotionDef {
        key: "superfortress",
        class: UnitClass::AirBomber,
        prerequisites: &["tactical_maintenance", "long_range"],
    },
];
pub const MONK_PROMOTIONS: &[(&str, &[&str])] = &[
    ("shadow_strike", &[]),
    ("twilight_veil", &[]),
    ("exploding_palms", &["shadow_strike", "twilight_veil"]),
    ("disciples", &["shadow_strike", "twilight_veil"]),
    ("sweeping_wind", &["exploding_palms", "disciples"]),
    ("dancing_crane", &["exploding_palms", "disciples"]),
    ("cobra_strike", &["sweeping_wind", "dancing_crane"]),
];
pub const NIHANG_PROMOTIONS: &[(&str, &[&str])] = &[
    ("tegh", &[]),
    ("trehsool_mukh", &[]),
    ("jangi_mojeh", &["tegh", "sanjo"]),
    ("sanjo", &["trehsool_mukh", "jangi_mojeh"]),
    ("jangi_kara", &["jangi_mojeh", "sanjo"]),
];
pub fn promotion_choices(rules: &Ruleset, u: &Unit) -> Vec<&'static str> {
    let special = match u.kind.as_str() {
        "warrior_monk" => Some(MONK_PROMOTIONS),
        "nihang" => Some(NIHANG_PROMOTIONS),
        _ => None,
    };
    if let Some(entries) = special {
        return entries
            .iter()
            .filter(|(k, req)| {
                !u.promotions.contains(*k)
                    && (req.is_empty() || req.iter().any(|k| u.promotions.contains(*k)))
            })
            .map(|(k, _)| *k)
            .collect();
    }
    let Some(d) = rules.units.get(&u.kind) else {
        return vec![];
    };
    PROMOTIONS
        .iter()
        .filter(|p| {
            p.class == d.class
                && !u.promotions.contains(p.key)
                && (p.prerequisites.is_empty()
                    || p.prerequisites.iter().any(|k| u.promotions.contains(*k)))
        })
        .map(|p| p.key)
        .collect()
}
