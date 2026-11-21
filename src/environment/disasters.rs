use super::*;

/// Setup level for naturally scheduled disasters. The saved representation
/// matches the 0–4 setup scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
#[repr(u8)]
pub enum DisasterIntensity {
    Minimal = 0,
    Light = 1,
    #[default]
    Moderate = 2,
    Heavy = 3,
    Hyperreal = 4,
}

impl TryFrom<u8> for DisasterIntensity {
    type Error = &'static str;

    fn try_from(level: u8) -> Result<Self, Self::Error> {
        match level {
            0 => Ok(Self::Minimal),
            1 => Ok(Self::Light),
            2 => Ok(Self::Moderate),
            3 => Ok(Self::Heavy),
            4 => Ok(Self::Hyperreal),
            _ => Err("Disaster Intensity must be an integer from 0 to 4"),
        }
    }
}

impl From<DisasterIntensity> for u8 {
    fn from(intensity: DisasterIntensity) -> Self {
        intensity as Self
    }
}

impl std::str::FromStr for DisasterIntensity {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value
            .parse::<u8>()
            .map_err(|_| "Disaster Intensity must be an integer from 0 to 4")?
            .try_into()
    }
}

impl DisasterIntensity {
    pub(crate) fn is_moderate(&self) -> bool {
        *self == Self::Moderate
    }

    pub(super) fn base_chance(self) -> u32 {
        match self {
            Self::Minimal => 2,
            Self::Light => 5,
            Self::Moderate => 8,
            Self::Heavy => 12,
            Self::Hyperreal => 16,
        }
    }

    pub(super) fn roll_severity(self, rng: &mut crate::rng::Rng) -> u32 {
        let (mild, up_to_medium) = match self {
            Self::Minimal => (9, 11),
            Self::Light => (6, 10),
            // Preserve the original bounded draw for existing games.
            Self::Moderate => return rng.below(3).unwrap() + 1,
            Self::Heavy => (2, 6),
            Self::Hyperreal => (1, 4),
        };
        match rng.below(12).unwrap() {
            roll if roll < mild => 1,
            roll if roll < up_to_medium => 2,
            _ => 3,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActiveWeather {
    pub kind: DisasterKind,
    pub plot: PlotId,
    pub severity: u32,
    pub remaining: u32,
    pub direction: usize,
}
fn drought_terrain(plot: &Plot) -> bool {
    matches!(plot.terrain, Terrain::Grassland | Terrain::Plains)
}

fn drought_bare_flat(plot: &Plot) -> bool {
    drought_terrain(plot) && !plot.hills && plot.feature.is_none()
}
pub fn disaster_eligible(game: &Game, kind: DisasterKind, id: PlotId) -> bool {
    let Some(p) = game.board.get(id) else {
        return false;
    };
    match kind {
        DisasterKind::Flood => p.river || p.feature == Some(Feature::Floodplains),
        DisasterKind::Drought => {
            if !drought_bare_flat(p) || p.river {
                return false;
            }
            let mut dry_neighbors = 0;
            for neighbor in game
                .board
                .neighbors(id)
                .into_iter()
                .filter_map(|id| game.board.get(id))
            {
                if neighbor.river || query::is_water(neighbor) {
                    return false;
                }
                dry_neighbors += usize::from(drought_bare_flat(neighbor));
            }
            dry_neighbors >= 4
        }
        DisasterKind::Storm | DisasterKind::Hurricane => crate::query::is_water(p),
        DisasterKind::Volcano => game
            .systems
            .environment
            .hazards
            .get(&id)
            .is_some_and(|h| h.volcano),
        DisasterKind::ForestFire => {
            matches!(p.feature, Some(Feature::Woods | Feature::Rainforest))
                && game
                    .systems
                    .environment
                    .hazards
                    .get(&id)
                    .is_none_or(|h| h.fire_until <= game.turn)
        }
        DisasterKind::Blizzard => matches!(p.terrain, Terrain::Tundra | Terrain::Snow),
        DisasterKind::Sandstorm => p.terrain == Terrain::Desert,
        DisasterKind::Tornado => {
            matches!(p.terrain, Terrain::Grassland | Terrain::Plains) && !p.hills
        }
        DisasterKind::NuclearAccident => game
            .districts
            .iter()
            .any(|(_, d)| d.plot == id && d.buildings.is_unpillaged("nuclear_power_plant")),
    }
}
pub fn disaster_candidates(game: &Game) -> Vec<(DisasterKind, PlotId)> {
    let mut result = Vec::new();
    for id in game.board.ids() {
        for kind in [
            DisasterKind::Flood,
            DisasterKind::Drought,
            DisasterKind::Hurricane,
            DisasterKind::Volcano,
            DisasterKind::ForestFire,
            DisasterKind::Blizzard,
            DisasterKind::Sandstorm,
            DisasterKind::Tornado,
        ] {
            if disaster_eligible(game, kind, id) {
                let weight = if kind == DisasterKind::Volcano {
                    crate::geography::volcano_profile(game, id).map_or(1, |v| v.eruption_weight)
                } else {
                    1
                };
                for _ in 0..weight {
                    result.push((kind, id));
                }
            }
        }
    }
    result
}
/// Flood footprints follow a connected river/floodplain corridor; forest fires
/// follow connected woodland. Drought and moving weather use bounded adjacent footprints.
pub fn disaster_footprint(game: &Game, kind: DisasterKind, epicenter: PlotId) -> Vec<PlotId> {
    if kind == DisasterKind::Drought && !game.board.get(epicenter).is_some_and(drought_terrain) {
        return Vec::new();
    }
    let mut ids = BTreeSet::from([epicenter]);
    if matches!(kind, DisasterKind::Flood | DisasterKind::ForestFire) {
        let mut frontier = vec![epicenter];
        while let Some(id) = frontier.pop() {
            for n in game.board.neighbors(id) {
                if ids.len() >= 12 {
                    break;
                }
                let eligible = match kind {
                    DisasterKind::Flood => game
                        .board
                        .get(n)
                        .is_some_and(|p| p.river || p.feature == Some(Feature::Floodplains)),
                    _ => game.board.get(n).is_some_and(|p| {
                        matches!(p.feature, Some(Feature::Woods | Feature::Rainforest))
                    }),
                };
                if eligible && ids.insert(n) {
                    frontier.push(n);
                }
            }
        }
    } else {
        ids.extend(game.board.neighbors(epicenter));
    }
    ids.into_iter()
        .filter(|id| {
            game.board.get(*id).is_some_and(|p| match kind {
                DisasterKind::Flood => p.river || p.feature == Some(Feature::Floodplains),
                DisasterKind::Drought => drought_terrain(p),
                DisasterKind::ForestFire => {
                    matches!(p.feature, Some(Feature::Woods | Feature::Rainforest))
                }
                DisasterKind::Blizzard | DisasterKind::Sandstorm | DisasterKind::Tornado => {
                    !crate::query::is_water(p) && p.terrain != Terrain::Mountain
                }
                _ => true,
            })
        })
        .collect()
}
pub(super) fn advance_weather(rules: &Ruleset, game: &mut Game) {
    let fires: Vec<_> = game
        .systems
        .environment
        .hazards
        .iter()
        .filter(|(_, h)| h.fire_until > 0 && h.fire_until <= game.turn)
        .map(|(id, _)| *id)
        .collect();
    for id in fires {
        let h = game.systems.environment.hazards.get_mut(&id).unwrap();
        h.fire_until = 0;
        h.fertility.food += 100;
        h.fertility.production += 100;
    }
    let burning: BTreeSet<_> = game
        .systems
        .environment
        .hazards
        .iter()
        .filter(|(_, h)| h.fire_until > game.turn)
        .map(|(id, _)| *id)
        .collect();
    for (_, u) in game.units.iter_mut() {
        if burning.contains(&u.plot) {
            u.hp -= 20;
        }
    }
    let fallout: BTreeSet<_> = game
        .systems
        .environment
        .hazards
        .iter()
        .filter(|(_, h)| h.fallout_until > game.turn)
        .map(|(id, _)| *id)
        .collect();
    for (_, u) in game.units.iter_mut() {
        if fallout.contains(&u.plot) {
            u.hp -= 50;
        }
    }
    let dead: Vec<_> = game
        .units
        .iter()
        .filter_map(|(id, u)| (u.hp <= 0).then_some(id))
        .collect();
    for id in dead {
        crate::lifecycle::remove_unit(rules, game, id);
    }
    let weather = std::mem::take(&mut game.systems.environment.weather);
    for mut w in weather {
        if w.remaining == 0 {
            continue;
        }
        let neighbors = game.board.neighbors(w.plot);
        if let Some(next) = neighbors.get(w.direction % neighbors.len().max(1)) {
            w.plot = *next;
            // Hurricanes dissipate over land; other weather dissipates over water.
            let water = game.board.get(w.plot).is_some_and(crate::query::is_water);
            if water != (w.kind == DisasterKind::Hurricane) {
                continue;
            }
            resolve_disaster(rules, game, w.kind, w.plot, w.severity);
            w.remaining -= 1;
            if w.remaining > 0 {
                game.systems.environment.weather.push(w);
            }
        }
    }
}

pub fn flood_phase(level: u8) -> u8 {
    match level {
        1 => 2,
        2 => 3,
        _ => 5,
    }
}
pub fn submerge_phase(level: u8) -> u8 {
    match level {
        1 => 4,
        2 => 6,
        _ => 7,
    }
}
pub fn deforestation_percent(game: &Game) -> i32 {
    use crate::model::OriginalVegetation;
    let (initial, removed) =
        game.board
            .plots
            .iter()
            .fold((0u32, 0u32), |(initial, removed), tile| {
                match tile.original_vegetation {
                    OriginalVegetation::Absent => (initial, removed),
                    OriginalVegetation::Intact(_) => (initial + 1, removed),
                    OriginalVegetation::Removed(_) => (initial + 1, removed + 1),
                }
            });
    let cleared = removed.saturating_mul(100) / initial.max(1);
    match cleared {
        0..=9 => 80,
        10..=24 => 100,
        25..=39 => 110,
        40..=49 => 130,
        _ => 150,
    }
}
pub fn climate_phase_for_emissions(game: &Game) -> u8 {
    let per = if game.systems.environment.co2_per_point <= 0 {
        1_000_000
    } else {
        game.systems.environment.co2_per_point
    };
    let points = i64::from(game.world.co2.max(0)) * i64::from(deforestation_percent(game))
        / 100
        / i64::from(per);
    points.saturating_sub(1).clamp(0, 7) as u8
}
/// Barriers reclaim flooded land immediately; permanently submerged tiles remain sea.
pub fn reconcile_barriers(game: &mut Game) {
    let protected: Vec<_> = game
        .cities
        .iter()
        .filter(|(cid, _)| buildings(game, *cid).any(|b| b == "flood_barrier"))
        .flat_map(|(_, c)| c.territory.iter().copied())
        .collect();
    for plot in protected {
        if let Some(h) = game.systems.environment.hazards.get_mut(&plot)
            && !h.submerged
        {
            h.flooded = false;
        }
    }
}

pub fn has_fallout(game: &Game, plot: PlotId) -> bool {
    game.systems
        .environment
        .hazards
        .get(&plot)
        .is_some_and(|h| h.fallout_until > game.turn)
}
pub fn clear_fallout(game: &mut Game, plot: PlotId) {
    if let Some(h) = game.systems.environment.hazards.get_mut(&plot) {
        h.fallout_until = 0;
    }
}

pub(crate) fn drought_at(game: &Game, plot: PlotId) -> bool {
    game.systems
        .environment
        .hazards
        .get(&plot)
        .is_some_and(|h| h.drought_active(game.turn))
}

pub(crate) fn known_drought_at(view: &crate::visibility::Observation, plot: PlotId) -> bool {
    view.domains
        .environment
        .as_ref()
        .and_then(|environment| environment.known_hazards.get(&plot))
        .is_some_and(|h| h.drought_active(view.turn))
}

pub(crate) fn drought_affects_improvement(kind: &str) -> bool {
    matches!(
        kind,
        "farm"
            | "camp"
            | "plantation"
            | "pasture"
            | "mekewap"
            | "outback_station"
            | "cahokia_mounds"
            | "terrace_farm"
            | "hacienda"
    )
}

pub fn drought_food_protected(game: &Game, plot: PlotId) -> bool {
    let Some(tile) = game.board.get(plot) else {
        return false;
    };
    if matches!(
        tile.feature,
        Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
    ) || tile
        .improvement
        .as_ref()
        .is_some_and(|i| i.kind == "stepwell" && !i.pillaged)
    {
        return true;
    }
    game.cities.iter().any(|(city, c)| {
        tile.owner == Some(c.owner)
            && c.territory.contains(&plot)
            && game.districts.iter().any(|(_, d)| {
                d.city == city
                    && matches!(d.kind.as_str(), "aqueduct" | "bath" | "dam")
                    && crate::production::district_operational(d)
            })
    })
}
pub fn flood_at(game: &Game, plot: PlotId) -> bool {
    game.systems
        .environment
        .hazards
        .get(&plot)
        .is_some_and(|h| h.flooded && !h.submerged)
        && !game.cities.iter().any(|(city, c)| {
            c.territory.contains(&plot) && buildings(game, city).any(|b| b == "flood_barrier")
        })
}

/// Connected river/floodplain corridor, with deterministic fallback for custom
/// maps that expose the coarse `Plot.river` flag instead of named river IDs.
pub fn river_corridor(game: &Game, start: PlotId) -> BTreeSet<PlotId> {
    let mut found = BTreeSet::from([start]);
    let mut queue = vec![start];
    while let Some(plot) = queue.pop() {
        for next in game.board.neighbors(plot) {
            if game
                .board
                .get(next)
                .is_some_and(|p| p.river || p.feature == Some(Feature::Floodplains))
                && found.insert(next)
            {
                queue.push(next);
            }
        }
    }
    found
}
pub fn river_flood_protection(game: &Game, plot: PlotId) -> (bool, bool) {
    let corridor = river_corridor(game, plot);
    let dam = game.districts.iter().any(|(_, d)| {
        d.kind == "dam" && crate::production::district_operational(d) && corridor.contains(&d.plot)
    });
    let bath = game.board.ids().any(|id| {
        corridor.contains(&id)
            && game
                .board
                .get(id)
                .is_some_and(|p| p.wonder.as_deref() == Some("great_bath"))
    });
    (dam, bath)
}
