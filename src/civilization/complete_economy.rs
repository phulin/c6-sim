//! Contextual civilization economy rules.
use super::*;
use crate::civilization::traits::{CityYieldTraits, RuleTraits, trait_check};
use crate::model::BuildingKind;
#[cfg(test)]
use crate::model::CivilizationKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
#[cfg(test)]
use crate::model::LeaderKind;
#[cfg(test)]
use crate::model::PlayerCivilization;
use crate::research::{membership::CivicId, membership::TechnologyId};
use std::cell::LazyCell;

pub fn plot_yields(r: &Ruleset, g: &Game, id: PlotId) -> Yields {
    let Some(t) = g.board.get(id) else {
        return Yields::ZERO;
    };
    let Some(owner) = t.owner else {
        return Yields::ZERO;
    };
    let Some(p) = g.players.get(owner) else {
        return Yields::ZERO;
    };
    let traits = RuleTraits::new(r, p);
    plot_yields_for(r, g, id, t, p, &traits)
}

pub(crate) fn plot_yields_for(
    r: &Ruleset,
    g: &Game,
    id: PlotId,
    t: &Plot,
    p: &Player,
    traits: &RuleTraits,
) -> Yields {
    let has = |t: Trait| traits.contains(t);
    let mut out = Yields::ZERO;
    let adjacent = LazyCell::new(|| {
        let mut ids = [PlotId(0); 6];
        let ids = g.board.neighbors_into(id, &mut ids);
        let tiles: [_; 6] =
            std::array::from_fn(|index| ids.get(index).and_then(|&id| g.board.get(id)));
        tiles
    });
    let neighbors = || adjacent.iter().flatten().copied();
    let adjacent_improvement = |kind: ImprovementKind| {
        neighbors()
            .filter(|t| {
                t.improvement
                    .as_ref()
                    .is_some_and(|i| !i.pillaged && i.kind == kind)
            })
            .count() as i32
    };
    let adjacent_district = |kind: DistrictKind| {
        neighbors()
            .filter_map(|t| t.district)
            .filter_map(|id| g.districts.get(id))
            .filter(|d| crate::production::district_operational(d) && family(r, d.kind) == kind)
            .count() as i32
    };
    if has(Trait::ArrivalHapi) && t.feature == Some(Feature::Floodplains) && t.resource.is_some() {
        out += y(1, 0, 0, 0, 1, 0);
    }
    if has(Trait::LastBestWest) && t.terrain == Terrain::Snow {
        out += match t
            .improvement
            .as_ref()
            .filter(|i| !i.pillaged)
            .map(|i| i.kind)
        {
            Some(ImprovementKind::Farm | ImprovementKind::Camp) => y(2, 0, 0, 0, 0, 0),
            Some(ImprovementKind::Mine | ImprovementKind::LumberMill) => y(0, 2, 0, 0, 0, 0),
            _ => Yields::ZERO,
        };
    }
    if has(Trait::Magnificences)
        && t.resource
            .and_then(|k| r.resources.get(k))
            .is_some_and(|d| d.class == ResourceClass::Luxury)
        && t.improvement.as_ref().is_some_and(|i| !i.pillaged)
        && (adjacent_district(DistrictKind::TheaterSquare) > 0
            || adjacent_improvement(ImprovementKind::Chateau) > 0)
    {
        out.culture += 200;
    }
    if let Some(i) = t.improvement.as_ref().filter(|i| !i.pillaged) {
        if has(Trait::Mayab) && i.kind == ImprovementKind::Farm {
            out.production += 100
                * neighbors()
                    .filter_map(|t| t.district)
                    .filter_map(|id| g.districts.get(id))
                    .filter(|d| {
                        d.kind == DistrictKind::Observatory
                            && crate::production::district_operational(d)
                    })
                    .count() as i32;
        }
        if has(Trait::TaSeti)
            && i.kind == ImprovementKind::Mine
            && let Some(d) = t.resource.and_then(|k| r.resources.get(k))
        {
            out += match d.class {
                ResourceClass::Strategic => y(0, 1, 0, 0, 0, 0),
                ResourceClass::Bonus | ResourceClass::Luxury => y(0, 0, 2, 0, 0, 0),
            };
        }
        if has(Trait::GrandBarays) && i.kind == ImprovementKind::Farm {
            out += y(
                2 * i32::from(adjacent_district(DistrictKind::Aqueduct) > 0),
                0,
                0,
                0,
                0,
                i32::from(adjacent_district(DistrictKind::HolySite) > 0),
            );
        }

        match i.kind {
            ImprovementKind::TerraceFarm => {
                out += y(
                    neighbors()
                        .filter(|t| t.terrain == Terrain::Mountain)
                        .count() as i32,
                    0,
                    0,
                    0,
                    0,
                    0,
                );
                let water = if adjacent_district(DistrictKind::Aqueduct) > 0 {
                    2 * adjacent_district(DistrictKind::Aqueduct)
                } else {
                    i32::from(t.river || neighbors().any(|t| t.terrain == Terrain::Coast))
                };
                let farms = adjacent_improvement(ImprovementKind::TerraceFarm)
                    + adjacent_improvement(ImprovementKind::Farm);
                out += y(
                    if p.technologies.contains(&TechnologyId::ReplaceableParts) {
                        farms
                    } else if p.civics.contains(&CivicId::Feudalism) {
                        farms / 2
                    } else {
                        0
                    },
                    water,
                    0,
                    0,
                    0,
                    0,
                );
            }
            ImprovementKind::OutbackStation => {
                out += y(
                    adjacent_improvement(ImprovementKind::Pasture),
                    if p.technologies.contains(&TechnologyId::SteamPower) {
                        adjacent_improvement(ImprovementKind::OutbackStation) / 2
                    } else {
                        0
                    },
                    0,
                    0,
                    0,
                    0,
                );
                if p.civics.contains(&CivicId::RapidDeployment) {
                    out.food += adjacent_improvement(ImprovementKind::OutbackStation) / 2 * 100;
                }
            }
            ImprovementKind::Hacienda => {
                let plantations = adjacent_improvement(ImprovementKind::Plantation);
                let haciendas = adjacent_improvement(ImprovementKind::Hacienda);
                out += y(
                    if p.technologies.contains(&TechnologyId::ReplaceableParts) {
                        plantations
                    } else {
                        plantations / 2
                    },
                    if p.civics.contains(&CivicId::RapidDeployment) {
                        haciendas
                    } else {
                        haciendas / 2
                    },
                    0,
                    0,
                    0,
                    0,
                );
            }
            ImprovementKind::Plantation => {
                let n = adjacent_improvement(ImprovementKind::Hacienda);
                out.production += 100
                    * if p.civics.contains(&CivicId::RapidDeployment) {
                        n
                    } else {
                        n / 2
                    };
            }
            ImprovementKind::GreatWall => {
                out += y(
                    0,
                    0,
                    2 * adjacent_improvement(ImprovementKind::GreatWall),
                    0,
                    if p.technologies.contains(&TechnologyId::Castles) {
                        2 * adjacent_improvement(ImprovementKind::GreatWall)
                    } else {
                        0
                    },
                    0,
                );
            }
            ImprovementKind::Mekewap => {
                let bonus = neighbors()
                    .filter(|t| {
                        t.resource
                            .and_then(|k| r.resources.get(k))
                            .is_some_and(|d| d.class == ResourceClass::Bonus)
                    })
                    .count() as i32;
                let luxury = neighbors()
                    .filter(|t| {
                        t.resource
                            .and_then(|k| r.resources.get(k))
                            .is_some_and(|d| d.class == ResourceClass::Luxury)
                    })
                    .count() as i32;
                out += y(
                    if p.civics.contains(&CivicId::Conservation) {
                        bonus
                    } else {
                        bonus / 2
                    },
                    i32::from(p.civics.contains(&CivicId::CivilService)),
                    i32::from(luxury > 0)
                        + if p.technologies.contains(&TechnologyId::Cartography) {
                            2 * luxury
                        } else {
                            0
                        },
                    0,
                    0,
                    0,
                );
            }
            ImprovementKind::Sphinx => {
                out += y(
                    0,
                    0,
                    0,
                    0,
                    i32::from(t.feature == Some(Feature::Floodplains))
                        + i32::from(p.civics.contains(&CivicId::NaturalHistory)),
                    2 * i32::from(neighbors().any(|t| t.wonder.is_some())),
                );
            }
            ImprovementKind::RockHewnChurch => {
                out += y(
                    0,
                    0,
                    0,
                    0,
                    0,
                    neighbors()
                        .filter(|t| t.hills || t.terrain == Terrain::Mountain)
                        .count() as i32,
                );
            }
            ImprovementKind::Chateau => {
                out += y(
                    0,
                    0,
                    if t.river { 2 } else { 0 },
                    0,
                    neighbors().filter(|t| t.wonder.is_some()).count() as i32
                        * (if p.technologies.contains(&TechnologyId::Flight) {
                            2
                        } else {
                            1
                        }),
                    0,
                );
            }
            ImprovementKind::Stepwell => {
                out += y(
                    i32::from(adjacent_improvement(ImprovementKind::Farm) > 0)
                        + i32::from(p.civics.contains(&CivicId::ProfessionalSports)),
                    0,
                    0,
                    0,
                    0,
                    i32::from(adjacent_district(DistrictKind::HolySite) > 0)
                        + i32::from(p.civics.contains(&CivicId::Feudalism)),
                );
            }
            ImprovementKind::Kampung => {
                out += y(
                    adjacent_improvement(ImprovementKind::FishingBoats),
                    i32::from(p.civics.contains(&CivicId::CivilEngineering)),
                    0,
                    0,
                    0,
                    0,
                );
            }
            ImprovementKind::Polder => {
                let n = adjacent_improvement(ImprovementKind::Polder);
                out += y(
                    n * if p.technologies.contains(&TechnologyId::ReplaceableParts) {
                        2
                    } else {
                        1
                    },
                    if p.technologies.contains(&TechnologyId::ReplaceableParts) {
                        n
                    } else {
                        0
                    },
                    if p.civics.contains(&CivicId::CivilEngineering) {
                        4
                    } else {
                        0
                    },
                    0,
                    0,
                    0,
                );
            }
            ImprovementKind::NubianPyramid => {
                out += y(
                    i32::from(neighbors().any(|t| t.city.is_some())),
                    adjacent_district(DistrictKind::IndustrialZone),
                    adjacent_district(DistrictKind::CommercialHub)
                        + adjacent_district(DistrictKind::Harbor),
                    adjacent_district(DistrictKind::Campus),
                    adjacent_district(DistrictKind::TheaterSquare),
                    adjacent_district(DistrictKind::HolySite),
                );
            }
            ImprovementKind::Pairidaeza => {
                out += y(
                    0,
                    0,
                    adjacent_district(DistrictKind::CommercialHub)
                        + adjacent_district(DistrictKind::CityCenter),
                    0,
                    adjacent_district(DistrictKind::HolySite)
                        + adjacent_district(DistrictKind::TheaterSquare)
                        + i32::from(p.civics.contains(&CivicId::DiplomaticService)),
                    0,
                );
            }
            ImprovementKind::GolfCourse => {
                out += y(
                    0,
                    0,
                    0,
                    0,
                    adjacent_district(DistrictKind::CityCenter)
                        + adjacent_district(DistrictKind::EntertainmentComplex),
                    0,
                );
            }
            ImprovementKind::Kurgan => {
                out += y(
                    0,
                    0,
                    0,
                    0,
                    0,
                    adjacent_improvement(ImprovementKind::Pasture)
                        * (if p.technologies.contains(&TechnologyId::Stirrups) {
                            2
                        } else {
                            1
                        }),
                );
            }
            ImprovementKind::Ziggurat => {
                out += y(
                    0,
                    0,
                    0,
                    0,
                    i32::from(t.river) + i32::from(p.civics.contains(&CivicId::NaturalHistory)),
                    0,
                );
            }
            ImprovementKind::IceHockeyRink => {
                let n = neighbors()
                    .filter(|t| matches!(t.terrain, Terrain::Tundra | Terrain::Snow))
                    .count() as i32;
                out += y(
                    if p.civics.contains(&CivicId::ProfessionalSports) {
                        2
                    } else {
                        0
                    },
                    if p.civics.contains(&CivicId::ProfessionalSports) {
                        2
                    } else {
                        0
                    },
                    0,
                    0,
                    n,
                    0,
                );
            }
            _ => {}
        }
    }
    out
}

/// City effects which require authoritative territory, population, religion, or governor state.
pub fn city_yields(r: &Ruleset, g: &Game, id: CityId) -> Yields {
    CityYieldTraits::from_game(r, g, id)
        .map_or(Yields::ZERO, |traits| city_yields_with_traits(&traits))
}

pub(crate) fn city_yields_with_traits(traits: &CityYieldTraits<'_>) -> Yields {
    let CityYieldTraits {
        rules: r,
        game: g,
        id,
        city: c,
        owner: p,
        ..
    } = *traits;
    let mut out = Yields::ZERO;
    if traits.has(Trait::LastProphet)
        && let Some(religion) = p.religion
        && p.capital == Some(id)
    {
        let cities = g
            .cities
            .iter()
            .filter(|(_, city)| {
                city.owner != c.owner && crate::religion::majority(city) == Some(religion)
            })
            .count() as i32;
        out += y(0, 0, 0, cities, 0, 0);
    }
    if traits.has(Trait::AksumiteLegacy) {
        let mut copies = BTreeMap::<ResourceKind, i32>::new();
        for tile in c.territory.iter().filter_map(|id| g.board.get(*id)) {
            if let Some(key) = tile.resource
                && tile.improvement.as_ref().is_some_and(|i| {
                    !i.pillaged
                        && r.resources
                            .get(key)
                            .is_some_and(|d| Some(i.kind) == d.improvement)
                })
            {
                *copies.entry(key).or_default() += 1;
            }
        }
        out.faith += copies.values().map(|n| n * n * 100).sum::<i32>();
    }
    if traits.has(Trait::SwanKing) {
        let wonder_plots = c
            .territory
            .iter()
            .copied()
            .filter(|id| g.board.get(*id).is_some_and(|p| p.wonder.is_some()))
            .chain(c.production.iter().filter_map(|p| {
                if let Production::Wonder { plot, .. } = p {
                    Some(*plot)
                } else {
                    None
                }
            }))
            .collect::<BTreeSet<_>>();
        for plot in wonder_plots {
            out.culture += 200
                * g.board
                    .neighbors(plot)
                    .iter()
                    .filter(|id| g.board.get(**id).is_some_and(|p| p.district.is_some()))
                    .count() as i32;
        }
    }
    for did in &c.districts {
        let Some(d) = g
            .districts
            .get(*did)
            .filter(|d| crate::production::district_operational(d))
        else {
            continue;
        };
        let fam = family(r, d.kind);
        if traits.has(Trait::GrandBarays) && fam == DistrictKind::Aqueduct {
            out += y(0, 0, 0, 0, 0, c.population as i32);
        }
        if d.building_operational(BuildingKind::Madrasa) {
            out.faith += crate::query::district_adjacency(r, g, d.plot, d.kind).science;
        }
        if traits.has(Trait::MonasteriesKing) && fam == DistrictKind::HolySite {
            out.food += crate::query::district_adjacency(r, g, d.plot, d.kind).faith;
        }
        if d.building_operational(BuildingKind::Tsikhe) && golden(g, c.owner) {
            out.faith += 400;
        }
        if d.building_operational(BuildingKind::Prasat) {
            out.culture += c.population as i32 * 50;
        }
    }
    out
}

pub fn city_percent(r: &Ruleset, g: &Game, id: CityId) -> Yields {
    CityYieldTraits::from_game(r, g, id)
        .map_or(Yields::ZERO, |traits| city_percent_with_traits(&traits))
}

pub(crate) fn city_percent_with_traits(traits: &CityYieldTraits<'_>) -> Yields {
    let CityYieldTraits {
        rules: r,
        game: g,
        id,
        city: c,
        owner: p,
        ..
    } = *traits;
    let mut out = Yields::ZERO;
    if traits.has(Trait::ScottishEnlightenment) {
        use crate::city_economy::HappinessLevel;
        let n = match crate::query::happiness(r, g, id) {
            HappinessLevel::Ecstatic => 10,
            HappinessLevel::Happy => 5,
            _ => 0,
        };
        out.science += n;
        out.production += n;
    }
    if traits.has(Trait::NdongoMatamba) {
        let n = if same_home_continent(g, c.owner, c.plot) {
            10
        } else {
            -15
        };
        out = Yields {
            food: n,
            production: n,
            gold: n,
            science: out.science + n,
            culture: n,
            faith: n,
        };
    }
    if traits.has(Trait::Magnificent) && golden(g, c.owner) {
        out.science += 15;
        out.culture += 15;
    }
    if traits.has(Trait::Hwarang)
        && let Some(gov) = p
            .governors
            .iter()
            .find(|gov| gov.city == Some(id) && gov.is_established(g.turn))
    {
        let n = 3 * (gov.promotions.len() + 1) as i32;
        out.science += n;
        out.culture += n;
    }
    if traits.has(Trait::SurroundedGlory) {
        out.culture += 5 * g
            .players
            .iter()
            .filter(|(other, q)| {
                q.kind == PlayerKind::CityState
                    && crate::diplomacy::suzerain(g, *other) == Some(c.owner)
            })
            .count() as i32;
    }
    if traits.has(Trait::Toqui)
        && p.governors
            .iter()
            .any(|gov| gov.city == Some(id) && gov.is_established(g.turn))
    {
        let n = if c.founder == c.owner { 5 } else { 15 };
        out.production += n;
        out.culture += n;
    }
    if traits.has(Trait::Righteousness)
        && c.districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .any(|d| {
                crate::production::district_operational(d)
                    && d.operating_buildings().any(|k| is_worship(k))
            })
    {
        out.science += 10;
        out.culture += 10;
        out.faith += 10;
    }
    out
}

pub(crate) fn stock_satyagraha_faith(rules: &Ruleset, game: &Game, actor: PlayerId) -> i64 {
    let Some(player) = game
        .players
        .get(actor)
        .filter(|player| has(rules, player, Trait::Satyagraha))
    else {
        return 0;
    };
    let majors = || {
        game.players
            .iter()
            .filter(|(_, player)| player.alive && player.kind == PlayerKind::Major)
    };
    let peaceful_founders = majors()
        .filter(|(id, candidate)| {
            (*id == actor || player.met.contains(id))
                && candidate.religion.is_some_and(|religion| {
                    game.world
                        .religions
                        .get(religion)
                        .is_some_and(|religion| religion.founder == *id)
                })
                && !majors().any(|(enemy, _)| crate::systems::is_at_war(game, *id, enemy))
        })
        .count();
    500 * peaceful_founders as i64
}

/// Apply conversions after all other city yields have been assembled; this does not recursively query.
pub fn final_city_yields(r: &Ruleset, g: &Game, id: CityId, base: Yields) -> Yields {
    let Some(c) = g.cities.get(id) else {
        return base;
    };
    let Some(p) = g.players.get(c.owner) else {
        return base;
    };
    let mut out = base;
    if has(r, p, Trait::CouncilMinisters) && g.board.get(c.plot).is_some_and(|t| t.hills) {
        out.science += base.faith * 15 / 100;
        out.culture += base.faith * 15 / 100;
    }
    out
}

pub fn faith_purchase_allowed(r: &Ruleset, g: &Game, actor: PlayerId, item: &Production) -> bool {
    let abilities = PurchaseAbilities::new(r, g.players.get(actor));
    match item {
        Production::Building(k) => abilities.allows_faith_building(*k, r.buildings.get(*k)),
        Production::Unit(k) => abilities.allows_faith_unit(k.kind, r.units.get(k.kind)),
        _ => false,
    }
}

#[derive(Default)]
pub(crate) struct PurchaseAbilities {
    songs_of_jeli: bool,
    aksumite_legacy: bool,
    exalted_goddess: bool,
    entrapment: bool,
    righteousness: bool,
}

impl PurchaseAbilities {
    pub(crate) fn new(rules: &Ruleset, player: Option<&Player>) -> Self {
        let mut terms = Self::default();
        for ability in player
            .into_iter()
            .flat_map(|p| super::super::abilities(rules, p))
        {
            match ability {
                Ability::Rule(Trait::SongsOfJeli) => terms.songs_of_jeli = true,
                Ability::Rule(Trait::AksumiteLegacy) => terms.aksumite_legacy = true,
                Ability::Rule(Trait::ExaltedGoddess) => terms.exalted_goddess = true,
                Ability::Rule(Trait::Entrapment) => terms.entrapment = true,
                Ability::Rule(Trait::Righteousness) => terms.righteousness = true,
                _ => {}
            }
        }
        terms
    }

    pub(crate) fn allows_faith_building(
        &self,
        key: BuildingKind,
        building: Option<&BuildingDef>,
    ) -> bool {
        (self.songs_of_jeli && building.is_some_and(|d| d.district == DistrictKind::CommercialHub))
            || (self.aksumite_legacy && key == BuildingKind::ArchaeologicalMuseum)
    }

    pub(crate) fn allows_faith_unit(&self, key: UnitKind, unit: Option<&UnitDef>) -> bool {
        (self.exalted_goddess && unit.is_some_and(|d| d.domain == Domain::Sea))
            || (self.aksumite_legacy && key == UnitKind::Archaeologist)
            || (self.entrapment && key == UnitKind::Spy)
    }

    pub(crate) fn worship_purchase_percent(&self, building: BuildingKind) -> Option<i32> {
        (self.righteousness && is_worship(building)).then_some(10)
    }
}

pub fn purchase_percent(
    r: &Ruleset,
    g: &Game,
    city: CityId,
    item: &Production,
    faith: bool,
) -> i32 {
    let Some(c) = g.cities.get(city) else {
        return 100;
    };
    let Some(p) = g.players.get(c.owner) else {
        return 100;
    };
    if faith
        && let Production::Building(k) = item
        && let Some(percent) = PurchaseAbilities::new(r, Some(p)).worship_purchase_percent(*k)
    {
        return percent;
    }
    city_purchase_percent(g, city)
}

pub(crate) fn city_purchase_percent(game: &Game, city: CityId) -> i32 {
    if game.cities.get(city).is_some_and(|city| {
        city.districts
            .iter()
            .filter_map(|id| game.districts.get(*id))
            .any(|d| d.kind == DistrictKind::Suguba && crate::production::district_operational(d))
    }) {
        80
    } else {
        100
    }
}

/// Civilization restrictions that apply before choosing a plot or meeting prerequisites.
pub(crate) fn validate_new_district_owner(
    rules: &Ruleset,
    kind: DistrictKind,
    religious_convert: bool,
) -> Result<(), &'static str> {
    if religious_convert && crate::civilization::is_district(rules, kind, DistrictKind::HolySite) {
        return Err("Mvemba cannot construct Holy Sites");
    }
    Ok(())
}

pub fn validate_district(
    r: &Ruleset,
    g: &Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
) -> Result<(), String> {
    let c = g.cities.get(city).ok_or("unknown city")?;
    let p = g.players.get(c.owner).ok_or("unknown owner")?;
    let t = g.board.get(plot).ok_or("unknown tile")?;
    if has(r, p, Trait::Hallstatt)
        && r.districts.get(kind).is_some_and(|d| d.specialty)
        && g.board.distance(c.plot, plot) == Some(1)
    {
        return Err("Gaul specialty districts cannot adjoin a City Center".into());
    }
    if has(r, p, Trait::NineDragonRiverDelta)
        && r.districts
            .get(kind)
            .is_some_and(|d| d.specialty && !d.coastal)
        && kind != DistrictKind::Thanh
        && !matches!(
            t.feature,
            Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
        )
    {
        return Err("Vietnam specialty districts require Woods, Rainforest, or Marsh".into());
    }
    if (kind == DistrictKind::Seowon || kind == DistrictKind::Acropolis) && !t.hills {
        return Err("unique district requires hills".into());
    }
    validate_new_district_owner(r, kind, has(r, p, Trait::ReligiousConvert)).map_err(str::to_owned)
}

pub fn district_adjacency(
    r: &Ruleset,
    g: &Game,
    plot: PlotId,
    kind: DistrictKind,
    base: Yields,
) -> Yields {
    let Some(owner) = g
        .board
        .get(plot)
        .and_then(|tile| tile.owner)
        .and_then(|id| g.players.get(id))
    else {
        return base;
    };
    district_adjacency_with_sources(r, g, plot, kind, base, None, &trait_check(r, owner))
}

pub(crate) fn district_adjacency_with_sources(
    r: &Ruleset,
    g: &Game,
    plot: PlotId,
    kind: DistrictKind,
    base: Yields,
    sources: Option<crate::query::district_adjacency::OrdinaryAdjacency>,
    has: &impl Fn(Trait) -> bool,
) -> Yields {
    let Some(t) = g.board.get(plot) else {
        return base;
    };
    let fam = family(r, kind);
    let mut out = base;
    if has(Trait::MonasteriesKing) && fam == DistrictKind::HolySite && t.river {
        out.faith += 200;
    }
    if fam == DistrictKind::HolySite
        && t.district
            .and_then(|id| g.districts.get(id))
            .is_some_and(|d| {
                crate::production::district_operational(d)
                    && d.building_operational(BuildingKind::StaveChurch)
            })
    {
        out.faith += 100
            * g.board
                .neighbors(plot)
                .iter()
                .filter(|id| {
                    g.board
                        .get(**id)
                        .is_some_and(|t| t.feature == Some(Feature::Woods))
                })
                .count() as i32;
    }
    if has(Trait::Metanoia)
        && matches!(
            fam,
            DistrictKind::HolySite | DistrictKind::EntertainmentComplex
        )
    {
        let farms = g
            .board
            .neighbors(plot)
            .iter()
            .filter(|id| {
                g.board.get(**id).is_some_and(|t| {
                    t.improvement
                        .as_ref()
                        .is_some_and(|i| i.kind == ImprovementKind::Farm && !i.pillaged)
                })
            })
            .count() as i32;
        if fam == DistrictKind::HolySite {
            out.faith += farms * 100;
            out.culture += out.faith;
        } else {
            out.faith += farms * 100;
        }
    }
    if has(Trait::LithuanianUnion) && fam == DistrictKind::HolySite {
        out.faith = out.faith.saturating_add(sources.map_or_else(
            || {
                50 * g
                    .board
                    .neighbors(plot)
                    .iter()
                    .filter(|id| g.board.get(**id).is_some_and(|t| t.district.is_some()))
                    .count() as i32
            },
            |s| (s.districts_for_major_bonus * 100).saturating_sub(s.district_amount),
        ));
    }
    if kind == DistrictKind::Oppidum {
        let ns: Vec<_> = g
            .board
            .neighbors(plot)
            .into_iter()
            .filter_map(|id| g.board.get(id))
            .collect();
        let mines = ns
            .iter()
            .filter(|t| {
                t.improvement
                    .as_ref()
                    .is_some_and(|i| i.kind == ImprovementKind::Mine && !i.pillaged)
            })
            .count() as i32;
        let quarries = ns
            .iter()
            .filter(|t| {
                t.improvement
                    .as_ref()
                    .is_some_and(|i| i.kind == ImprovementKind::Quarry && !i.pillaged)
            })
            .count() as i32;
        let strategic = ns
            .iter()
            .filter(|t| {
                t.resource
                    .and_then(|k| r.resources.get(k))
                    .is_some_and(|d| d.class == ResourceClass::Strategic)
            })
            .count() as i32;
        out = Yields {
            production: 200 * (quarries + strategic)
                + if has(Trait::Hallstatt) {
                    50 * mines
                } else {
                    50 * ns.iter().filter(|t| t.district.is_some()).count() as i32
                },
            ..Yields::ZERO
        };
        if let Some(def) = r.districts.get(kind) {
            out += def
                .adjacency
                .scale_percent(sources.map_or(0, |s| s.contribution));
        }
    }
    if kind == DistrictKind::Suguba {
        out.gold += 200
            * g.board
                .neighbors(plot)
                .iter()
                .filter(|id| {
                    g.board
                        .get(**id)
                        .and_then(|t| t.district)
                        .and_then(|id| g.districts.get(id))
                        .is_some_and(|d| family(r, d.kind) == DistrictKind::HolySite)
                })
                .count() as i32;
    }
    if kind == DistrictKind::Thanh {
        out.culture += 200
            * g.board
                .neighbors(plot)
                .iter()
                .filter(|id| g.board.get(**id).is_some_and(|t| t.district.is_some()))
                .count() as i32;
    }
    if kind == DistrictKind::RoyalNavyDockyard && !same_home_continent(g, t.owner.unwrap(), plot) {
        out.gold += 200;
    }
    if kind != DistrictKind::Oppidum && has(Trait::Hallstatt) {
        // Mines grant minor adjacency to every specialty district; ordinary district adjacency is removed.
        if let Some(def) = r.districts.get(kind) {
            let adjacent = g.board.neighbors(plot);
            let ordinary = sources.map_or_else(
                || {
                    50 * adjacent
                        .iter()
                        .filter(|id| g.board.get(**id).is_some_and(|t| t.district.is_some()))
                        .count() as i32
                },
                |s| s.district_amount,
            );
            let mines = adjacent
                .iter()
                .filter(|id| {
                    g.board.get(**id).is_some_and(|t| {
                        t.improvement
                            .as_ref()
                            .is_some_and(|i| i.kind == ImprovementKind::Mine && !i.pillaged)
                    })
                })
                .count() as i32;
            out += def
                .adjacency
                .scale_percent((50 * mines).saturating_sub(ordinary));
        }
    }
    out
}

pub fn production_percent(r: &Ruleset, g: &Game, id: CityId, item: &Production) -> i32 {
    if matches!(item, Production::Unit(_)) {
        return 0;
    }
    let Some(c) = g.cities.get(id) else { return 0 };
    let Some(p) = g.players.get(c.owner) else {
        return 0;
    };
    let mut n = 0;
    if (has(r, p, Trait::CitadelCivilization) || has(r, p, Trait::Bannockburn))
        && g.systems
            .civilization
            .players
            .get(&c.owner)
            .is_some_and(|s| s.bonus_until > g.turn)
    {
        n += 100;
    }
    if has(r, p, Trait::KandakeMeroe)
        && matches!(item, Production::District { .. })
        && g.board.neighbors(c.plot).iter().any(|id| {
            g.board.get(*id).is_some_and(|t| {
                t.improvement
                    .as_ref()
                    .is_some_and(|i| i.kind == ImprovementKind::NubianPyramid && !i.pillaged)
            })
        })
    {
        n += 20;
    }
    if has(r, p, Trait::GroteRivieren)
        && (matches!(item,Production::District{kind,..} if family(r, *kind)==DistrictKind::Dam)
            || matches!(item, Production::Building(kind) if crate::civilization::is_building(
                r, *kind, BuildingKind::FloodBarrier
            )))
    {
        n += 50;
    }
    if has(r, p, Trait::TreasureFleet)
        && matches!(item, Production::District { .. })
        && crate::geography::continent(g, c.plot)
            .zip(crate::geography::original_capital_continent(g, c.owner))
            .is_some_and(|(continent, home)| continent != home)
    {
        n += 25;
    }
    if has(r, p, Trait::WorkshopWorld)
        && matches!(item,Production::Building(k) if r.buildings.get(*k).is_some_and(|b|b.district==DistrictKind::IndustrialZone))
    {
        n += 20;
    }
    n += adjacent_city_river_production_percent(r, g, c, p, item);
    n += government_plaza_production_percent(r, g, c, p, item);
    n
}

pub(crate) fn adjacent_city_river_production_percent(
    r: &Ruleset,
    g: &Game,
    c: &crate::model::City,
    p: &Player,
    item: &Production,
) -> i32 {
    if !has(r, p, Trait::PearlDanube) {
        return 0;
    }
    let plot = match item {
        Production::District { plot, .. } => Some(*plot),
        Production::Building(k) => r.buildings.get(*k).and_then(|b| {
            c.districts
                .iter()
                .filter_map(|id| g.districts.get(*id))
                .find(|d| family(r, d.kind) == b.district)
                .map(|d| d.plot)
        }),
        _ => None,
    };
    50 * i32::from(plot.is_some_and(|plot| g.board.is_river_crossing(c.plot, plot)))
}

pub(crate) fn government_plaza_production_percent(
    r: &Ruleset,
    g: &Game,
    c: &crate::model::City,
    p: &Player,
    item: &Production,
) -> i32 {
    50 * i32::from(
        matches!(item, Production::District { .. })
            && has(r, p, Trait::FounderCarthage)
            && c.districts
                .iter()
                .filter_map(|id| g.districts.get(*id))
                .any(|d| {
                    d.kind == DistrictKind::GovernmentPlaza
                        && crate::production::district_operational(d)
                }),
    )
}

pub(crate) fn unique_housing_sources(
    evaluation: &mut crate::query::housing::HousingEvaluator<'_, '_>,
) {
    use crate::query::housing::{HousingEffect, HousingSource};
    let r = evaluation.rules;
    let g = evaluation.game;
    let c = evaluation.city;
    let Some(p) = g.players.get(c.owner) else {
        return;
    };
    if has(r, p, Trait::MonasteriesKing) {
        for d in c.districts.iter().filter_map(|id| g.districts.get(*id)) {
            if family(r, d.kind) == DistrictKind::HolySite
                && g.board.get(d.plot).is_some_and(|t| t.river)
            {
                evaluation.add(
                    HousingSource::TraitAtPlot(Trait::MonasteriesKing, d.plot),
                    HousingEffect::District {
                        amount: 2,
                        district: d,
                    },
                );
            }
        }
    }
    for &id in &c.territory {
        if let Some(improvement) = g.board.get(id).and_then(|t| t.improvement.as_ref())
            && !improvement.pillaged
            && match improvement.kind {
                ImprovementKind::Stepwell => p.technologies.contains(&TechnologyId::Sanitation),
                ImprovementKind::Mekewap => p.civics.contains(&CivicId::CivilService),
                ImprovementKind::Kampung => p.technologies.contains(&TechnologyId::MassProduction),
                _ => false,
            }
        {
            evaluation.add(
                HousingSource::UniqueImprovement(id, improvement.kind),
                HousingEffect::Flat(1),
            );
        }
    }
}
pub fn housing(r: &Ruleset, g: &Game, id: CityId) -> i32 {
    crate::query::housing::subset_whole(r, g, id, unique_housing_sources)
}
pub fn amenities(r: &Ruleset, g: &Game, id: CityId) -> i32 {
    let Some(c) = g.cities.get(id) else { return 0 };
    let Some(p) = g.players.get(c.owner) else {
        return 0;
    };
    let mut n = i32::from(foreign_founded_bombard_city(r, g, id));
    if has(r, p, Trait::Emancipation) {
        n += 2 * c
            .districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .filter(|d| {
                crate::production::district_operational(d)
                    && family(r, d.kind) == DistrictKind::IndustrialZone
            })
            .count() as i32;
    }
    if matches!(
        c.production,
        Some(Production::Project(
            ProjectKind::Carnival | ProjectKind::WaterCarnival
        ))
    ) {
        n += 1;
    }
    if has(r, p, Trait::GrandBarays)
        && c.districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .any(|d| {
                crate::production::district_operational(d)
                    && family(r, d.kind) == DistrictKind::Aqueduct
            })
    {
        n += 1;
    }
    if has(r, p, Trait::GreatNusantara)
        && c.districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .any(|d| {
                crate::production::district_operational(d)
                    && family(r, d.kind) == DistrictKind::EntertainmentComplex
                    && coastal(g, d.plot)
            })
    {
        n += 1;
    }
    if has(r, p, Trait::Dharma) {
        n += crate::religion::represented_religions(g, c).count() as i32;
    }
    n
}

/// Tourism derived from unique improvement yields, independent of the Great Work subsystem.
pub fn improvement_tourism(g: &Game, id: PlotId) -> i32 {
    let Some(t) = g.board.get(id) else { return 0 };
    let Some(i) = t.improvement.as_ref().filter(|i| !i.pillaged) else {
        return 0;
    };
    let Some(p) = t.owner.and_then(|id| g.players.get(id)) else {
        return 0;
    };
    if !p.technologies.contains(&TechnologyId::Flight) {
        return 0;
    }
    let ns: Vec<_> = g
        .board
        .neighbors(id)
        .into_iter()
        .filter_map(|id| g.board.get(id))
        .collect();
    let adjacent = |kind: ImprovementKind| {
        ns.iter()
            .filter(|t| {
                t.improvement
                    .as_ref()
                    .is_some_and(|i| !i.pillaged && i.kind == kind)
            })
            .count() as i32
    };
    let districts = |kind: DistrictKind| {
        ns.iter()
            .filter_map(|t| t.district)
            .filter_map(|id| g.districts.get(id))
            .filter(|d| d.kind == kind && crate::production::district_operational(d))
            .count() as i32
    };
    let amount = match i.kind {
        ImprovementKind::Sphinx => {
            1 + i32::from(t.feature == Some(Feature::Floodplains))
                + i32::from(p.civics.contains(&CivicId::NaturalHistory))
        }
        ImprovementKind::GreatWall => {
            if p.technologies.contains(&TechnologyId::Castles) {
                2 * adjacent(ImprovementKind::GreatWall)
            } else {
                0
            }
        }
        ImprovementKind::Chateau => 2 + 2 * ns.iter().filter(|t| t.wonder.is_some()).count() as i32,
        ImprovementKind::Pairidaeza => {
            1 + districts(DistrictKind::HolySite)
                + districts(DistrictKind::Lavra)
                + districts(DistrictKind::TheaterSquare)
                + districts(DistrictKind::Acropolis)
                + i32::from(p.civics.contains(&CivicId::DiplomaticService))
        }
        ImprovementKind::GolfCourse => {
            districts(DistrictKind::CityCenter)
                + districts(DistrictKind::EntertainmentComplex)
                + districts(DistrictKind::StreetCarnival)
                + districts(DistrictKind::Hippodrome)
        }
        ImprovementKind::Ziggurat => {
            i32::from(t.river) + i32::from(p.civics.contains(&CivicId::NaturalHistory))
        }
        ImprovementKind::IceHockeyRink => ns
            .iter()
            .filter(|t| matches!(t.terrain, Terrain::Tundra | Terrain::Snow))
            .count() as i32,
        ImprovementKind::RockHewnChurch => {
            1 + ns
                .iter()
                .filter(|t| t.hills || t.terrain == Terrain::Mountain)
                .count() as i32
        }
        ImprovementKind::Kurgan => {
            1 + adjacent(ImprovementKind::Pasture)
                * (if p.technologies.contains(&TechnologyId::Stirrups) {
                    2
                } else {
                    1
                })
        }
        ImprovementKind::Kampung => ns
            .iter()
            .filter(|t| {
                t.resource.is_some_and(|key| {
                    matches!(
                        key,
                        ResourceKind::Fish
                            | ResourceKind::Crabs
                            | ResourceKind::Whales
                            | ResourceKind::Pearls
                            | ResourceKind::Turtles
                            | ResourceKind::Amber
                    )
                })
            })
            .count() as i32,
        _ => 0,
    };
    amount * 100
}

pub fn resource_accumulation_bonus(
    r: &Ruleset,
    g: &Game,
    actor: PlayerId,
    key: ResourceKind,
    plot: PlotId,
    base: i32,
) -> i32 {
    let Some(p) = g.players.get(actor) else {
        return 0;
    };
    let mut n = 0;
    if has(r, p, Trait::WorkshopWorld) && matches!(key, ResourceKind::Iron | ResourceKind::Coal) {
        n += 2;
    }
    if has(r, p, Trait::LastBestWest)
        && g.board
            .get(plot)
            .is_some_and(|t| matches!(t.terrain, Terrain::Tundra | Terrain::Snow))
    {
        n += base;
    }
    n
}

pub fn validate_improvement(
    r: &Ruleset,
    g: &Game,
    actor: PlayerId,
    plot: PlotId,
    kind: ImprovementKind,
) -> Result<(), String> {
    crate::engine::workers::placement_truth(r, g, actor, plot, kind).map_err(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        civilization::traits::contextual_plot_yields,
        hex::Board,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn contextual_plot_yields_apply_authored_civilization_and_leader_traits() {
        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let owner = game.active_player;
        let player = game.players.get_mut(owner).unwrap();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        player.leader = Some(LeaderKind::Trajan);
        let stock = rules.clone();
        rules
            .civilizations
            .get_mut(CivilizationKind::Rome)
            .unwrap()
            .abilities
            .push(Ability::Rule(Trait::ArrivalHapi));
        rules
            .leaders
            .get_mut(LeaderKind::Trajan)
            .unwrap()
            .abilities
            .extend([
                Ability::Rule(Trait::Magnificences),
                Ability::Rule(Trait::ArrivalHapi),
            ]);

        game.board = Board::new(2, 3, true, Plot::default());
        let tile = PlotId(0);
        *game.board.get_mut(tile).unwrap() = Plot {
            owner: Some(owner),
            feature: Some(Feature::Floodplains),
            resource: Some(ResourceKind::Wine),
            improvement: Some(Improvement {
                kind: ImprovementKind::Farm,
                pillaged: false,
            }),
            ..Plot::default()
        };
        let other = PlotId(1);
        game.board.get_mut(other).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::Chateau,
            pillaged: false,
        });

        let city = City {
            owner,
            territory: [tile].into(),
            ..City::default()
        };
        let city_id = game.cities.insert(city);
        let city = game.cities.get(city_id).unwrap();

        for (pillaged, expected) in [(false, y(1, 0, 0, 0, 3, 0)), (true, y(1, 0, 0, 0, 1, 0))] {
            game.board
                .get_mut(other)
                .unwrap()
                .improvement
                .as_mut()
                .unwrap()
                .pillaged = pillaged;
            assert_eq!(plot_yields(&rules, &game, tile), expected);
            assert_eq!(contextual_plot_yields(&rules, &game, tile), expected);
            let stock_yields =
                crate::query::worked_plot_yields_for_city(&stock, &game, city_id, city, None)(tile);
            let authored_yields =
                crate::query::worked_plot_yields_for_city(&rules, &game, city_id, city, None)(tile);
            assert_eq!(authored_yields, stock_yields + expected);
        }
    }

    #[test]
    fn prepared_city_yields_use_live_civilization_and_leader_rules() {
        use crate::civilization::traits;

        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let owner = game.active_player;
        let player = game.players.get_mut(owner).unwrap();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        player.leader = Some(LeaderKind::Trajan);
        game.systems.environment.eras.entry(owner).or_default().age =
            crate::environment::Age::Golden;

        let city = City {
            owner,
            population: 10,
            ..City::default()
        };
        let city_id = game.cities.insert(city.clone());
        let leader = rules.leaders.get_mut(LeaderKind::Trajan).unwrap();
        leader.abilities.push(Ability::Rule(Trait::Magnificent));
        let civ = rules.civilizations.get_mut(CivilizationKind::Rome).unwrap();
        civ.abilities.push(Ability::Rule(Trait::Yongle));

        for city in [&city, game.cities.get(city_id).unwrap()] {
            let prepared = CityYieldTraits::new(&rules, &game, city_id, city).unwrap();
            assert_eq!(
                traits::city_yields_with_traits(&prepared),
                y(0, 0, 20, 10, 10, 0)
            );
            assert_eq!(
                traits::city_yield_percent_by_type_with_traits(&prepared),
                Yields {
                    science: 15,
                    culture: 15,
                    ..Yields::ZERO
                }
            );
        }

        let leader = rules.leaders.get_mut(LeaderKind::Trajan).unwrap();
        leader
            .abilities
            .retain(|a| !matches!(a, Ability::Rule(Trait::Magnificent)));
        let prepared = CityYieldTraits::new(&rules, &game, city_id, &city).unwrap();
        assert_eq!(
            traits::city_yield_percent_by_type_with_traits(&prepared),
            Yields::ZERO
        );
    }
}
