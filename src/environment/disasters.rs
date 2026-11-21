use super::*;
use crate::hex::{Board, Hex, HexGeometry};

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

const STORM_MOVEMENT: u32 = 3;

#[derive(Clone, Copy)]
enum StormFootprint {
    Center,
    CrossTrack,
    Radius(i32),
}

#[derive(Clone, Copy)]
pub(super) struct StormProfile {
    name: &'static str,
    footprint: StormFootprint,
    pub(super) severe: bool,
}

impl DisasterKind {
    /// The player-facing name of this moving storm at the given simulator severity.
    pub fn storm_name(self, severity: u32) -> Option<&'static str> {
        self.storm_profile(severity).map(|profile| profile.name)
    }

    pub(super) fn storm_profile(self, severity: u32) -> Option<StormProfile> {
        use StormFootprint::*;

        let severe = severity >= 3;
        let (name, footprint) = match (self, severe) {
            (Self::Tornado, false) => ("Tornado Family", Center),
            (Self::Tornado, true) => ("Tornado Outbreak", CrossTrack),
            (Self::Blizzard, false) => ("Significant Blizzard", Radius(1)),
            (Self::Blizzard, true) => ("Crippling Blizzard", Radius(2)),
            (Self::Sandstorm, false) => ("Gradient Dust Storm", CrossTrack),
            (Self::Sandstorm, true) => ("Haboob Dust Storm", Radius(1)),
            (Self::Hurricane, false) => ("Category 4 Hurricane", Radius(1)),
            (Self::Hurricane, true) => ("Category 5 Hurricane", Radius(2)),
            _ => return None,
        };
        Some(StormProfile {
            name,
            footprint,
            severe,
        })
    }
}

pub(super) fn storm_step_seed(game: &Game, center: PlotId) -> u64 {
    let time_and_place = (u64::from(game.turn) << 32) | u64::from(center.0);
    mix_u64(game.seed ^ time_and_place)
}

pub(super) fn storm_direction(game: &Game, origin: PlotId) -> usize {
    (storm_step_seed(game, origin) % 6) as usize
}

impl StormProfile {
    fn add_footprint(
        self,
        geometry: HexGeometry,
        center: Hex,
        direction: usize,
        affected: &mut BTreeSet<PlotId>,
    ) {
        match self.footprint {
            StormFootprint::Center => affected.extend(geometry.id_at(center)),
            StormFootprint::CrossTrack => {
                let direction = direction % Hex::DIRECTIONS.len();
                affected.extend(
                    [
                        center,
                        center.neighbor(direction + 2),
                        center.neighbor(direction + 5),
                    ]
                    .into_iter()
                    .filter_map(|hex| geometry.id_at(hex)),
                );
            }
            StormFootprint::Radius(radius) => {
                for dq in -radius..=radius {
                    for dr in (-radius).max(-radius - dq)..=radius.min(radius - dq) {
                        affected.extend(geometry.id_at(Hex {
                            q: center.q + dq,
                            r: center.r + dr,
                        }));
                    }
                }
            }
        }
    }

    pub(super) fn footprint(self, game: &Game, origin: PlotId) -> Vec<PlotId> {
        let mut affected = BTreeSet::new();
        if let Some(center) = game.board.hex(origin) {
            self.add_footprint(
                game.board.geometry(),
                center,
                storm_direction(game, origin),
                &mut affected,
            );
        }
        affected.into_iter().collect()
    }

    pub(super) fn unit_damage(self, kind: DisasterKind, water: bool) -> i32 {
        match (kind, self.severe, water) {
            (DisasterKind::Hurricane, false, true) => 40,
            (DisasterKind::Hurricane, true, true) => 70,
            (_, true, _) => 50,
            _ => 0,
        }
    }

    pub(super) fn impact(
        self,
        kind: DisasterKind,
        tile: &Plot,
        seed: u64,
        id: PlotId,
    ) -> StormImpact {
        // Per-plot effects remain stable regardless of visitation and consume no RNG draws.
        let [improvement, destruction, district, food, production, ..] =
            mix_u64(seed.wrapping_add(u64::from(id.0) + 1)).to_le_bytes();
        let (food_odds, production_odds) = match kind {
            _ if !query::is_passable_land(tile) => (0, 0),
            DisasterKind::Blizzard if matches!(tile.terrain, Terrain::Snow | Terrain::Tundra) => {
                (if self.severe { 2 } else { 1 }, 0)
            }
            DisasterKind::Sandstorm => {
                if self.severe {
                    (2, 3)
                } else {
                    (1, 2)
                }
            }
            DisasterKind::Hurricane => {
                if self.severe {
                    (4, 1)
                } else {
                    (2, 0)
                }
            }
            _ => (0, 0),
        };
        StormImpact {
            pillage_improvement: self.severe || improvement % 8 < 5,
            destroy_improvement: self.severe && destruction % 8 < 3,
            pillage_district: district % 8 < if self.severe { 5 } else { 2 },
            food: if food % 8 < food_odds { 100 } else { 0 },
            production: if production % 8 < production_odds {
                100
            } else {
                0
            },
        }
    }
}

pub(super) struct StormImpact {
    pub(super) pillage_improvement: bool,
    pub(super) destroy_improvement: bool,
    pub(super) pillage_district: bool,
    pub(super) food: i32,
    pub(super) production: i32,
}

pub(super) fn credit_desertifiable_fertility(
    hazard: &mut HazardMetadata,
    food: i32,
    production: i32,
) {
    let credited_food = food.min(500i32.saturating_sub(hazard.fertility.food).max(0));
    let credited_production =
        production.min(500i32.saturating_sub(hazard.fertility.production).max(0));
    hazard.fertility.food += credited_food;
    hazard.fertility.production += credited_production;
    hazard.desertifiable_fertility.food += credited_food;
    hazard.desertifiable_fertility.production += credited_production;
}

#[derive(Clone, Copy)]
pub(super) struct Desertification {
    seed: u64,
    chance: u64,
}

impl Desertification {
    pub(super) fn new(game: &Game, epicenter: PlotId, climate_phase: u8) -> Self {
        const DESERTIFICATION_SALT: u64 = 0x0188_ac30_22bc_6496;
        Self {
            seed: storm_step_seed(game, epicenter) ^ DESERTIFICATION_SALT,
            chance: 15 * u64::from(climate_phase.saturating_sub(4).min(3)),
        }
    }

    pub(super) fn apply(self, hazard: &mut HazardMetadata, plot: PlotId) {
        let credits = hazard.desertifiable_fertility;
        // A separate per-plot hash keeps the roll stable without advancing any RNG stream.
        if credits != Yields::ZERO
            && mix_u64(self.seed.wrapping_add(u64::from(plot.0))) % 100 < self.chance
        {
            hazard.fertility.food = hazard.fertility.food.saturating_sub(credits.food);
            hazard.fertility.production = hazard
                .fertility
                .production
                .saturating_sub(credits.production);
            hazard.desertifiable_fertility = Yields::ZERO;
        }
    }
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
        DisasterKind::Flood => {
            floodplain(p) || (p.river && floodable_land(p) && !has_river_edge(&game.board, id))
        }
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
        DisasterKind::Storm => query::is_water(p),
        DisasterKind::Hurricane => p.terrain == Terrain::Ocean,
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
        DisasterKind::Tornado => matches!(p.terrain, Terrain::Grassland | Terrain::Plains),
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
/// Footprint at ordinary severity. Forest fires follow connected woodland,
/// while drought and moving weather use bounded footprints around the center.
pub fn disaster_footprint(game: &Game, kind: DisasterKind, epicenter: PlotId) -> Vec<PlotId> {
    if kind == DisasterKind::Flood {
        return river_flood(game, epicenter, 2).0;
    }
    if kind == DisasterKind::Drought && !game.board.get(epicenter).is_some_and(drought_terrain) {
        return Vec::new();
    }
    if let Some(storm) = kind.storm_profile(2) {
        return storm.footprint(game, epicenter);
    }
    let mut ids = BTreeSet::from([epicenter]);
    if kind == DisasterKind::ForestFire {
        let mut frontier = vec![epicenter];
        while let Some(id) = frontier.pop() {
            for n in game.board.neighbors(id) {
                if ids.len() >= 12 {
                    break;
                }
                let eligible = game.board.get(n).is_some_and(|p| {
                    matches!(p.feature, Some(Feature::Woods | Feature::Rainforest))
                });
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
                DisasterKind::Drought => drought_terrain(p),
                DisasterKind::ForestFire => {
                    matches!(p.feature, Some(Feature::Woods | Feature::Rainforest))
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
        let Some(storm) = w.kind.storm_profile(w.severity) else {
            advance_legacy_weather(rules, game, w);
            continue;
        };
        let geometry = game.board.geometry();
        let Some(mut center) = geometry.hex(w.plot) else {
            continue;
        };
        let mut affected = BTreeSet::new();
        let mut steps = 0;
        for _ in 0..STORM_MOVEMENT {
            center = center.neighbor(w.direction);
            let Some(next) = geometry.id_at(center).filter(|&next| next != w.plot) else {
                break;
            };
            w.plot = next;
            steps += 1;
            storm.add_footprint(geometry, center, w.direction, &mut affected);
        }
        if affected.is_empty() {
            continue;
        }
        resolve_disaster_footprint(
            rules,
            game,
            w.kind,
            w.plot,
            w.severity,
            affected.into_iter().collect(),
            (false, false),
        );
        w.remaining -= 1;
        if w.remaining > 0 && steps == STORM_MOVEMENT {
            game.systems.environment.weather.push(w);
        }
    }
}

fn advance_legacy_weather(rules: &Ruleset, game: &mut Game, mut weather: ActiveWeather) {
    let neighbors = game.board.neighbors(weather.plot);
    let Some(&next) = neighbors.get(weather.direction % neighbors.len().max(1)) else {
        return;
    };
    if game.board.get(next).is_some_and(query::is_water) {
        return;
    }
    weather.plot = next;
    resolve_disaster(rules, game, weather.kind, weather.plot, weather.severity);
    weather.remaining -= 1;
    if weather.remaining > 0 {
        game.systems.environment.weather.push(weather);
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

fn floodable_land(plot: &Plot) -> bool {
    !plot.hills && plot.terrain != Terrain::Mountain && !crate::query::is_water(plot)
}

pub(crate) fn floodplain(plot: &Plot) -> bool {
    plot.feature == Some(Feature::Floodplains) && floodable_land(plot)
}

pub(crate) type RiverEdge = (PlotId, PlotId);

fn river_edge(a: PlotId, b: PlotId) -> RiverEdge {
    (a.min(b), a.max(b))
}

fn has_river_edge(board: &Board, plot: PlotId) -> bool {
    let mut neighbors = [PlotId(0); 6];
    board
        .geometry()
        .neighbors_into(plot, &mut neighbors)
        .iter()
        .any(|&other| board.is_river_crossing(plot, other))
}

/// Each end of a river edge shares a vertex with the next hex side on
/// either bank. Resolve directions before wrapping coordinates.
pub(crate) fn edges_sharing_river_vertex(
    geometry: HexGeometry,
    (a, b): RiverEdge,
) -> impl Iterator<Item = RiverEdge> {
    [(a, b), (b, a)]
        .into_iter()
        .flat_map(move |(bank, across)| {
            let hex = geometry.hex(bank);
            (0..6)
                .filter(move |&side| {
                    hex.is_some_and(|hex| geometry.id_at(hex.neighbor(side)) == Some(across))
                })
                .flat_map(|side| [(side + 5) % 6, (side + 1) % 6])
                .filter_map(move |side| geometry.id_at(hex?.neighbor(side)))
                .filter(move |&other| other != bank && other != across)
                .map(move |other| river_edge(bank, other))
        })
}

/// Without river names or flow directions, a confluence is a single river
/// system. The least edge in each component identifies that system.
pub(crate) struct RiverNetwork {
    rivers: BTreeMap<RiverEdge, River>,
    banks: BTreeMap<PlotId, BTreeMap<RiverEdge, usize>>,
}

#[derive(Default)]
pub(crate) struct River {
    pub(crate) edges: BTreeSet<RiverEdge>,
    pub(crate) banks: BTreeSet<PlotId>,
}

impl RiverNetwork {
    pub(crate) fn new(geometry: HexGeometry, edges: &BTreeSet<RiverEdge>) -> Self {
        let mut visited = BTreeSet::new();
        let mut rivers = BTreeMap::new();
        let mut banks = BTreeMap::<PlotId, BTreeMap<RiverEdge, usize>>::new();
        for &start in edges {
            if !visited.insert(start) {
                continue;
            }
            let mut river = River::default();
            let mut queue = vec![start];
            while let Some(edge) = queue.pop() {
                river.edges.insert(edge);
                for plot in [edge.0, edge.1] {
                    river.banks.insert(plot);
                    *banks.entry(plot).or_default().entry(start).or_default() += 1;
                }
                queue.extend(
                    edges_sharing_river_vertex(geometry, edge)
                        .filter(|edge| edges.contains(edge) && visited.insert(*edge)),
                );
            }
            rivers.insert(start, river);
        }
        Self { rivers, banks }
    }

    /// A tile with several physical rivers belongs to the river occupying the
    /// most sides. Stable component order breaks ties.
    pub(crate) fn river_at(&self, plot: PlotId) -> Option<(RiverEdge, usize)> {
        self.banks
            .get(&plot)?
            .iter()
            .map(|(&river, &sides)| (river, sides))
            .max_by_key(|&(river, sides)| (sides, std::cmp::Reverse(river)))
    }

    pub(crate) fn rivers_at(&self, plot: PlotId) -> impl Iterator<Item = RiverEdge> + '_ {
        self.banks
            .get(&plot)
            .into_iter()
            .flat_map(|rivers| rivers.keys().copied())
    }

    pub(crate) fn river(&self, id: RiverEdge) -> &River {
        &self.rivers[&id]
    }
}

pub(crate) fn on_dam_completed(rules: &Ruleset, game: &mut Game, plot: PlotId) {
    let competing: Vec<_> = game
        .districts
        .iter()
        .filter(|(_, d)| d.kind == "dam" && !crate::production::district_completed(d))
        .map(|(id, d)| (id, d.plot))
        .collect();
    if competing.is_empty() {
        return;
    }
    let network = RiverNetwork::new(game.board.geometry(), &game.board.river_edges);
    let Some((river, _)) = network.river_at(plot) else {
        return;
    };
    for (id, other) in competing {
        if network.river_at(other).is_some_and(|(id, _)| id == river) {
            crate::lifecycle::remove_district(rules, game, id);
        }
    }
}

fn legacy_river_eligible(board: &Board, plot: PlotId) -> bool {
    board
        .get(plot)
        .is_some_and(|p| floodplain(p) || (p.river && floodable_land(p)))
        && !has_river_edge(board, plot)
}

fn legacy_river_corridor(board: &Board, start: PlotId) -> BTreeSet<PlotId> {
    if !legacy_river_eligible(board, start) {
        return BTreeSet::new();
    }
    let mut found = BTreeSet::from([start]);
    let mut queue = vec![start];
    while let Some(plot) = queue.pop() {
        for next in board.neighbors(plot) {
            if legacy_river_eligible(board, next) && found.insert(next) {
                queue.push(next);
            }
        }
    }
    found
}

/// Banks of the selected river, including stretches without Floodplains.
pub fn river_corridor(game: &Game, start: PlotId) -> BTreeSet<PlotId> {
    let board = &game.board;
    let network = RiverNetwork::new(board.geometry(), &board.river_edges);
    let Some((river, _)) = network.river_at(start) else {
        return legacy_river_corridor(board, start);
    };
    network
        .river(river)
        .banks
        .iter()
        .copied()
        .filter(|&plot| network.river_at(plot).is_some_and(|(id, _)| id == river))
        .collect()
}

fn flood_protection(game: &Game, corridor: &BTreeSet<PlotId>) -> (bool, bool) {
    let dam = game.districts.iter().any(|(_, d)| {
        d.kind == "dam" && crate::production::district_operational(d) && corridor.contains(&d.plot)
    });
    let bath = corridor.iter().any(|&id| {
        game.board
            .get(id)
            .is_some_and(|p| p.wonder.as_deref() == Some("great_bath"))
    });
    (dam, bath)
}

pub fn river_flood_protection(game: &Game, plot: PlotId) -> (bool, bool) {
    flood_protection(game, &river_corridor(game, plot))
}

pub(super) fn river_flood(
    game: &Game,
    start: PlotId,
    severity: u32,
) -> (Vec<PlotId>, (bool, bool)) {
    let corridor = river_corridor(game, start);
    let protection = flood_protection(game, &corridor);
    let physical = has_river_edge(&game.board, start);
    let mut affected: Vec<_> = corridor
        .into_iter()
        .filter(|&plot| !physical || game.board.get(plot).is_some_and(floodplain))
        .collect();
    affected.sort_unstable_by_key(|&plot| (game.board.distance(start, plot), plot));
    affected.truncate(4 * severity as usize);
    affected.sort_unstable();
    (affected, protection)
}
