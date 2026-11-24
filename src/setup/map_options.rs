use super::{GameConfig, MapProfile, map_profiles::polar_radius};
use crate::{
    hex::Board,
    ids::PlotId,
    model::{Feature, Game, Plot, Terrain},
    query::{is_navigable_water, is_passable_land, is_water},
    rng::{Rng, mix_u64},
};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::BTreeSet, str::FromStr};

/// Controls how common hills and mountains are during map generation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorldAge {
    New,
    #[default]
    Standard,
    Old,
    Random,
}

impl WorldAge {
    pub(super) fn is_standard(&self) -> bool {
        *self == Self::Standard
    }

    fn chances(self, choice: usize) -> (u32, u32) {
        const OLD: (u32, u32) = (14, 3);
        const STANDARD: (u32, u32) = (23, STANDARD_MOUNTAIN_CHANCE);
        const NEW: (u32, u32) = (34, 10);
        match self {
            Self::New => NEW,
            Self::Standard => STANDARD,
            Self::Old => OLD,
            Self::Random => [OLD, STANDARD, NEW][choice],
        }
    }
}

impl FromStr for WorldAge {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "new" => Ok(Self::New),
            "standard" => Ok(Self::Standard),
            "old" => Ok(Self::Old),
            "random" => Ok(Self::Random),
            _ => Err("world age must be new, standard, old, or random"),
        }
    }
}

/// Controls how common woods, rainforest and marsh are during map generation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rainfall {
    Arid,
    #[default]
    Standard,
    Wet,
    Random,
}

impl Rainfall {
    pub(super) fn is_standard(&self) -> bool {
        *self == Self::Standard
    }

    fn chances(self, choice: usize) -> (u32, u32) {
        const ARID: (u32, u32) = (9, 0);
        const STANDARD: (u32, u32) = (22, 0);
        const WET: (u32, u32) = (40, 10);
        match self {
            Self::Arid => ARID,
            Self::Standard => STANDARD,
            Self::Wet => WET,
            Self::Random => [ARID, STANDARD, WET][choice],
        }
    }
}

impl FromStr for Rainfall {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "arid" => Ok(Self::Arid),
            "standard" => Ok(Self::Standard),
            "wet" => Ok(Self::Wet),
            "random" => Ok(Self::Random),
            _ => Err("rainfall must be arid, standard, wet, or random"),
        }
    }
}

/// Controls the distribution of Snow, Tundra and Desert during map generation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Temperature {
    Cold,
    #[default]
    Standard,
    Hot,
    Random,
}

impl Temperature {
    pub(super) fn is_standard(&self) -> bool {
        *self == Self::Standard
    }

    fn bands(self, choice: usize) -> (u64, u64, u32) {
        const COLD: (u64, u64, u32) = (77, 56, 8);
        const STANDARD: (u64, u64, u32) = (STANDARD_SNOW_LINE, 68, 18);
        const HOT: (u64, u64, u32) = (95, 80, 30);
        match self {
            Self::Cold => COLD,
            Self::Standard => STANDARD,
            Self::Hot => HOT,
            Self::Random => [COLD, STANDARD, HOT][choice],
        }
    }
}

impl FromStr for Temperature {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "cold" => Ok(Self::Cold),
            "standard" => Ok(Self::Standard),
            "hot" => Ok(Self::Hot),
            "random" => Ok(Self::Random),
            _ => Err("temperature must be cold, standard, hot, or random"),
        }
    }
}

pub(super) struct LatitudeProjection {
    profile: MapProfile,
    width: u32,
    height: u32,
}

impl LatitudeProjection {
    const CAP_RADIUS: u64 = 14;
    const EQUATOR_RADIUS: u64 = 81;

    pub(super) fn new(profile: MapProfile, width: u32, height: u32) -> Self {
        Self {
            profile,
            width,
            height,
        }
    }

    fn polar_radius(&self, id: PlotId) -> Option<u64> {
        (self.profile == MapProfile::TiltedAxis).then(|| {
            polar_radius(
                self.width,
                self.height,
                id.0 % self.width,
                id.0 / self.width,
            )
        })
    }

    fn polar_latitude(radius: u64) -> u64 {
        // Climate warms outward from the central polar cap to an equatorial
        // ring, then cools again towards the distant corners of the board.
        if radius <= Self::EQUATOR_RADIUS {
            100 - radius.saturating_sub(Self::CAP_RADIUS) * 100
                / (Self::EQUATOR_RADIUS - Self::CAP_RADIUS)
        } else {
            ((radius - Self::EQUATOR_RADIUS) * 100 / 53).min(100)
        }
    }

    fn latitude(&self, id: PlotId, span: u32) -> u64 {
        if let Some(radius) = self.polar_radius(id) {
            Self::polar_latitude(radius)
        } else {
            let row = i64::from(id.0 / self.width);
            (2 * row - i64::from(self.height - 1)).unsigned_abs() * 100 / u64::from(span)
        }
    }

    pub(super) fn reef_latitude(&self, id: PlotId) -> u64 {
        // Preserve the legacy cylindrical reef boundary at the first and last rows.
        self.latitude(id, self.height - 1)
    }

    fn tilted_axis_ice(&self, id: PlotId, snow_line: u64, terrain_roll: u32) -> bool {
        self.polar_radius(id).is_some_and(|radius| {
            radius <= Self::CAP_RADIUS
                || Self::polar_latitude(radius) > snow_line && terrain_roll < 55
        })
    }
}

const STANDARD_SNOW_LINE: u64 = 88;
const STANDARD_MOUNTAIN_CHANCE: u32 = 6;

pub(super) fn generate_terrain(
    board: &mut Board,
    mask: &[bool],
    config: &GameConfig,
    map: &mut Rng,
) -> u64 {
    // Keep the original map roll schedule tied to Standard Snow and Mountain
    // eligibility. A derived map RNG supplies the option picks and rolls for plots
    // where the original generator skipped elevation or vegetation.
    let mut extra = Rng::new(!map.state);
    let (hill_chance, mountain_chance) = config.world_age.chances(extra.below(3).unwrap() as usize);
    let (snow_line, tundra_line, desert_chance) =
        config.temperature.bands(extra.below(3).unwrap() as usize);
    let (forest_chance, marsh_chance) = config.rainfall.chances(extra.below(3).unwrap() as usize);
    let projection = LatitudeProjection::new(config.map_profile, board.width, board.height);
    for (i, (plot, &is_land)) in board.plots.iter_mut().zip(mask).enumerate() {
        let id = PlotId(i as u32);
        let terrain_roll = map.below(100).unwrap();
        if !is_land {
            plot.terrain = Terrain::Ocean;
            if projection.tilted_axis_ice(id, snow_line, terrain_roll) {
                plot.feature = Some(Feature::Ice);
            }
            continue;
        }
        let latitude = projection.latitude(id, board.height);
        let elevation_rng = if latitude <= STANDARD_SNOW_LINE {
            &mut *map
        } else {
            &mut extra
        };
        let hill_roll = elevation_rng.below(100).unwrap();
        let mountain_roll = elevation_rng.below(100).unwrap();
        let feature_rng =
            if latitude <= STANDARD_SNOW_LINE && mountain_roll >= STANDARD_MOUNTAIN_CHANCE {
                &mut *map
            } else {
                &mut extra
            };
        let feature_roll = feature_rng.below(100).unwrap();

        plot.terrain = if latitude > snow_line {
            Terrain::Snow
        } else if mountain_roll < mountain_chance {
            Terrain::Mountain
        } else if latitude > tundra_line {
            Terrain::Tundra
        } else if terrain_roll < desert_chance {
            Terrain::Desert
        } else if terrain_roll < 58 {
            Terrain::Plains
        } else {
            Terrain::Grassland
        };
        if matches!(plot.terrain, Terrain::Snow | Terrain::Mountain) {
            continue;
        }
        plot.hills = hill_roll < hill_chance;
        plot.feature = vegetation(plot, latitude, feature_roll, forest_chance, marsh_chance);
    }
    snow_line
}

fn vegetation(
    plot: &Plot,
    latitude: u64,
    roll: u32,
    forest_chance: u32,
    marsh_chance: u32,
) -> Option<Feature> {
    if roll < forest_chance {
        match plot.terrain {
            Terrain::Grassland | Terrain::Plains if latitude < 35 => Some(Feature::Rainforest),
            Terrain::Grassland | Terrain::Plains | Terrain::Tundra => Some(Feature::Woods),
            _ => None,
        }
    } else if roll < forest_chance + marsh_chance
        && !plot.hills
        && plot.terrain == Terrain::Grassland
    {
        Some(Feature::Marsh)
    } else {
        None
    }
}

pub(super) fn place_vegetation_on_stock_terrain(
    board: &mut Board,
    config: &GameConfig,
    temperature: Temperature,
    map: &mut Rng,
) -> u64 {
    let mut extra = Rng::new(!map.state);
    let (forest_chance, marsh_chance) = config.rainfall.chances(extra.below(3).unwrap() as usize);
    let projection = LatitudeProjection::new(config.map_profile, board.width, board.height);
    for (i, plot) in board.plots.iter_mut().enumerate() {
        if plot.feature.is_some()
            || !matches!(
                plot.terrain,
                Terrain::Grassland | Terrain::Plains | Terrain::Tundra
            )
        {
            continue;
        }
        let latitude = projection.latitude(PlotId(i as u32), board.height);
        let roll = map.below(100).unwrap();
        plot.feature = vegetation(plot, latitude, roll, forest_chance, marsh_chance);
    }
    // Polar sea ice still uses the approximate climate bands.
    temperature.bands(0).0
}

pub(super) fn place_polar_sea_ice(game: &mut Game, profile: MapProfile, snow_line: u64) {
    if !matches!(
        profile,
        MapProfile::Continents
            | MapProfile::ContinentsAndIslands
            | MapProfile::Pangaea
            | MapProfile::IslandPlates
            | MapProfile::Fractal
            | MapProfile::SplinteredFractal
            | MapProfile::Terra
            | MapProfile::SmallContinents
            | MapProfile::Primordial
    ) {
        return;
    }

    let board = &game.board;
    let projection = LatitudeProjection::new(profile, board.width, board.height);
    let seed = game.map_seed.unwrap_or(game.seed) ^ u64::from_be_bytes(*b"polarice");
    let mut candidates = Vec::new();
    for (index, tile) in board.plots.iter().enumerate() {
        let id = PlotId(index as u32);
        let latitude = projection.latitude(id, board.height - 1);
        if latitude <= snow_line || !is_water(tile) || tile.feature.is_some() {
            continue;
        }
        let rank = mix_u64(seed ^ u64::from(id.0));
        let chance = (20 + 3 * (latitude - snow_line)).min(90);
        if rank % 100 < chance
            && tile.resource.is_none()
            && tile.owner.is_none()
            && !crate::ordinary_content::is_lake(game, id)
        {
            candidates.push((Reverse(latitude), rank, id));
        }
    }
    candidates.sort_unstable();

    let mut reserved: BTreeSet<_> = game.units.iter().map(|(_, unit)| unit.plot).collect();
    let mut impassable_wonders = BTreeSet::new();
    for wonder in game.systems.geography.wonders.values() {
        reserved.extend(&wonder.tiles);
        if !crate::geography::definition(wonder.kind).passable {
            impassable_wonders.extend(&wonder.tiles);
        }
    }
    for (_, _, id) in candidates {
        if !reserved.contains(&id) && preserves_water_access(&game.board, id, &impassable_wonders) {
            game.board.get_mut(id).unwrap().feature = Some(Feature::Ice);
        }
    }
}

fn preserves_water_access(
    board: &Board,
    id: PlotId,
    impassable_wonders: &BTreeSet<PlotId>,
) -> bool {
    let geometry = board.geometry();
    let hex = geometry.hex(id).unwrap();
    let ring = std::array::from_fn(|direction| geometry.id_at(hex.neighbor(direction)));
    let water = ring.map(|plot| {
        plot.is_some_and(|plot| {
            is_navigable_water(board.get(plot).unwrap()) && !impassable_wonders.contains(&plot)
        })
    });
    let coast = std::array::from_fn(|i| {
        water[i] && board.get(ring[i].unwrap()).unwrap().terrain == Terrain::Coast
    });
    let freezing_coast = board.get(id).unwrap().terrain == Terrain::Coast;
    // One contiguous segment of open neighbors can route around the ice.
    // Check both sailing capabilities so a shallow channel stays connected.
    if !open_water_segment(water) || freezing_coast && !open_water_segment(coast) {
        return false;
    }
    let landing_water = if freezing_coast { coast } else { water };
    ring.into_iter().flatten().all(|land| {
        if !is_passable_land(board.get(land).unwrap()) || board.has_cliff(id, land) {
            return true;
        }
        ring.into_iter().zip(landing_water).any(|(plot, open)| {
            open && plot.is_some_and(|plot| {
                geometry.distance(plot, land) == Some(1) && !board.has_cliff(plot, land)
            })
        })
    })
}

fn open_water_segment(ring: [bool; 6]) -> bool {
    ring.contains(&true)
        && ring
            .into_iter()
            .zip(ring.into_iter().cycle().skip(1))
            .filter(|&(a, b)| a && !b)
            .count()
            <= 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_change_their_own_terrain_rolls() {
        let generate = |world_age, temperature, rainfall| {
            let config = GameConfig {
                world_age,
                temperature,
                rainfall,
                ..GameConfig::default()
            };
            let mut board = Board::new(40, 40, true, Plot::default());
            let mut map = Rng::new(1);
            generate_terrain(&mut board, &[true; 1600], &config, &mut map);
            (board.plots, map)
        };
        let (standard, standard_rng) = generate(
            WorldAge::Standard,
            Temperature::Standard,
            Rainfall::Standard,
        );
        let (new, new_rng) = generate(WorldAge::New, Temperature::Standard, Rainfall::Standard);
        let (old, old_rng) = generate(WorldAge::Old, Temperature::Standard, Rainfall::Standard);
        let (cold, cold_rng) = generate(WorldAge::Standard, Temperature::Cold, Rainfall::Standard);
        let (hot, hot_rng) = generate(WorldAge::Standard, Temperature::Hot, Rainfall::Standard);
        let (arid, arid_rng) = generate(WorldAge::Standard, Temperature::Standard, Rainfall::Arid);
        let (wet, wet_rng) = generate(WorldAge::Standard, Temperature::Standard, Rainfall::Wet);
        for rng in [new_rng, old_rng, cold_rng, hot_rng, arid_rng, wet_rng] {
            assert_eq!(rng, standard_rng);
        }

        let count = |plots: &[Plot], predicate: fn(&Plot) -> bool| {
            plots.iter().filter(|p| predicate(p)).count()
        };
        for predicate in [(|p: &Plot| p.hills) as fn(&Plot) -> bool, |p| {
            p.terrain == Terrain::Mountain
        }] {
            assert!(count(&old, predicate) < count(&standard, predicate));
            assert!(count(&standard, predicate) < count(&new, predicate));
        }
        for predicate in [
            (|p: &Plot| p.terrain == Terrain::Snow) as fn(&Plot) -> bool,
            |p| matches!(p.terrain, Terrain::Snow | Terrain::Tundra),
        ] {
            assert!(count(&hot, predicate) < count(&standard, predicate));
            assert!(count(&standard, predicate) < count(&cold, predicate));
        }
        let desert = |p: &Plot| p.terrain == Terrain::Desert;
        assert!(count(&cold, desert) < count(&standard, desert));
        assert!(count(&standard, desert) < count(&hot, desert));

        for feature in [Feature::Woods, Feature::Rainforest, Feature::Marsh] {
            let count =
                |plots: &[Plot]| plots.iter().filter(|p| p.feature == Some(feature)).count();
            assert!(count(&arid) <= count(&standard));
            assert!(count(&standard) < count(&wet));
        }
        for ((standard, arid), wet) in standard.iter().zip(&arid).zip(&wet) {
            assert_eq!(
                (standard.terrain, standard.hills),
                (arid.terrain, arid.hills)
            );
            assert_eq!((standard.terrain, standard.hills), (wet.terrain, wet.hills));
            if wet.feature == Some(Feature::Marsh) {
                assert_eq!(wet.terrain, Terrain::Grassland);
                assert!(!wet.hills);
            }
        }
    }
}
