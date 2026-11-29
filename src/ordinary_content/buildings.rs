//! Ordinary building abilities, separate from their base and powered yields.
use super::*;
use crate::model::BuildingKind;
#[cfg(test)]
use crate::model::CivilizationKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::modifier::{
    Condition, LandTraining, Operation, PlotBuildingEffect, Recipient, RecipientCondition,
    RecipientFacts, RecipientKind, Rule, Value, city_building_modifiers_without_power,
    plot_building_effects, regional_building_amenities,
};
use crate::research::membership::TechnologyId;
use std::{
    cell::{LazyCell, OnceCell},
    collections::BTreeMap,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum BuildingEffect {
    /// Strongest operating source per city; ordinary Market/Lighthouse slots do not stack.
    CityTradeCapacity(u32),
    /// Compatibility with existing custom building definitions.
    MaximumLoyaltyCulture(i32),
    Loyalty(i32),
    FarmBonusResourceFood(i32),
    FreshwaterPlotFood(i32),
    CoastFood(i32),
    CoastalCityHousing(i32),
    HarborAdjacencyProduction,
    UnimprovedCoastProduction(i32),
    CoastGold(i32),
    RainforestMarshScience(i32),
    CoastalResourceReefScience(i32),
    CoastalResourceProduction(i32),
    /// Compatibility with existing custom building definitions.
    RegionalAmenities {
        radius: u32,
        amount: i32,
    },
    TourismPopulation {
        population: u32,
        amount: i32,
    },
    CoastalWonderTourism(i32),
    /// Tile yields apply to passable ordinary features and passable natural-wonder tiles.
    PassableFeatureYields(Yields),
    /// Per owned feature/natural-wonder tile, including impassable and unworked tiles.
    FeatureTourismAfterFlight(i32),
    ResourceStockpileCapacity(i32),
    SciencePerCoastLakePair(i32),
    StrategicAccumulationPerLocalType(i32),
    AmenitiesPerLocalLuxuryType(i32),
    OriginTradeYields {
        scope: TradeScope,
        yields: Yields,
    },
    RiverRequired,
    OnePerCity,
}

impl BuildingEffect {
    pub(crate) fn is_ordinary_plot_yield(self) -> bool {
        matches!(
            self,
            FarmBonusResourceFood(_)
                | FreshwaterPlotFood(_)
                | CoastFood(_)
                | UnimprovedCoastProduction(_)
                | CoastGold(_)
                | RainforestMarshScience(_)
                | CoastalResourceReefScience(_)
                | CoastalResourceProduction(_)
        )
    }
}

#[derive(Clone, Copy, Debug)]
struct BuildingAbility {
    pub key: BuildingKind,
    pub effects: &'static [BuildingEffect],
}
use BuildingEffect::*;
const BUILDING_ABILITIES: &[BuildingAbility] = &[
    BuildingAbility {
        key: BuildingKind::Monument,
        effects: &[Loyalty(1)],
    },
    BuildingAbility {
        key: BuildingKind::WaterMill,
        effects: &[RiverRequired],
    },
    BuildingAbility {
        key: BuildingKind::Market,
        effects: &[CityTradeCapacity(1)],
    },
    BuildingAbility {
        key: BuildingKind::Lighthouse,
        effects: &[CoastalCityHousing(2), CityTradeCapacity(1)],
    },
    BuildingAbility {
        key: BuildingKind::Shipyard,
        effects: &[HarborAdjacencyProduction],
    },
    BuildingAbility {
        key: BuildingKind::StaveChurch,
        effects: &[CoastalResourceProduction(100)],
    },
    BuildingAbility {
        key: BuildingKind::Aquarium,
        effects: &[CoastalResourceReefScience(100)],
    },
    BuildingAbility {
        key: BuildingKind::Stadium,
        effects: &[
            TourismPopulation {
                population: 10,
                amount: 200,
            },
            TourismPopulation {
                population: 20,
                amount: 300,
            },
        ],
    },
    BuildingAbility {
        key: BuildingKind::AquaticCenter,
        effects: &[CoastalWonderTourism(200)],
    },
    BuildingAbility {
        key: BuildingKind::Barracks,
        effects: &[ResourceStockpileCapacity(10)],
    },
    BuildingAbility {
        key: BuildingKind::Stable,
        effects: &[ResourceStockpileCapacity(10)],
    },
    BuildingAbility {
        key: BuildingKind::Armory,
        effects: &[ResourceStockpileCapacity(10)],
    },
    BuildingAbility {
        key: BuildingKind::MilitaryAcademy,
        effects: &[ResourceStockpileCapacity(10)],
    },
    BuildingAbility {
        key: BuildingKind::FoodMarket,
        effects: &[OnePerCity],
    },
    BuildingAbility {
        key: BuildingKind::ShoppingMall,
        effects: &[OnePerCity],
    },
];
pub(crate) const POWERED_AMENITY_BUILDINGS: [(BuildingKind, Option<u32>, i32); 3] = [
    (BuildingKind::ShoppingMall, None, 1),
    (BuildingKind::Stadium, Some(6), 2),
    (BuildingKind::AquaticCenter, Some(9), 2),
];

/// Populate stock declarations once, after all replacement definitions exist.
pub(crate) fn install_building_effects(rules: &mut Ruleset) {
    for ability in BUILDING_ABILITIES {
        if let Some(def) = rules.buildings.get_mut(ability.key) {
            for &effect in ability.effects {
                if !def.effects.contains(&effect) {
                    def.effects.push(effect);
                }
            }
        }
    }
    if let Some(def) = rules.buildings.get_mut(BuildingKind::Monument) {
        let rule = Rule {
            recipient: RecipientKind::City,
            conditions: vec![RecipientCondition::LoyaltyAtLeast(100)],
            operations: vec![Operation::Add(Value::Culture(100))],
        };
        if !def.modifier_rules.contains(&rule) {
            def.modifier_rules.push(rule);
        }
    }
    for (key, radius) in [
        (BuildingKind::Zoo, 6),
        (BuildingKind::Stadium, 6),
        (BuildingKind::Aquarium, 9),
        (BuildingKind::AquaticCenter, 9),
    ] {
        if let Some(def) = rules.buildings.get_mut(key) {
            let rule = Rule::regional_building_amenities(radius, 1);
            if !def.modifier_rules.contains(&rule) {
                def.modifier_rules.push(rule);
            }
        }
    }
    for (key, radius, amount) in POWERED_AMENITY_BUILDINGS {
        if let Some(definition) = rules.buildings.get_mut(key) {
            let rule = Rule::powered_building_amenities(radius, amount);
            if !definition.modifier_rules.contains(&rule) {
                definition.modifier_rules.push(rule);
            }
        }
    }
    for (key, load, bonus) in [
        (BuildingKind::ResearchLab, 3, Some(Value::Science(500))),
        (BuildingKind::BroadcastCenter, 3, Some(Value::Culture(400))),
        (BuildingKind::FilmStudio, 3, Some(Value::Culture(400))),
        (BuildingKind::StockExchange, 3, Some(Value::Gold(700))),
        (BuildingKind::FoodMarket, 1, Some(Value::Food(200))),
        (BuildingKind::ShoppingMall, 1, Some(Value::Gold(200))),
        (BuildingKind::Airport, 1, Some(Value::Production(200))),
        (BuildingKind::Factory, 2, Some(Value::Production(300))),
        (
            BuildingKind::ElectronicsFactory,
            2,
            Some(Value::Production(500)),
        ),
        (BuildingKind::Stadium, 2, None),
        (BuildingKind::AquaticCenter, 2, None),
    ] {
        if let Some(definition) = rules.buildings.get_mut(key) {
            definition.power_load = Some(load);
            if let Some(bonus) = bonus {
                let rule = Rule {
                    recipient: RecipientKind::City,
                    conditions: vec![
                        RecipientCondition::SameOwner,
                        RecipientCondition::SameCity,
                        RecipientCondition::SourceCityPowered,
                    ],
                    operations: vec![Operation::Add(bonus)],
                };
                if !definition.modifier_rules.contains(&rule) {
                    definition.modifier_rules.push(rule);
                }
            }
        }
    }
    let plot_yield = |conditions, value| Rule {
        recipient: RecipientKind::PlotInCityContext,
        conditions,
        operations: vec![Operation::Add(value)],
    };
    let coast = RecipientCondition::Fact(Condition::Terrain(Terrain::Coast));
    let water_mill_farm_bonus = plot_yield(
        vec![
            RecipientCondition::OperatingImprovement(ImprovementKind::Farm),
            RecipientCondition::ResourceClass(ResourceClass::Bonus),
        ],
        Value::Food(100),
    );
    for (key, rule) in [
        (BuildingKind::WaterMill, water_mill_farm_bonus.clone()),
        (
            BuildingKind::Palgum,
            plot_yield(vec![RecipientCondition::Freshwater], Value::Food(100)),
        ),
        (
            BuildingKind::Lighthouse,
            plot_yield(vec![coast.clone()], Value::Food(100)),
        ),
        (
            BuildingKind::Shipyard,
            plot_yield(
                vec![coast.clone(), RecipientCondition::NoImprovement],
                Value::Production(100),
            ),
        ),
        (
            BuildingKind::Seaport,
            plot_yield(vec![coast], Value::Gold(200)),
        ),
        (
            BuildingKind::Zoo,
            plot_yield(
                vec![RecipientCondition::HasFeature(Feature::Rainforest)],
                Value::Science(100),
            ),
        ),
        (
            BuildingKind::Zoo,
            plot_yield(
                vec![RecipientCondition::HasFeature(Feature::Marsh)],
                Value::Science(100),
            ),
        ),
    ] {
        if let Some(def) = rules.buildings.get_mut(key)
            && !def.modifier_rules.contains(&rule)
        {
            def.modifier_rules.push(rule);
        }
    }
    let mut install_training = |key: BuildingKind, mut conditions: Vec<_>, percent| {
        conditions.insert(0, RecipientCondition::SameCity);
        let rule = Rule {
            recipient: RecipientKind::TrainedUnit,
            conditions,
            operations: vec![Operation::AddPercent(Value::Experience(percent))],
        };
        if let Some(def) = rules.buildings.get_mut(key)
            && !def.modifier_rules.contains(&rule)
        {
            def.modifier_rules.push(rule);
        }
    };
    let encampment_class = RecipientCondition::LandTraining(LandTraining::Encampment);
    for (key, conditions, percent) in [
        (
            BuildingKind::Barracks,
            vec![
                encampment_class.clone(),
                RecipientCondition::LandTraining(LandTraining::Barracks),
            ],
            25,
        ),
        (
            BuildingKind::Stable,
            vec![
                encampment_class.clone(),
                RecipientCondition::LandTraining(LandTraining::Stable),
            ],
            25,
        ),
        (BuildingKind::Armory, vec![encampment_class.clone()], 25),
        (BuildingKind::MilitaryAcademy, vec![encampment_class], 25),
        (
            BuildingKind::Lighthouse,
            vec![RecipientCondition::UnitDomain(Domain::Sea)],
            25,
        ),
        (
            BuildingKind::Shipyard,
            vec![RecipientCondition::UnitDomain(Domain::Sea)],
            25,
        ),
        (
            BuildingKind::Seaport,
            vec![RecipientCondition::UnitDomain(Domain::Sea)],
            25,
        ),
        (
            BuildingKind::Hangar,
            vec![RecipientCondition::UnitDomain(Domain::Air)],
            25,
        ),
        (
            BuildingKind::Airport,
            vec![RecipientCondition::UnitDomain(Domain::Air)],
            50,
        ),
    ] {
        install_training(key, conditions, percent);
    }
    // Ranger and Warak’aq have the Recon promotion class and qualify for ranged instruction.
    for kind in [UnitKind::Ranger, UnitKind::Warakaq] {
        if !rules.units.contains_key(kind) {
            continue;
        }
        for key in [
            BuildingKind::Barracks,
            BuildingKind::Armory,
            BuildingKind::MilitaryAcademy,
        ] {
            install_training(
                key,
                vec![
                    RecipientCondition::UnitDomain(Domain::Land),
                    RecipientCondition::UnitClass(UnitClass::Recon),
                    RecipientCondition::UnitKind(kind),
                ],
                25,
            );
        }
    }
    let inherited: Vec<_> = rules
        .unique_content
        .buildings
        .iter()
        .filter_map(|(key, unique)| {
            let base = unique.replaces?;
            let definition = rules.buildings.get(base)?;
            Some((
                key.clone(),
                definition.effects.clone(),
                definition
                    .modifier_rules
                    .iter()
                    // Power yield profiles belong to each installed building.
                    .filter(|rule| rule.local_powered_building_yields().is_none())
                    .cloned()
                    .collect::<Vec<_>>(),
            ))
        })
        .collect();
    for (key, effects, modifier_rules) in inherited {
        if let Some(def) = rules.buildings.get_mut(key) {
            for effect in effects {
                if !def.effects.contains(&effect) {
                    def.effects.push(effect);
                }
            }
            for rule in modifier_rules {
                if !def.modifier_rules.contains(&rule) {
                    def.modifier_rules.push(rule);
                }
            }
        }
    }
    // Palgum replaces the Water Mill's bonus-resource farm effect with
    // freshwater Food; replacement identity does not imply inheriting this bonus.
    if let Some(def) = rules.buildings.get_mut(BuildingKind::Palgum) {
        def.effects
            .retain(|effect| !matches!(effect, FarmBonusResourceFood(_)));
        def.modifier_rules
            .retain(|rule| *rule != water_mill_farm_bonus);
    }
    for (key, effects) in [
        (
            BuildingKind::Marae,
            vec![
                PassableFeatureYields(Yields {
                    culture: 100,
                    faith: 100,
                    ..Yields::ZERO
                }),
                FeatureTourismAfterFlight(100),
            ],
        ),
        (
            BuildingKind::NavigationSchool,
            vec![SciencePerCoastLakePair(100)],
        ),
        (
            BuildingKind::GrandBazaar,
            vec![
                StrategicAccumulationPerLocalType(1),
                AmenitiesPerLocalLuxuryType(1),
            ],
        ),
        (
            BuildingKind::Sukiennice,
            vec![
                OriginTradeYields {
                    scope: TradeScope::Domestic,
                    yields: Yields {
                        gold: 400,
                        ..Yields::ZERO
                    },
                },
                OriginTradeYields {
                    scope: TradeScope::International,
                    yields: Yields {
                        production: 200,
                        ..Yields::ZERO
                    },
                },
            ],
        ),
    ] {
        if let Some(def) = rules.buildings.get_mut(key) {
            for effect in effects {
                if !def.effects.contains(&effect) {
                    def.effects.push(effect);
                }
            }
        }
    }
}

pub(crate) fn operating_building_definitions<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
) -> impl Iterator<Item = (DistrictId, PlotId, BuildingKind, &'a BuildingDef)> + 'a {
    building_definitions(rules, game, city, |district| !district.pillaged)
}

pub(crate) fn intact_building_definitions<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
) -> impl Iterator<Item = (DistrictId, PlotId, BuildingKind, &'a BuildingDef)> + 'a {
    building_definitions(rules, game, city, |_| true)
}

fn building_definitions<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
    district_filter: impl Fn(&District) -> bool + 'a,
) -> impl Iterator<Item = (DistrictId, PlotId, BuildingKind, &'a BuildingDef)> + 'a {
    game.cities
        .get(city)
        .into_iter()
        .flat_map(|c| c.districts.iter())
        .filter_map(|&id| Some((id, game.districts.get(id)?)))
        .filter(move |(_, district)| district.city == city && district_filter(district))
        .flat_map(|(id, district)| {
            district
                .intact_buildings()
                .map(move |key| (id, district.plot, key))
        })
        .filter_map(|(id, plot, key)| Some((id, plot, key, rules.buildings.get(key)?)))
}

pub fn building_effects<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
) -> impl Iterator<Item = BuildingEffect> + 'a {
    operating_building_definitions(rules, game, city)
        .flat_map(|(_, _, _, d)| d.effects.iter().copied())
}
/// Capacity follows current ownership and operational installed definitions, including foreign uniques.
pub fn building_trade_capacity(rules: &Ruleset, game: &Game, actor: PlayerId) -> usize {
    game.players
        .get(actor)
        .into_iter()
        .flat_map(|player| &player.cities)
        .copied()
        .filter(|city| game.cities.get(*city).is_some_and(|c| c.owner == actor))
        .map(|city| {
            building_effects(rules, game, city)
                .filter_map(|effect| match effect {
                    CityTradeCapacity(n) => Some(n as usize),
                    _ => None,
                })
                .max()
                .unwrap_or(0)
        })
        .sum()
}

pub fn ordinary_building_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    for e in building_effects(rules, game, city) {
        match e {
            MaximumLoyaltyCulture(n) if c.loyalty_units() == City::MAX_LOYALTY_UNITS => {
                out.culture += n
            }
            SciencePerCoastLakePair(n) => {
                // Coast also represents inland lakes (including InlandLake
                // natural wonders). Ocean is deliberately excluded. Count owned
                // territory, not worked tiles or nearby foreign/unclaimed water.
                let tiles = c
                    .territory
                    .iter()
                    .filter_map(|p| game.board.get(*p))
                    .filter(|p| p.owner == Some(c.owner) && p.terrain == Terrain::Coast)
                    .count();
                out.science += (tiles / 2) as i32 * n;
            }
            HarborAdjacencyProduction => {
                out.production += c
                    .districts
                    .iter()
                    .filter_map(|d| game.districts.get(*d))
                    .filter(|d| {
                        !d.pillaged
                            && crate::civilization::is_district(rules, d.kind, DistrictKind::Harbor)
                    })
                    .map(|d| crate::query::district_adjacency(rules, game, d.plot, d.kind).gold)
                    .sum::<i32>()
            }
            _ => {}
        }
    }
    for modifier in city_building_modifiers_without_power(rules, game, city) {
        out += modifier.adjustments.add.yields;
    }
    out
}
/// Marae-style feature yields, also exposed through the contextual tile query.
/// Ordinary features, volcanic-soil hazard metadata and natural-wonder footprints
/// retain their distinct state representations. Volcano tiles are impassable;
/// ice is not represented by the simulator.
pub fn building_feature_plot_yields(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
) -> Yields {
    let Some(tile) = game.board.get(plot) else {
        return Yields::ZERO;
    };
    let wonder = crate::geography::natural_wonder_at(game, plot).map(|(_, kind)| kind);
    building_feature_yields_with(rules, game, plot, tile, wonder, || {
        let c = game.cities.get(city)?;
        (tile.owner == Some(c.owner) && c.territory.contains(&plot)).then_some(city)
    })
}

pub(crate) fn canonical_feature_plot_yields(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    tile: &Plot,
    wonder: Option<crate::geography::NaturalWonder>,
) -> Yields {
    building_feature_yields_with(rules, game, plot, tile, wonder, || {
        let owner = tile.owner?;
        game.cities
            .slots()
            .position(|slot| {
                slot.is_some_and(|city| city.owner == owner && city.territory.contains(&plot))
            })
            .map(CityId::from_index)
    })
}

fn building_feature_yields_with(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    tile: &Plot,
    wonder: Option<crate::geography::NaturalWonder>,
    city: impl FnOnce() -> Option<CityId>,
) -> Yields {
    if !passable_feature(game, plot, tile, wonder) {
        return Yields::ZERO;
    }
    city().map_or(Yields::ZERO, |city| {
        feature_building_yields(rules, game, city)
    })
}

fn passable_feature(
    game: &Game,
    plot: PlotId,
    tile: &Plot,
    wonder: Option<crate::geography::NaturalWonder>,
) -> bool {
    if let Some(wonder) = wonder {
        return crate::geography::definition(wonder).passable;
    }
    if tile.terrain == Terrain::Mountain {
        return false;
    }
    let hazard = game.systems.environment.hazards.get(&plot);
    (tile.feature.is_some() || hazard.is_some_and(|h| h.volcanic_soil))
        && !hazard.is_some_and(|h| h.volcano)
}

fn feature_building_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    building_effects(rules, game, city).fold(Yields::ZERO, |yields, effect| match effect {
        PassableFeatureYields(grant) => yields + grant,
        _ => yields,
    })
}

pub fn ordinary_building_plot_yields(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
) -> Yields {
    let Some(p) = game.board.get(plot) else {
        return Yields::ZERO;
    };
    building_plot_yields_with(
        rules,
        game,
        city,
        plot,
        p,
        plot_building_effects(rules, game, city),
    )
}

/// Reuse installed building effects across an immutable view of one city's plots.
pub(crate) struct PreparedPlotBuildingYields<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
    claim: Option<&'a City>,
    effects: OnceCell<PlotBuildingEffects<'a>>,
}

struct PlotBuildingEffects<'a> {
    ordinary: Vec<PlotBuildingEffect<'a>>,
    feature: Option<FeaturePlotBuildingYields>,
}

struct FeaturePlotBuildingYields {
    own: Yields,
    earlier_claims: BTreeMap<PlotId, Yields>,
}

impl<'a> PreparedPlotBuildingYields<'a> {
    pub(crate) fn new(rules: &'a Ruleset, game: &'a Game, city: CityId, claim: &'a City) -> Self {
        Self {
            rules,
            game,
            city,
            claim: game
                .cities
                .get(city)
                .filter(|actual| std::ptr::eq(*actual, claim)),
            effects: OnceCell::new(),
        }
    }

    fn effects(&self) -> &PlotBuildingEffects<'a> {
        self.effects.get_or_init(|| {
            let mut ordinary = Vec::new();
            let mut feature = Yields::ZERO;
            for (district, source, _, definition) in
                intact_building_definitions(self.rules, self.game, self.city)
            {
                for &effect in &definition.effects {
                    if effect.is_ordinary_plot_yield() {
                        ordinary.push(PlotBuildingEffect::Legacy(effect));
                    } else if let PassableFeatureYields(yields) = effect
                        && self
                            .game
                            .districts
                            .get(district)
                            .is_some_and(|d| !d.pillaged)
                    {
                        feature += yields;
                    }
                }
                ordinary.extend(PlotBuildingEffect::modifier_rules(source, definition));
            }
            let feature = self.claim.and_then(|claim| {
                let earlier_claims = self.earlier_claim_yields(claim);
                (feature != Yields::ZERO || earlier_claims.values().any(|y| *y != Yields::ZERO))
                    .then_some(FeaturePlotBuildingYields {
                        own: feature,
                        earlier_claims,
                    })
            });
            PlotBuildingEffects { ordinary, feature }
        })
    }

    pub(crate) fn for_plot(&self, plot: PlotId, tile: &Plot) -> Yields {
        building_plot_yields_with(
            self.rules,
            self.game,
            self.city,
            plot,
            tile,
            self.effects().ordinary.iter().copied(),
        )
    }

    pub(crate) fn for_feature(
        &self,
        plot: PlotId,
        tile: &Plot,
        wonder: Option<crate::geography::NaturalWonder>,
    ) -> Yields {
        if self.claim.is_none() {
            return canonical_feature_plot_yields(self.rules, self.game, plot, tile, wonder);
        }
        let Some(feature) = &self.effects().feature else {
            return Yields::ZERO;
        };
        let yields = feature
            .earlier_claims
            .get(&plot)
            .copied()
            .unwrap_or(feature.own);
        if yields != Yields::ZERO && passable_feature(self.game, plot, tile, wonder) {
            yields
        } else {
            Yields::ZERO
        }
    }

    fn earlier_claim_yields(&self, claim: &City) -> BTreeMap<PlotId, Yields> {
        let mut overlaps = BTreeMap::new();
        // Even a zero-yield earlier claim wins. Raw state can contain overlapping
        // territories or cities missing from the owner's city list.
        for (index, slot) in self.game.cities.slots().take(self.city.index()).enumerate() {
            let Some(earlier) = slot.filter(|city| city.owner == claim.owner) else {
                continue;
            };
            let yields = LazyCell::new(|| {
                feature_building_yields(self.rules, self.game, CityId::from_index(index))
            });
            for &plot in claim.territory.intersection(&earlier.territory) {
                overlaps.entry(plot).or_insert_with(|| *yields);
            }
        }
        overlaps
    }
}

fn building_plot_yields_with<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
    plot: PlotId,
    p: &Plot,
    effects: impl IntoIterator<Item = PlotBuildingEffect<'a>>,
) -> Yields {
    let mut out = Yields::ZERO;
    let facts =
        LazyCell::new(|| RecipientFacts::resolve(rules, game, Recipient::Plot { city, plot }));
    let revealed_shipwreck = LazyCell::new(|| {
        game.cities.get(city).is_some_and(|c| {
            p.owner == Some(c.owner)
                && game.systems.culture.sites.get(&plot).is_some_and(|site| {
                    site.kind == crate::culture::SiteKind::Shipwreck
                        && crate::culture::site_revealed(game, c.owner, plot)
                })
        })
    });
    for effect in effects {
        let e = match effect {
            PlotBuildingEffect::Legacy(effect) => effect,
            PlotBuildingEffect::Rule {
                source,
                rule,
                yields,
            } => {
                if facts
                    .as_ref()
                    .is_some_and(|facts| facts.matches_plot_building_rule(game, source, rule))
                {
                    out += yields;
                }
                continue;
            }
        };
        match e {
            CoastalResourceProduction(n)
                if (p.terrain == Terrain::Coast && p.resource.is_some()) || *revealed_shipwreck =>
            {
                out.production += n;
            }
            FreshwaterPlotFood(n) if crate::geography::has_freshwater(game, plot) => {
                out.food += n;
            }
            FarmBonusResourceFood(n)
                if p.resource
                    .and_then(|k| rules.resources.get(k))
                    .is_some_and(|r| r.class == ResourceClass::Bonus)
                    && p.improvement
                        .as_ref()
                        .is_some_and(|i| !i.pillaged && i.kind == ImprovementKind::Farm) =>
            {
                out.food += n
            }
            CoastFood(n) if p.terrain == Terrain::Coast => out.food += n,
            UnimprovedCoastProduction(n)
                if p.terrain == Terrain::Coast && p.improvement.is_none() =>
            {
                out.production += n
            }
            CoastGold(n) if p.terrain == Terrain::Coast => out.gold += n,
            RainforestMarshScience(n)
                if matches!(p.feature, Some(Feature::Rainforest | Feature::Marsh)) =>
            {
                out.science += n
            }
            CoastalResourceReefScience(n)
                if (p.terrain == Terrain::Coast && p.resource.is_some())
                    || p.feature == Some(Feature::Reef)
                    || *revealed_shipwreck =>
            {
                out.science += n
            }
            _ => {}
        }
    }
    out
}
pub(crate) fn ordinary_building_housing_sources(
    evaluation: &mut crate::query::housing::HousingEvaluator<'_, '_>,
) {
    use crate::query::housing::{HousingEffect, HousingSource};
    for (_, _, key, definition) in
        intact_building_definitions(evaluation.rules, evaluation.game, evaluation.city_id)
    {
        for &effect in &definition.effects {
            if let CoastalCityHousing(amount) = effect {
                evaluation.add(
                    HousingSource::BuildingAbility(key),
                    HousingEffect::CoastalBuilding(amount),
                );
            }
        }
    }
}
pub fn ordinary_building_housing(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    crate::query::housing::subset_whole(rules, game, city, ordinary_building_housing_sources)
}
pub fn ordinary_building_amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    regional_building_amenities(rules, game, city) + local_luxury_amenities(rules, game, city)
}

pub(crate) fn local_luxury_amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let per_type: i32 = intact_building_definitions(rules, game, city)
        .flat_map(|(_, _, _, definition)| &definition.effects)
        .filter_map(|effect| match *effect {
            AmenitiesPerLocalLuxuryType(amount) => Some(amount),
            _ => None,
        })
        .sum();
    if per_type == 0 {
        return 0;
    }
    per_type
        * crate::resources::city_connected_resource_types(rules, game, city, ResourceClass::Luxury)
            .len() as i32
}
pub fn ordinary_building_loyalty(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    building_effects(rules, game, city)
        .filter_map(|e| if let Loyalty(n) = e { Some(n) } else { None })
        .sum()
}
pub fn building_tourism(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    building_effects(rules, game, city)
        .map(|e| match e {
            TourismPopulation { population, amount } if c.population >= population => amount,
            FeatureTourismAfterFlight(amount)
                if game
                    .players
                    .get(c.owner)
                    .is_some_and(|p| p.technologies.contains(&TechnologyId::Flight)) =>
            {
                c.territory
                    .iter()
                    .filter(|&&plot| {
                        game.board.get(plot).is_some_and(|p| {
                            p.owner == Some(c.owner)
                                && (p.feature.is_some()
                                    || crate::geography::natural_wonder_at(game, plot).is_some()
                                    || game
                                        .systems
                                        .environment
                                        .hazards
                                        .get(&plot)
                                        .is_some_and(|h| h.volcano || h.volcanic_soil))
                        })
                    })
                    .count() as i32
                    * amount
            }
            CoastalWonderTourism(n) => {
                game.world
                    .operational_wonders()
                    .filter(|(_, id)| **id == city)
                    .filter_map(|(key, _)| wonder_plot(game, city, *key))
                    .filter(|plot| {
                        game.board
                            .get(*plot)
                            .is_some_and(|p| p.terrain == Terrain::Coast)
                            || game.board.neighbors(*plot).iter().any(|p| {
                                game.board
                                    .get(*p)
                                    .is_some_and(|p| p.terrain == Terrain::Coast)
                            })
                    })
                    .count() as i32
                    * n
            }
            _ => 0,
        })
        .sum()
}
pub fn resource_stockpile_capacity(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    let speed = crate::environment::speed_percent(game);
    let scale = |amount| crate::unit_economy::scale_standard_amount(amount, speed);
    // Each intact building adds its own rounded amount to the base stockpile.
    game.cities
        .iter()
        .filter(|(_, c)| c.owner == actor)
        .flat_map(|(id, _)| intact_building_definitions(rules, game, id))
        .flat_map(|(_, _, _, definition)| &definition.effects)
        .filter_map(|effect| match *effect {
            ResourceStockpileCapacity(amount) => Some(scale(amount)),
            _ => None,
        })
        .fold(scale(50), i32::saturating_add)
}
pub fn ordinary_building_allowed(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: BuildingKind,
) -> Result<(), String> {
    ordinary_building_allowed_with_river(rules, game, city, key, |plot| {
        game.board.get(plot).is_some_and(|p| p.river)
    })
}

pub(crate) fn ordinary_building_allowed_with_river(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: BuildingKind,
    has_river: impl Fn(PlotId) -> bool,
) -> Result<(), String> {
    let d = rules
        .buildings
        .get(key)
        .ok_or("unknown building definition")?;
    let c = game.cities.get(city).ok_or("unknown building city")?;
    for e in &d.effects {
        match e {
            RiverRequired if !has_river(c.plot) => {
                return Err("building requires a river city".into());
            }
            OnePerCity if super::effects::has_installed_building(rules, game, city, key) => {
                return Err("building limited to one per city".into());
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn training_installation_references_only_installed_unit_definitions() {
        let mut rules = Ruleset {
            buildings: [(BuildingKind::Barracks, BuildingDef::default())].into(),
            units: [(UnitKind::Ranger.into(), UnitDef::default())].into(),
            ..Ruleset::default()
        };
        install_building_effects(&mut rules);

        let named_recipients: Vec<_> = rules.buildings[BuildingKind::Barracks]
            .modifier_rules
            .iter()
            .flat_map(|rule| &rule.conditions)
            .filter_map(|condition| match condition {
                RecipientCondition::UnitKind(kind) => Some(kind.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(named_recipients, ["ranger"]);
    }

    #[test]
    fn stock_installation_inherits_building_rules_once() {
        let mut rules = Ruleset::stock();
        let rule = Rule {
            recipient: RecipientKind::City,
            conditions: vec![RecipientCondition::LoyaltyAtLeast(100)],
            operations: vec![Operation::Add(Value::Culture(100))],
        };
        assert_eq!(
            rules.buildings[BuildingKind::Monument].modifier_rules,
            std::slice::from_ref(&rule)
        );

        let mut replacement = rules.buildings[BuildingKind::Monument].clone();
        let own_rule = Rule {
            recipient: RecipientKind::City,
            conditions: vec![],
            operations: vec![Operation::Add(Value::Faith(100))],
        };
        replacement.modifier_rules = vec![own_rule.clone()];
        rules.buildings.insert(BuildingKind::Granary, replacement);
        rules.unique_content.buildings.insert(
            BuildingKind::Granary,
            crate::civilization::UniqueBuilding {
                constructible: true,
                civilization: Some(CivilizationKind::Rome),
                leader: None,
                replaces: Some(BuildingKind::Monument),
            },
        );
        install_building_effects(&mut rules);
        install_building_effects(&mut rules);

        assert_eq!(
            rules.buildings[BuildingKind::Monument].modifier_rules,
            std::slice::from_ref(&rule)
        );
        assert_eq!(
            rules.buildings[BuildingKind::Granary].modifier_rules,
            [own_rule, rule]
        );
    }
}
