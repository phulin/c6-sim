//! Ordinary building abilities, separate from their base and powered yields.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildingEffect {
    MaximumLoyaltyCulture(i32),
    Loyalty(i32),
    FarmBonusResourceFood(i32),
    CoastFood(i32),
    CoastalCityHousing(i32),
    HarborAdjacencyProduction,
    UnimprovedCoastProduction(i32),
    CoastGold(i32),
    RainforestMarshScience(i32),
    CoastalResourceReefScience(i32),
    RegionalAmenities { radius: u32, amount: i32 },
    TourismPopulation { population: u32, amount: i32 },
    CoastalWonderTourism(i32),
    ResourceStockpileCapacity(i32),
    RiverRequired,
    OnePerCity,
}
#[derive(Clone, Copy, Debug)]
pub struct BuildingAbility {
    pub key: &'static str,
    pub effects: &'static [BuildingEffect],
}
use BuildingEffect::*;
pub const BUILDING_ABILITIES: &[BuildingAbility] = &[
    BuildingAbility {
        key: "monument",
        effects: &[MaximumLoyaltyCulture(100), Loyalty(1)],
    },
    BuildingAbility {
        key: "water_mill",
        effects: &[FarmBonusResourceFood(100), RiverRequired],
    },
    BuildingAbility {
        key: "lighthouse",
        effects: &[CoastFood(100), CoastalCityHousing(2)],
    },
    BuildingAbility {
        key: "shipyard",
        effects: &[HarborAdjacencyProduction, UnimprovedCoastProduction(100)],
    },
    BuildingAbility {
        key: "seaport",
        effects: &[CoastGold(200)],
    },
    BuildingAbility {
        key: "zoo",
        effects: &[
            RainforestMarshScience(100),
            RegionalAmenities {
                radius: 6,
                amount: 1,
            },
        ],
    },
    BuildingAbility {
        key: "aquarium",
        effects: &[
            CoastalResourceReefScience(100),
            RegionalAmenities {
                radius: 9,
                amount: 1,
            },
        ],
    },
    BuildingAbility {
        key: "stadium",
        effects: &[
            RegionalAmenities {
                radius: 6,
                amount: 1,
            },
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
        key: "aquatic_center",
        effects: &[
            RegionalAmenities {
                radius: 9,
                amount: 1,
            },
            CoastalWonderTourism(200),
        ],
    },
    BuildingAbility {
        key: "barracks",
        effects: &[ResourceStockpileCapacity(10)],
    },
    BuildingAbility {
        key: "stable",
        effects: &[ResourceStockpileCapacity(10)],
    },
    BuildingAbility {
        key: "armory",
        effects: &[ResourceStockpileCapacity(10)],
    },
    BuildingAbility {
        key: "military_academy",
        effects: &[ResourceStockpileCapacity(10)],
    },
    BuildingAbility {
        key: "food_market",
        effects: &[OnePerCity],
    },
    BuildingAbility {
        key: "shopping_mall",
        effects: &[OnePerCity],
    },
];
pub fn building_effects<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
) -> impl Iterator<Item = BuildingEffect> + 'a {
    BUILDING_ABILITIES
        .iter()
        .filter(move |d| has_building(rules, game, city, d.key))
        .flat_map(|d| d.effects.iter().copied())
}
pub fn ordinary_building_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    for e in building_effects(rules, game, city) {
        match e {
            MaximumLoyaltyCulture(n) if c.loyalty >= 100 => out.culture += n,
            HarborAdjacencyProduction => {
                out.production += c
                    .districts
                    .iter()
                    .filter_map(|d| game.districts.get(*d))
                    .filter(|d| {
                        !d.pillaged
                            && crate::civilization::is_kind(
                                rules,
                                crate::civilization::ContentKind::District,
                                &d.kind,
                                "harbor",
                            )
                    })
                    .map(|d| crate::query::district_adjacency(rules, game, d.plot, &d.kind).gold)
                    .sum::<i32>()
            }
            _ => {}
        }
    }
    out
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
    let mut out = Yields::ZERO;
    for e in building_effects(rules, game, city) {
        match e {
            FarmBonusResourceFood(n)
                if p.resource
                    .as_ref()
                    .and_then(|k| rules.resources.get(k))
                    .is_some_and(|r| r.class == ResourceClass::Bonus)
                    && p.improvement
                        .as_ref()
                        .is_some_and(|i| !i.pillaged && i.kind == "farm") =>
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
                if p.terrain == Terrain::Coast
                    && (p.resource.is_some()
                        || p.feature == Some(Feature::Reef)
                        || game.systems.culture.sites.contains_key(&plot)) =>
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
    for definition in BUILDING_ABILITIES {
        for &effect in definition.effects {
            if let CoastalCityHousing(amount) = effect {
                evaluation.add(
                    HousingSource::BuildingAbility(definition.key),
                    HousingEffect::CoastalBuilding {
                        amount,
                        building: definition.key,
                    },
                );
            }
        }
    }
}
pub fn ordinary_building_housing(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    crate::query::housing::subset_whole(rules, game, city, ordinary_building_housing_sources)
}
pub fn ordinary_building_amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let mut n = 0;
    for def in BUILDING_ABILITIES {
        for e in def.effects {
            if let RegionalAmenities { radius, amount } = *e {
                let extended = game
                    .cities
                    .iter()
                    .filter(|(_, source)| source.owner == c.owner)
                    .any(|(id, source)| {
                        has_building(rules, game, id, def.key)
                            && source
                                .districts
                                .iter()
                                .filter_map(|d| game.districts.get(*d))
                                .any(|d| {
                                    d.operating_buildings().any(|k| {
                                        crate::civilization::is_kind(
                                            rules,
                                            crate::civilization::ContentKind::Building,
                                            k,
                                            def.key,
                                        )
                                    }) && game.board.distance(d.plot, c.plot).is_some_and(|n| {
                                        n <= radius
                                            + crate::diplomacy::citystate_regional_range(
                                                game, c.owner,
                                            )
                                    })
                                })
                    });
                if extended && !has_building(rules, game, city, def.key) {
                    n += amount
                }
            }
        }
    }
    n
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
            CoastalWonderTourism(n) => {
                game.world
                    .wonders
                    .iter()
                    .filter(|(_, id)| **id == city)
                    .filter_map(|(key, _)| wonder_plot(game, city, key))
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
    50 + game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == actor)
        .map(|(id, _)| {
            building_effects(rules, game, id)
                .filter_map(|e| {
                    if let ResourceStockpileCapacity(n) = e {
                        Some(n)
                    } else {
                        None
                    }
                })
                .sum::<i32>()
        })
        .sum::<i32>()
}
pub fn ordinary_building_allowed(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: &str,
) -> Result<(), String> {
    let Some(d) = BUILDING_ABILITIES.iter().find(|d| d.key == key) else {
        return Ok(());
    };
    let c = game.cities.get(city).ok_or("unknown building city")?;
    for e in d.effects {
        match e {
            RiverRequired if !game.board.get(c.plot).is_some_and(|p| p.river) => {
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
