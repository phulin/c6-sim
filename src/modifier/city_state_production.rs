use super::{
    Condition, Effect, ItemProductionSelector, Modifier, Target,
    recipient::{OrderProductionRate, ProductionOrderModifier, ProductionOrderSelector},
};
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::UnitKind;
use crate::{
    diplomacy::CityStateCategory,
    model::{Player, PlayerKind, Production},
    production_rules::{
        ProductionFactKind, ProductionRuleSource, ProductionScope, UnitProductionRule, UnitSelector,
    },
    rules::Ruleset,
};
use std::sync::LazyLock;

#[cfg(test)]
mod tests;

pub(crate) struct CityStateProduction {
    pub(crate) city: Modifier,
    pub(crate) units: [UnitProductionRule; 2],
    items: [ProductionOrderModifier; 2],
    favored_districts: [(CityStateCategory, ProductionOrderModifier); 6],
}

// Ordinary stock City-States share a default leader. The stock snapshot stores
// its ownership as PlayerKind::CityState.
static DEFAULT_LEADER: LazyLock<CityStateProduction> = LazyLock::new(|| {
    let unit = |id: &str, selector, requires| UnitProductionRule {
        id: id.into(),
        source: ProductionRuleSource::CityStateLeader,
        scope: ProductionScope::Empire,
        selector,
        percent: 200,
        requires,
        scale: None,
    };
    let district = |key: DistrictKind| ProductionOrderModifier {
        conditions: Vec::new(),
        selector: ProductionOrderSelector::Items(ItemProductionSelector::ExactDistricts(vec![key])),
        rate: OrderProductionRate(500),
    };
    use CityStateCategory::*;
    CityStateProduction {
        city: Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::ProductionPercent(-50),
        },
        units: [
            unit(
                "city_state:builder",
                UnitSelector::Key(UnitKind::Builder),
                None,
            ),
            unit(
                "city_state:military",
                UnitSelector::NonCivilianFormation,
                Some(ProductionFactKind::FewerThanTenCombatUnits),
            ),
        ],
        items: [
            district(DistrictKind::Harbor),
            ProductionOrderModifier {
                conditions: Vec::new(),
                selector: ProductionOrderSelector::Items(ItemProductionSelector::ExactBuildings(
                    [
                        BuildingKind::AncientWalls,
                        BuildingKind::MedievalWalls,
                        BuildingKind::RenaissanceWalls,
                    ]
                    .to_vec(),
                )),
                rate: OrderProductionRate(200),
            },
        ],
        favored_districts: [
            (Scientific, district(DistrictKind::Campus)),
            (Cultural, district(DistrictKind::TheaterSquare)),
            (Religious, district(DistrictKind::HolySite)),
            (Militaristic, district(DistrictKind::Encampment)),
            (Industrial, district(DistrictKind::IndustrialZone)),
            (Trade, district(DistrictKind::CommercialHub)),
        ],
    }
});

pub(crate) fn profile(_rules: &Ruleset, player: &Player) -> Option<&'static CityStateProduction> {
    (player.kind == PlayerKind::CityState).then(|| &*DEFAULT_LEADER)
}

impl CityStateProduction {
    pub(crate) fn item_percents<'a>(
        &'a self,
        rules: &'a Ruleset,
        category: Option<CityStateCategory>,
        item: &'a Production,
    ) -> impl Iterator<Item = i32> + 'a {
        self.items
            .iter()
            .chain(
                self.favored_districts
                    .iter()
                    .filter_map(move |(kind, district)| {
                        (Some(*kind) == category).then_some(district)
                    }),
            )
            .filter(move |modifier| modifier.selector.matches(rules, item))
            .map(|modifier| modifier.rate.0)
    }
}
