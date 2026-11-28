//! Specialist capacity and output at the district plot.
use crate::civilization::infrastructure::same_district_family;
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::{model::District, rules::Ruleset, yields::Yields};

pub(super) fn jobs(rules: &Ruleset, district: &District) -> (u32, Yields) {
    let Some(baseline) = rules
        .districts
        .get(district.kind)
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

/// A saved stock workforce can outlast changes to its Building inventory.
pub(super) fn workforce_capacity_bound(rules: &Ruleset, district: &District) -> u32 {
    if !crate::production::district_completed(district)
        || !rules
            .districts
            .get(district.kind)
            .is_some_and(|d| d.specialist_yields.is_some())
    {
        return 0;
    }
    rules
        .buildings
        .iter()
        .filter(|(key, building)| {
            district.buildings.is_installed(*key)
                || (building.specialist_slots > 0
                    && same_district_family(rules, building.district, district.kind))
        })
        .fold(0_u32, |slots, (_, building)| {
            slots.saturating_add(building.specialist_slots)
        })
}

/// Stock workers receive the yield on their plot from every installed Building.
pub(super) fn stock_worker_yields(rules: &Ruleset, district: &District) -> Yields {
    let Some(baseline) = rules
        .districts
        .get(district.kind)
        .and_then(|d| d.specialist_yields)
    else {
        return Yields::ZERO;
    };
    district
        .buildings
        .installed()
        .filter_map(|key| rules.buildings.get(key))
        .fold(baseline, |yield_total, building| {
            yield_total + building.specialist_yield_bonus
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
        (DistrictKind::Campus, y(0, 0, 0, 200, 0, 0)),
        (DistrictKind::HolySite, y(0, 0, 0, 0, 0, 200)),
        (DistrictKind::TheaterSquare, y(0, 0, 0, 0, 200, 0)),
        (DistrictKind::CommercialHub, y(0, 0, 400, 0, 0, 0)),
        (DistrictKind::Harbor, y(100, 0, 200, 0, 0, 0)),
        (DistrictKind::IndustrialZone, y(0, 200, 0, 0, 0, 0)),
        (DistrictKind::Encampment, y(0, 100, 200, 0, 0, 0)),
    ] {
        rules
            .districts
            .get_mut(key)
            .expect("stock specialist district")
            .specialist_yields = Some(baseline);
    }
    for key in [
        BuildingKind::Library,
        BuildingKind::University,
        BuildingKind::ResearchLab,
        BuildingKind::Shrine,
        BuildingKind::Temple,
        BuildingKind::Barracks,
        BuildingKind::Stable,
        BuildingKind::Armory,
        BuildingKind::MilitaryAcademy,
        BuildingKind::Market,
        BuildingKind::Bank,
        BuildingKind::StockExchange,
        BuildingKind::Lighthouse,
        BuildingKind::Shipyard,
        BuildingKind::Seaport,
        BuildingKind::Workshop,
        BuildingKind::Factory,
        BuildingKind::CoalPowerPlant,
        BuildingKind::OilPowerPlant,
        BuildingKind::NuclearPowerPlant,
        BuildingKind::Amphitheater,
        BuildingKind::ArtMuseum,
        BuildingKind::ArchaeologicalMuseum,
        BuildingKind::BroadcastCenter,
    ] {
        rules
            .buildings
            .get_mut(key)
            .expect("stock specialist building")
            .specialist_slots = 1;
    }
    for (key, bonus) in [
        (BuildingKind::ResearchLab, y(0, 0, 0, 100, 0, 0)),
        (BuildingKind::StockExchange, y(0, 0, 200, 0, 0, 0)),
        (BuildingKind::MilitaryAcademy, y(0, 100, 0, 0, 0, 0)),
        (BuildingKind::Seaport, y(100, 0, 0, 0, 0, 0)),
        (BuildingKind::BroadcastCenter, y(0, 0, 0, 0, 100, 0)),
        (BuildingKind::CoalPowerPlant, y(0, 100, 0, 0, 0, 0)),
        (BuildingKind::OilPowerPlant, y(0, 100, 0, 0, 0, 0)),
        (BuildingKind::NuclearPowerPlant, y(0, 100, 0, 0, 0, 0)),
    ] {
        rules
            .buildings
            .get_mut(key)
            .expect("stock specialist bonus")
            .specialist_yield_bonus = bonus;
    }
    for key in [
        BuildingKind::Gurdwara,
        BuildingKind::MeetingHouse,
        BuildingKind::Mosque,
        BuildingKind::Pagoda,
        BuildingKind::Synagogue,
        BuildingKind::Wat,
        BuildingKind::Stupa,
        BuildingKind::Cathedral,
        BuildingKind::DarEMehr,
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
        .buildings
        .iter()
        .filter_map(|(key, unique)| unique.replaces.map(|base| (key, base)))
        .collect();
    let districts: Vec<_> = rules
        .unique_districts
        .iter()
        .filter_map(|(kind, unique)| unique.replaces.map(|base| (kind, base)))
        .collect();
    for (kind, base) in districts {
        if let Some(baseline) = rules.districts.get(base).map(|d| d.specialist_yields)
            && let Some(district) = rules.districts.get_mut(kind)
        {
            district.specialist_yields = baseline;
        }
    }
    for (key, base) in replacements {
        if let Some((slots, bonus)) = rules
            .buildings
            .get(base)
            .map(|b| (b.specialist_slots, b.specialist_yield_bonus))
            && let Some(building) = rules.buildings.get_mut(key)
        {
            building.specialist_slots = slots;
            building.specialist_yield_bonus = bonus;
        }
    }
}
