//! Contextual civilization economy rules.
use super::*;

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
    let mut out = Yields::ZERO;
    let ns = g.board.neighbors(id);
    let neighbors: Vec<_> = ns.iter().filter_map(|id| g.board.get(*id)).collect();
    let adjacent_improvement = |kind: &str| {
        neighbors
            .iter()
            .filter(|t| {
                t.improvement
                    .as_ref()
                    .is_some_and(|i| !i.pillaged && i.kind == kind)
            })
            .count() as i32
    };
    let adjacent_district = |kind: &str| {
        neighbors
            .iter()
            .filter_map(|t| t.district)
            .filter_map(|id| g.districts.get(id))
            .filter(|d| crate::production::district_operational(d) && family(r, &d.kind) == kind)
            .count() as i32
    };
    if has(r, p, Trait::ArrivalHapi)
        && t.feature == Some(Feature::Floodplains)
        && t.resource.is_some()
    {
        out += y(1, 0, 0, 0, 1, 0);
    }
    if has(r, p, Trait::LastBestWest) && t.terrain == Terrain::Snow {
        out += match t
            .improvement
            .as_ref()
            .filter(|i| !i.pillaged)
            .map(|i| i.kind.as_str())
        {
            Some("farm" | "camp") => y(2, 0, 0, 0, 0, 0),
            Some("mine" | "lumber_mill") => y(0, 2, 0, 0, 0, 0),
            _ => Yields::ZERO,
        };
    }
    if has(r, p, Trait::Magnificences)
        && t.resource
            .as_ref()
            .and_then(|k| r.resources.get(k))
            .is_some_and(|d| d.class == ResourceClass::Luxury)
        && t.improvement.as_ref().is_some_and(|i| !i.pillaged)
        && (adjacent_district("theater_square") > 0 || adjacent_improvement("chateau") > 0)
    {
        out.culture += 200;
    }
    if let Some(c) = g
        .cities
        .iter()
        .find(|(_, c)| c.owner == owner && c.territory.contains(&id))
        .map(|(_, c)| c)
        && city_building(g, c, "palgum")
        && (t.river || crate::geography::freshwater(g, id))
    {
        out.food += 100;
    }
    if let Some(i) = t.improvement.as_ref().filter(|i| !i.pillaged) {
        if has(r, p, Trait::Mayab) && i.kind == "farm" {
            out.production += 100
                * neighbors
                    .iter()
                    .filter_map(|t| t.district)
                    .filter_map(|id| g.districts.get(id))
                    .filter(|d| {
                        d.kind == "observatory" && crate::production::district_operational(d)
                    })
                    .count() as i32;
        }
        if has(r, p, Trait::TaSeti)
            && i.kind == "mine"
            && let Some(d) = t.resource.as_ref().and_then(|k| r.resources.get(k))
        {
            out += match d.class {
                ResourceClass::Strategic => y(0, 1, 0, 0, 0, 0),
                ResourceClass::Bonus | ResourceClass::Luxury => y(0, 0, 2, 0, 0, 0),
            };
        }
        if has(r, p, Trait::GrandBarays) && i.kind == "farm" {
            out += y(
                2 * i32::from(adjacent_district("aqueduct") > 0),
                0,
                0,
                0,
                0,
                i32::from(adjacent_district("holy_site") > 0),
            );
        }

        match i.kind.as_str() {
            "terrace_farm" => {
                out += y(
                    neighbors
                        .iter()
                        .filter(|t| t.terrain == Terrain::Mountain)
                        .count() as i32,
                    0,
                    0,
                    0,
                    0,
                    0,
                );
                let water = if adjacent_district("aqueduct") > 0 {
                    2 * adjacent_district("aqueduct")
                } else {
                    i32::from(t.river || neighbors.iter().any(|t| t.terrain == Terrain::Coast))
                };
                let farms = adjacent_improvement("terrace_farm") + adjacent_improvement("farm");
                out += y(
                    if p.technologies.contains("replaceable_parts") {
                        farms
                    } else if p.civics.contains("feudalism") {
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
            "outback_station" => {
                out += y(
                    adjacent_improvement("pasture"),
                    if p.technologies.contains("steam_power") {
                        adjacent_improvement("outback_station") / 2
                    } else {
                        0
                    },
                    0,
                    0,
                    0,
                    0,
                );
                if p.civics.contains("rapid_deployment") {
                    out.food += adjacent_improvement("outback_station") / 2 * 100;
                }
            }
            "hacienda" => {
                let plantations = adjacent_improvement("plantation");
                let haciendas = adjacent_improvement("hacienda");
                out += y(
                    if p.technologies.contains("replaceable_parts") {
                        plantations
                    } else {
                        plantations / 2
                    },
                    if p.civics.contains("rapid_deployment") {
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
            "plantation" => {
                let n = adjacent_improvement("hacienda");
                out.production += 100
                    * if p.civics.contains("rapid_deployment") {
                        n
                    } else {
                        n / 2
                    };
            }
            "great_wall" => {
                out += y(
                    0,
                    0,
                    2 * adjacent_improvement("great_wall"),
                    0,
                    if p.technologies.contains("castles") {
                        2 * adjacent_improvement("great_wall")
                    } else {
                        0
                    },
                    0,
                );
            }
            "mekewap" => {
                let bonus = neighbors
                    .iter()
                    .filter(|t| {
                        t.resource
                            .as_ref()
                            .and_then(|k| r.resources.get(k))
                            .is_some_and(|d| d.class == ResourceClass::Bonus)
                    })
                    .count() as i32;
                let luxury = neighbors
                    .iter()
                    .filter(|t| {
                        t.resource
                            .as_ref()
                            .and_then(|k| r.resources.get(k))
                            .is_some_and(|d| d.class == ResourceClass::Luxury)
                    })
                    .count() as i32;
                out += y(
                    if p.civics.contains("conservation") {
                        bonus
                    } else {
                        bonus / 2
                    },
                    i32::from(p.civics.contains("civil_service")),
                    i32::from(luxury > 0)
                        + if p.technologies.contains("cartography") {
                            2 * luxury
                        } else {
                            0
                        },
                    0,
                    0,
                    0,
                );
            }
            "sphinx" => {
                out += y(
                    0,
                    0,
                    0,
                    0,
                    i32::from(t.feature == Some(Feature::Floodplains))
                        + i32::from(p.civics.contains("natural_history")),
                    2 * i32::from(neighbors.iter().any(|t| t.wonder.is_some())),
                );
            }
            "rock_hewn_church" => {
                out += y(
                    0,
                    0,
                    0,
                    0,
                    0,
                    neighbors
                        .iter()
                        .filter(|t| t.hills || t.terrain == Terrain::Mountain)
                        .count() as i32,
                );
            }
            "chateau" => {
                out += y(
                    0,
                    0,
                    if t.river { 2 } else { 0 },
                    0,
                    neighbors.iter().filter(|t| t.wonder.is_some()).count() as i32
                        * (if p.technologies.contains("flight") {
                            2
                        } else {
                            1
                        }),
                    0,
                );
            }
            "stepwell" => {
                out += y(
                    i32::from(adjacent_improvement("farm") > 0)
                        + i32::from(p.civics.contains("professional_sports")),
                    0,
                    0,
                    0,
                    0,
                    i32::from(adjacent_district("holy_site") > 0)
                        + i32::from(p.civics.contains("feudalism")),
                );
            }
            "kampung" => {
                out += y(
                    adjacent_improvement("fishing_boats"),
                    i32::from(p.civics.contains("civil_engineering")),
                    0,
                    0,
                    0,
                    0,
                );
            }
            "polder" => {
                let n = adjacent_improvement("polder");
                out += y(
                    n * if p.technologies.contains("replaceable_parts") {
                        2
                    } else {
                        1
                    },
                    if p.technologies.contains("replaceable_parts") {
                        n
                    } else {
                        0
                    },
                    if p.civics.contains("civil_engineering") {
                        4
                    } else {
                        0
                    },
                    0,
                    0,
                    0,
                );
            }
            "nubian_pyramid" => {
                out += y(
                    i32::from(neighbors.iter().any(|t| t.city.is_some())),
                    adjacent_district("industrial_zone"),
                    adjacent_district("commercial_hub") + adjacent_district("harbor"),
                    adjacent_district("campus"),
                    adjacent_district("theater_square"),
                    adjacent_district("holy_site"),
                );
            }
            "pairidaeza" => {
                out += y(
                    0,
                    0,
                    adjacent_district("commercial_hub") + adjacent_district("city_center"),
                    0,
                    adjacent_district("holy_site")
                        + adjacent_district("theater_square")
                        + i32::from(p.civics.contains("diplomatic_service")),
                    0,
                );
            }
            "golf_course" => {
                out += y(
                    0,
                    0,
                    0,
                    0,
                    adjacent_district("city_center") + adjacent_district("entertainment_complex"),
                    0,
                );
            }
            "kurgan" => {
                out += y(
                    0,
                    0,
                    0,
                    0,
                    0,
                    adjacent_improvement("pasture")
                        * (if p.technologies.contains("stirrups") {
                            2
                        } else {
                            1
                        }),
                );
            }
            "mission" => {
                let foreign = !same_home_continent(g, owner, id);
                out += y(
                    i32::from(foreign),
                    i32::from(foreign),
                    0,
                    adjacent_district("campus")
                        + adjacent_district("holy_site")
                        + 2 * i32::from(p.civics.contains("cultural_heritage")),
                    0,
                    2 * i32::from(foreign),
                );
            }
            "ziggurat" => {
                out += y(
                    0,
                    0,
                    0,
                    0,
                    i32::from(t.river) + i32::from(p.civics.contains("natural_history")),
                    0,
                );
            }
            "ice_hockey_rink" => {
                let n = neighbors
                    .iter()
                    .filter(|t| matches!(t.terrain, Terrain::Tundra | Terrain::Snow))
                    .count() as i32;
                out += y(
                    if p.civics.contains("professional_sports") {
                        2
                    } else {
                        0
                    },
                    if p.civics.contains("professional_sports") {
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
    let Some(c) = g.cities.get(id) else {
        return Yields::ZERO;
    };
    let Some(p) = g.players.get(c.owner) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    if has(r, p, Trait::LastProphet)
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
    if has(r, p, Trait::AksumiteLegacy) {
        let mut copies = BTreeMap::<&str, i32>::new();
        for tile in c.territory.iter().filter_map(|id| g.board.get(*id)) {
            if let Some(key) = tile.resource.as_deref()
                && tile.improvement.as_ref().is_some_and(|i| {
                    !i.pillaged
                        && r.resources
                            .get(key)
                            .is_some_and(|d| d.improvement == i.kind)
                })
            {
                *copies.entry(key).or_default() += 1;
            }
        }
        out.faith += copies.values().map(|n| n * n * 100).sum::<i32>();
    }
    if has(r, p, Trait::Satyagraha) && p.capital == Some(id) {
        out.faith += 500
            * g.players
                .iter()
                .filter(|(other, q)| {
                    (*other == c.owner || p.met.contains(other))
                        && q.religion.is_some()
                        && !g
                            .players
                            .ids()
                            .any(|enemy| crate::systems::is_at_war(g, *other, enemy))
                })
                .count() as i32;
    }
    if has(r, p, Trait::SwanKing) {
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
        let fam = family(r, &d.kind);
        if has(r, p, Trait::GrandBarays) && fam == "aqueduct" {
            out += y(0, 0, 0, 0, 0, c.population as i32);
        }
        if d.building_operational("madrasa") {
            out.faith += crate::query::district_adjacency(r, g, d.plot, &d.kind).science;
        }
        if has(r, p, Trait::MonasteriesKing) && fam == "holy_site" {
            out.food += crate::query::district_adjacency(r, g, d.plot, &d.kind).faith;
        }
        if d.building_operational("tsikhe") && golden(g, c.owner) {
            out.faith += 400;
        }
        if d.building_operational("prasat") {
            out.culture += c.population as i32 * 50;
        }
    }
    out
}

pub fn city_percent(r: &Ruleset, g: &Game, id: CityId) -> Yields {
    let Some(c) = g.cities.get(id) else {
        return Yields::ZERO;
    };
    let Some(p) = g.players.get(c.owner) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    if has(r, p, Trait::ScottishEnlightenment) {
        let amenities = crate::query::amenities(r, g, id);
        let n = if amenities >= 5 {
            10
        } else if amenities >= 3 {
            5
        } else {
            0
        };
        out.science += n;
        out.production += n;
    }
    if has(r, p, Trait::EnumaAnuEnlil) {
        out.science -= 50;
    }
    if has(r, p, Trait::NdongoMatamba) {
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
    if has(r, p, Trait::Magnificent) && golden(g, c.owner) {
        out.science += 15;
        out.culture += 15;
    }
    if has(r, p, Trait::Hwarang)
        && let Some(gov) = p
            .governors
            .iter()
            .find(|gov| gov.city == Some(id) && gov.established_turn <= g.turn)
    {
        let n = 3 * (gov.promotions.len() + 1) as i32;
        out.science += n;
        out.culture += n;
    }
    if has(r, p, Trait::SurroundedGlory) {
        out.culture += 5 * g
            .players
            .iter()
            .filter(|(other, q)| {
                q.kind == PlayerKind::CityState
                    && crate::diplomacy::suzerain(g, *other) == Some(c.owner)
            })
            .count() as i32;
    }
    if has(r, p, Trait::Toqui)
        && p.governors
            .iter()
            .any(|gov| gov.city == Some(id) && gov.established_turn <= g.turn)
    {
        let n = if c.founder == c.owner { 5 } else { 15 };
        out.production += n;
        out.culture += n;
    }
    if has(r, p, Trait::Righteousness)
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
    let Some(p) = g.players.get(actor) else {
        return false;
    };
    match item {
        Production::Building(k) => {
            has(r, p, Trait::SongsOfJeli)
                && r.buildings
                    .get(k)
                    .is_some_and(|d| d.district == "commercial_hub")
                || has(r, p, Trait::AksumiteLegacy) && k == "archaeological_museum"
        }
        Production::Unit(k) => {
            has(r, p, Trait::ExaltedGoddess)
                && r.units
                    .get(k.as_str())
                    .is_some_and(|d| d.domain == Domain::Sea)
                || has(r, p, Trait::AksumiteLegacy) && k.kind == "archaeologist"
                || has(r, p, Trait::Entrapment) && k.kind == "spy"
        }
        _ => false,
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
        && has(r, p, Trait::Righteousness)
        && matches!(item,Production::Building(k) if is_worship(k))
    {
        return 10;
    }
    city_purchase_percent(g, city)
}

pub(crate) fn city_purchase_percent(game: &Game, city: CityId) -> i32 {
    if game.cities.get(city).is_some_and(|city| {
        city.districts
            .iter()
            .filter_map(|id| game.districts.get(*id))
            .any(|d| d.kind == "suguba" && crate::production::district_operational(d))
    }) {
        80
    } else {
        100
    }
}

/// Unique building placement constraints shared by truth and observed construction.
pub fn building_placement(_r: &Ruleset, center: &Plot, kind: &str) -> Result<(), String> {
    if kind == "palgum" && !center.river {
        return Err("Palgum requires a city center adjacent to a river".into());
    }
    Ok(())
}

pub fn validate_district(
    r: &Ruleset,
    g: &Game,
    city: CityId,
    plot: PlotId,
    kind: &str,
) -> Result<(), String> {
    let c = g.cities.get(city).ok_or("unknown city")?;
    let p = g.players.get(c.owner).ok_or("unknown owner")?;
    let t = g.board.get(plot).ok_or("unknown tile")?;
    let fam = family(r, kind);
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
        && kind != "thanh"
        && !matches!(
            t.feature,
            Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
        )
    {
        return Err("Vietnam specialty districts require Woods, Rainforest, or Marsh".into());
    }
    if (kind == "seowon" || kind == "acropolis") && !t.hills {
        return Err("unique district requires hills".into());
    }
    if has(r, p, Trait::ReligiousConvert) && fam == "holy_site" {
        return Err("Mvemba cannot construct Holy Sites".into());
    }
    Ok(())
}

pub fn district_adjacency(r: &Ruleset, g: &Game, plot: PlotId, kind: &str, base: Yields) -> Yields {
    let Some(t) = g.board.get(plot) else {
        return base;
    };
    let Some(p) = t.owner.and_then(|id| g.players.get(id)) else {
        return base;
    };
    let fam = family(r, kind);
    let mut out = base;
    if has(r, p, Trait::MonasteriesKing) && fam == "holy_site" && t.river {
        out.faith += 200;
    }
    if fam == "holy_site"
        && t.district
            .and_then(|id| g.districts.get(id))
            .is_some_and(|d| {
                crate::production::district_operational(d) && d.building_operational("stave_church")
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
    if has(r, p, Trait::Metanoia) && matches!(fam, "holy_site" | "entertainment_complex") {
        let farms = g
            .board
            .neighbors(plot)
            .iter()
            .filter(|id| {
                g.board.get(**id).is_some_and(|t| {
                    t.improvement
                        .as_ref()
                        .is_some_and(|i| i.kind == "farm" && !i.pillaged)
                })
            })
            .count() as i32;
        if fam == "holy_site" {
            out.faith += farms * 100;
            out.culture += out.faith;
        } else {
            out.faith += farms * 100;
        }
    }
    if has(r, p, Trait::LithuanianUnion) && fam == "holy_site" {
        out.faith += 50
            * g.board
                .neighbors(plot)
                .iter()
                .filter(|id| g.board.get(**id).is_some_and(|t| t.district.is_some()))
                .count() as i32;
    }
    if kind == "oppidum" {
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
                    .is_some_and(|i| i.kind == "mine" && !i.pillaged)
            })
            .count() as i32;
        let quarries = ns
            .iter()
            .filter(|t| {
                t.improvement
                    .as_ref()
                    .is_some_and(|i| i.kind == "quarry" && !i.pillaged)
            })
            .count() as i32;
        let strategic = ns
            .iter()
            .filter(|t| {
                t.resource
                    .as_ref()
                    .and_then(|k| r.resources.get(k))
                    .is_some_and(|d| d.class == ResourceClass::Strategic)
            })
            .count() as i32;
        out = Yields {
            production: 200 * (quarries + strategic)
                + if has(r, p, Trait::Hallstatt) {
                    50 * mines
                } else {
                    50 * ns.iter().filter(|t| t.district.is_some()).count() as i32
                },
            ..Yields::ZERO
        };
    }
    if kind == "suguba" {
        out.gold += 200
            * g.board
                .neighbors(plot)
                .iter()
                .filter(|id| {
                    g.board
                        .get(**id)
                        .and_then(|t| t.district)
                        .and_then(|id| g.districts.get(id))
                        .is_some_and(|d| family(r, &d.kind) == "holy_site")
                })
                .count() as i32;
    }
    if kind == "thanh" {
        out.culture += 200
            * g.board
                .neighbors(plot)
                .iter()
                .filter(|id| g.board.get(**id).is_some_and(|t| t.district.is_some()))
                .count() as i32;
    }
    if kind == "royal_navy_dockyard" && !same_home_continent(g, t.owner.unwrap(), plot) {
        out.gold += 200;
    }
    if kind != "oppidum" && has(r, p, Trait::Hallstatt) {
        // Mines grant minor adjacency to every specialty district; ordinary district adjacency is removed.
        if let Some(def) = r.districts.get(kind) {
            let adjacent = g.board.neighbors(plot);
            let districts = adjacent
                .iter()
                .filter(|id| g.board.get(**id).is_some_and(|t| t.district.is_some()))
                .count() as i32;
            let mines = adjacent
                .iter()
                .filter(|id| {
                    g.board.get(**id).is_some_and(|t| {
                        t.improvement
                            .as_ref()
                            .is_some_and(|i| i.kind == "mine" && !i.pillaged)
                    })
                })
                .count() as i32;
            out += def.adjacency.scale_percent(50 * (mines - districts));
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
                    .is_some_and(|i| i.kind == "nubian_pyramid" && !i.pillaged)
            })
        })
    {
        n += 20;
    }
    if has(r, p, Trait::GroteRivieren)
        && matches!(item,Production::District{kind,..} if family(r,kind)=="dam")
    {
        n += 50;
    }
    if has(r, p, Trait::TreasureFleet)
        && matches!(item, Production::District { .. })
        && crate::geography::continent(g, c.plot)
            != crate::geography::original_capital_continent(g, c.owner)
    {
        n += 25;
    }
    if has(r, p, Trait::WorkshopWorld)
        && matches!(item,Production::Building(k) if r.buildings.get(k).is_some_and(|b|b.district=="industrial_zone"))
    {
        n += 20;
    }
    if has(r, p, Trait::PearlDanube) {
        let plot = match item {
            Production::District { plot, .. } => Some(*plot),
            Production::Building(k) => r
                .buildings
                .get(k)
                .and_then(|b| {
                    c.districts
                        .iter()
                        .filter_map(|id| g.districts.get(*id))
                        .find(|d| family(r, &d.kind) == b.district)
                })
                .map(|d| d.plot),
            _ => None,
        };
        if plot.is_some_and(|plot| g.board.is_river_crossing(c.plot, plot)) {
            n += 50;
        }
    }
    if has(r, p, Trait::FounderCarthage)
        && c.districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .any(|d| d.kind == "government_plaza" && crate::production::district_operational(d))
        && matches!(item, Production::District { .. })
    {
        n += 50;
    }
    n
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
            if family(r, &d.kind) == "holy_site" && g.board.get(d.plot).is_some_and(|t| t.river) {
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
            && match improvement.kind.as_str() {
                "stepwell" => p.technologies.contains("sanitation"),
                "mekewap" => p.civics.contains("civil_service"),
                "kampung" => p.technologies.contains("mass_production"),
                _ => false,
            }
        {
            evaluation.add(
                HousingSource::UniqueImprovement(id, &improvement.kind),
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
    let mut n = 0;
    if has(r, p, Trait::Emancipation) {
        n += 2 * c
            .districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .filter(|d| {
                crate::production::district_operational(d)
                    && family(r, &d.kind) == "industrial_zone"
            })
            .count() as i32;
    }
    if matches!(c.production.as_ref(),Some(Production::Project(kind)) if matches!(kind.as_str(),"carnival"|"water_carnival"))
    {
        n += 1;
    }
    if has(r, p, Trait::GrandBarays)
        && c.districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .any(|d| crate::production::district_operational(d) && family(r, &d.kind) == "aqueduct")
    {
        n += 1;
    }
    if has(r, p, Trait::GreatNusantara)
        && c.districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .any(|d| {
                crate::production::district_operational(d)
                    && family(r, &d.kind) == "entertainment_complex"
                    && coastal(g, d.plot)
            })
    {
        n += 1;
    }
    if has(r, p, Trait::Dharma) {
        n += c.religion_followers.values().filter(|n| **n > 0).count() as i32;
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
    if !p.technologies.contains("flight") {
        return 0;
    }
    let ns: Vec<_> = g
        .board
        .neighbors(id)
        .into_iter()
        .filter_map(|id| g.board.get(id))
        .collect();
    let adjacent = |kind: &str| {
        ns.iter()
            .filter(|t| {
                t.improvement
                    .as_ref()
                    .is_some_and(|i| !i.pillaged && i.kind == kind)
            })
            .count() as i32
    };
    let districts = |kind: &str| {
        ns.iter()
            .filter_map(|t| t.district)
            .filter_map(|id| g.districts.get(id))
            .filter(|d| d.kind == kind && crate::production::district_operational(d))
            .count() as i32
    };
    let amount = match i.kind.as_str() {
        "sphinx" => {
            1 + i32::from(t.feature == Some(Feature::Floodplains))
                + i32::from(p.civics.contains("natural_history"))
        }
        "great_wall" => {
            if p.technologies.contains("castles") {
                2 * adjacent("great_wall")
            } else {
                0
            }
        }
        "chateau" => 2 + 2 * ns.iter().filter(|t| t.wonder.is_some()).count() as i32,
        "pairidaeza" => {
            1 + districts("holy_site")
                + districts("lavra")
                + districts("theater_square")
                + districts("acropolis")
                + i32::from(p.civics.contains("diplomatic_service"))
        }
        "golf_course" => {
            districts("city_center")
                + districts("entertainment_complex")
                + districts("street_carnival")
                + districts("hippodrome")
        }
        "ziggurat" => i32::from(t.river) + i32::from(p.civics.contains("natural_history")),
        "ice_hockey_rink" => ns
            .iter()
            .filter(|t| matches!(t.terrain, Terrain::Tundra | Terrain::Snow))
            .count() as i32,
        "rock_hewn_church" => {
            1 + ns
                .iter()
                .filter(|t| t.hills || t.terrain == Terrain::Mountain)
                .count() as i32
        }
        "kurgan" => {
            1 + adjacent("pasture")
                * (if p.technologies.contains("stirrups") {
                    2
                } else {
                    1
                })
        }
        "kampung" => ns
            .iter()
            .filter(|t| {
                t.resource.as_ref().is_some_and(|key| {
                    matches!(
                        key.as_str(),
                        "fish" | "crabs" | "whales" | "pearls" | "turtles" | "amber"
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
    key: &str,
    plot: PlotId,
    base: i32,
) -> i32 {
    let Some(p) = g.players.get(actor) else {
        return 0;
    };
    let mut n = 0;
    if has(r, p, Trait::WorkshopWorld) && matches!(key, "iron" | "coal") {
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
    kind: &str,
) -> Result<(), String> {
    let t = g.board.get(plot).ok_or("unknown improvement tile")?;
    let ns: Vec<_> = g
        .board
        .neighbors(plot)
        .into_iter()
        .filter_map(|id| g.board.get(id))
        .collect();
    let adjacent = |kind: &str| {
        ns.iter()
            .any(|t| t.improvement.as_ref().is_some_and(|i| i.kind == kind))
    };
    let bonus_or_luxury = || {
        ns.iter().any(|t| {
            t.resource
                .as_ref()
                .and_then(|k| r.resources.get(k))
                .is_some_and(|d| matches!(d.class, ResourceClass::Bonus | ResourceClass::Luxury))
        })
    };
    let valid = match kind {
        "hacienda" => matches!(t.terrain, Terrain::Grassland | Terrain::Plains),
        "outback_station" => {
            matches!(t.terrain, Terrain::Grassland | Terrain::Plains) && !t.hills
                || t.terrain == Terrain::Desert
        }
        "terrace_farm" => {
            t.hills
                && matches!(
                    t.terrain,
                    Terrain::Grassland | Terrain::Plains | Terrain::Desert
                )
        }
        "stepwell" => !t.hills && !adjacent(kind),
        "kurgan" | "ziggurat" => !t.hills,
        "mekewap" => bonus_or_luxury() && !adjacent(kind),
        "sphinx" => t.terrain != Terrain::Snow && !adjacent(kind),
        "chateau" => bonus_or_luxury() && !adjacent(kind),
        "rock_hewn_church" => t.hills && !adjacent(kind),
        "pairidaeza" => !matches!(t.terrain, Terrain::Snow | Terrain::Tundra) && !adjacent(kind),
        "polder" => {
            matches!(t.terrain, Terrain::Coast)
                && ns
                    .iter()
                    .filter(|t| {
                        !matches!(
                            t.terrain,
                            Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                        )
                    })
                    .count()
                    >= 3
        }
        "kampung" => ns.iter().any(|t| {
            t.resource
                .as_ref()
                .and_then(|k| r.resources.get(k))
                .is_some_and(|d| d.improvement == "fishing_boats")
        }),
        "great_wall" => ns.iter().any(|t| t.owner != Some(actor)),
        "golf_course" | "ice_hockey_rink" => {
            let city = g
                .cities
                .iter()
                .find(|(_, c)| c.owner == actor && c.territory.contains(&plot))
                .map(|(_, c)| c);
            (kind != "golf_course" || t.terrain != Terrain::Desert)
                && city.is_some_and(|c| {
                    !c.territory
                        .iter()
                        .filter_map(|id| g.board.get(*id))
                        .any(|t| t.improvement.as_ref().is_some_and(|i| i.kind == kind))
                })
        }
        _ => true,
    };
    if valid {
        Ok(())
    } else {
        Err(format!("{kind} placement condition unmet"))
    }
}
