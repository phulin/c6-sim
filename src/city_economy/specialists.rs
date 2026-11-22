//! Specialist capabilities from the district and its operating buildings.
use crate::{model::District, rules::Ruleset, yields::Yields};

pub(super) fn jobs(rules: &Ruleset, district: &District) -> (u32, Yields) {
    let Some(baseline) = rules
        .districts
        .get(district.kind.as_str())
        .and_then(|d| d.specialist_yields)
    else {
        return (0, Yields::ZERO);
    };
    district
        .operating_buildings()
        .filter_map(|key| rules.buildings.get(key))
        .fold((0_u32, baseline), |(slots, yields), building| {
            (
                slots.saturating_add(building.specialist_slots),
                yields + building.specialist_yield_bonus,
            )
        })
}

/// Install stock capabilities once, after unique replacements exist.
pub(crate) fn install(rules: &mut Ruleset) {
    let y = |food, production, gold, science, culture, faith| Yields {
        food,
        production,
        gold,
        science,
        culture,
        faith,
    };
    for (key, baseline) in [
        ("campus", y(0, 0, 0, 200, 0, 0)),
        ("holy_site", y(0, 0, 0, 0, 0, 200)),
        ("theater_square", y(0, 0, 0, 0, 200, 0)),
        ("commercial_hub", y(0, 0, 400, 0, 0, 0)),
        ("harbor", y(100, 0, 200, 0, 0, 0)),
        ("industrial_zone", y(0, 200, 0, 0, 0, 0)),
        ("encampment", y(0, 100, 200, 0, 0, 0)),
    ] {
        rules
            .districts
            .get_mut(key)
            .expect("stock specialist district")
            .specialist_yields = Some(baseline);
    }
    for key in [
        "library",
        "university",
        "research_lab",
        "shrine",
        "temple",
        "barracks",
        "stable",
        "armory",
        "military_academy",
        "market",
        "bank",
        "stock_exchange",
        "lighthouse",
        "shipyard",
        "seaport",
        "workshop",
        "factory",
        "coal_power_plant",
        "oil_power_plant",
        "nuclear_power_plant",
        "amphitheater",
        "art_museum",
        "archaeological_museum",
        "broadcast_center",
    ] {
        rules
            .buildings
            .get_mut(key)
            .expect("stock specialist building")
            .specialist_slots = 1;
    }
    for (key, bonus) in [
        ("research_lab", y(0, 0, 0, 100, 0, 0)),
        ("stock_exchange", y(0, 0, 200, 0, 0, 0)),
        ("military_academy", y(0, 100, 0, 0, 0, 0)),
        ("seaport", y(100, 0, 0, 0, 0, 0)),
        ("broadcast_center", y(0, 0, 0, 0, 100, 0)),
        ("coal_power_plant", y(0, 100, 0, 0, 0, 0)),
        ("oil_power_plant", y(0, 100, 0, 0, 0, 0)),
        ("nuclear_power_plant", y(0, 100, 0, 0, 0, 0)),
    ] {
        rules
            .buildings
            .get_mut(key)
            .expect("stock specialist bonus")
            .specialist_yield_bonus = bonus;
    }
    for key in [
        "gurdwara",
        "meeting_house",
        "mosque",
        "pagoda",
        "synagogue",
        "wat",
        "stupa",
        "cathedral",
        "dar_e_mehr",
    ] {
        let building = rules
            .buildings
            .get_mut(key)
            .expect("stock worship building");
        building.specialist_slots = 1;
        building.specialist_yield_bonus = y(0, 0, 0, 0, 0, 100);
    }
    // Copy the replaced tier's capabilities once. This is installation metadata,
    // never a runtime fallback or an additive second application of a bonus.
    let replacements: Vec<_> = rules
        .unique_content
        .iter()
        .filter_map(|(key, unique)| {
            unique
                .replaces
                .as_ref()
                .map(|base| (key.clone(), base.clone()))
        })
        .collect();
    for (key, base) in replacements {
        if let Some(baseline) = rules.districts.get(&base).map(|d| d.specialist_yields)
            && let Some(district) = rules.districts.get_mut(&key)
        {
            district.specialist_yields = baseline;
        }
        if let Some((slots, bonus)) = rules
            .buildings
            .get(&base)
            .map(|b| (b.specialist_slots, b.specialist_yield_bonus))
            && let Some(building) = rules.buildings.get_mut(&key)
        {
            building.specialist_slots = slots;
            building.specialist_yield_bonus = bonus;
        }
    }
}
