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

/// Apply disaster damage to a tile improvement, honoring built-in protections.
pub(super) fn damage_improvement(tile: &mut Plot, destroy: bool) -> bool {
    let Some(improvement) = tile.improvement.as_mut() else {
        return false;
    };
    match improvement.kind.as_str() {
        "mountain_tunnel" | "qhapaq_nan" | "ski_resort" => false,
        kind if destroy && !matches!(kind, "great_wall" | "rock_hewn_church") => {
            tile.improvement = None;
            true
        }
        _ => {
            let changed = !improvement.pillaged;
            improvement.pillaged = true;
            changed
        }
    }
}

pub(super) fn pillage_buildings(district: &mut District) -> bool {
    let damaged: Vec<_> = district
        .buildings
        .unpillaged()
        .filter(|&kind| kind != "dar_e_mehr")
        .cloned()
        .collect();
    for kind in &damaged {
        district.buildings.set_pillaged(kind, true);
    }
    !damaged.is_empty()
}

pub(super) fn credit_desertifiable_fertility(
    hazard: &mut HazardMetadata,
    food: i32,
    production: i32,
) {
    let before = hazard.fertility;
    credit_fertility(hazard, food, production);
    hazard.desertifiable_fertility.food += hazard.fertility.food - before.food;
    hazard.desertifiable_fertility.production += hazard.fertility.production - before.production;
}

pub(super) fn credit_fertility(hazard: &mut HazardMetadata, food: i32, production: i32) {
    hazard.fertility.food += food.min(500i32.saturating_sub(hazard.fertility.food).max(0));
    hazard.fertility.production +=
        production.min(500i32.saturating_sub(hazard.fertility.production).max(0));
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

fn near_large_water_body(game: &Game, plot: PlotId) -> bool {
    let passable_water = |plot| game.board.get(plot).is_some_and(query::is_navigable_water);
    let mut seen = BTreeSet::new();
    for neighbor in game
        .board
        .neighbors(plot)
        .into_iter()
        .filter(|&id| passable_water(id))
    {
        if !seen.insert(neighbor) {
            continue;
        }
        let mut size = 1;
        let mut pending = vec![neighbor];
        while let Some(water) = pending.pop() {
            for adjacent in game
                .board
                .neighbors(water)
                .into_iter()
                .filter(|&id| passable_water(id))
            {
                if seen.insert(adjacent) {
                    size += 1;
                    if size >= 10 {
                        return true;
                    }
                    pending.push(adjacent);
                }
            }
        }
    }
    false
}

fn drought_dry_land(game: &Game, id: PlotId) -> bool {
    game.board.get(id).is_some_and(|tile| {
        drought_terrain(tile)
            && tile.feature.is_none()
            && !tile.river
            && !has_river_edge(&game.board, id)
            && !near_large_water_body(game, id)
    })
}

#[derive(Default)]
pub(super) struct DroughtHistory {
    origins: BTreeSet<PlotId>,
    storm_tiles: BTreeSet<PlotId>,
}

impl DroughtHistory {
    pub(super) fn new(game: &Game) -> Self {
        let mut history = Self::default();
        for event in &game.systems.environment.events {
            if let Event::Disaster {
                kind,
                epicenter,
                affected,
                ..
            } = event
            {
                if *kind == DisasterKind::Drought {
                    history.origins.insert(*epicenter);
                } else if *kind == DisasterKind::Storm || kind.storm_profile(2).is_some() {
                    history.storm_tiles.extend(affected.iter().copied());
                }
            }
        }
        history
    }

    pub(super) fn eligible(&self, game: &Game, center: PlotId) -> bool {
        let neighbors = game.board.neighbors(center);
        neighbors.len() == 6
            && std::iter::once(center)
                .chain(neighbors)
                .all(|id| !self.storm_tiles.contains(&id) && drought_dry_land(game, id))
    }

    pub(super) fn weight(&self, game: &Game, center: PlotId) -> u32 {
        let distance = self
            .origins
            .iter()
            .filter_map(|&origin| game.board.distance(center, origin))
            .min()
            .unwrap_or(15);
        1 + distance.min(15)
    }
}

pub(super) fn drought_footprint(game: &Game, epicenter: PlotId) -> Vec<PlotId> {
    let eligible = |id| game.board.get(id).is_some_and(drought_terrain);
    if !eligible(epicenter) {
        return Vec::new();
    }
    let mut affected = BTreeSet::from([epicenter]);
    let neighbors = game.board.neighbors(epicenter);
    affected.extend(neighbors.iter().copied().filter(|&id| eligible(id)));
    affected.into_iter().collect()
}

pub(super) fn resolve_drought(game: &mut Game, epicenter: PlotId, severity: u32, scheduled: bool) {
    const DESTRUCTION_SALT: u64 = 0x6982_d37e_16f9_749c;
    let affected = drought_footprint(game, epicenter);
    let speed = speed_percent(game);
    let turns = if severity == 3 { 10 } else { 5 };
    let end = game.turn.saturating_add((turns * speed / 100).max(1));
    let seed = storm_step_seed(game, epicenter) ^ DESTRUCTION_SALT;
    let phase = game.systems.environment.climate_phase;
    let desertification = (phase >= 5).then(|| Desertification::new(game, epicenter, phase));
    let mut victims = BTreeSet::new();
    for &plot in &affected {
        let tile = game.board.get(plot).unwrap();
        let owner = tile.owner;
        let city = game.cities.iter().find_map(|(id, city)| {
            (city.territory.contains(&plot) && (!scheduled || Some(city.owner) == owner))
                .then_some(id)
        });
        let can_damage = (!scheduled || city.is_some())
            && !city.is_some_and(|id| crate::diplomacy::environmental_damage_immune(game, id))
            && tile
                .improvement
                .as_ref()
                .is_some_and(|i| drought_affects_improvement(&i.kind));
        if can_damage {
            let destroy = severity == 3
                && if scheduled {
                    game.rng.gameplay.below(100).unwrap() < 30
                } else {
                    mix_u64(seed ^ u64::from(plot.0)) % 100 < 30
                };
            if scheduled && !destroy {
                // The pillage row still rolls when its chance is 100 percent.
                game.rng.gameplay.below(100);
            }
            if damage_improvement(game.board.get_mut(plot).unwrap(), destroy) {
                victims.extend(owner);
            }
        }
        let hazard = game.systems.environment.hazards.entry(plot).or_default();
        hazard.drought_until = hazard.drought_until.max(end);
        if let Some(desertification) = desertification {
            desertification.apply(hazard, plot);
        }
    }
    for victim in victims {
        crate::congress::disaster(game, victim);
    }
    game.systems.environment.events.push(Event::Disaster {
        turn: game.turn,
        kind: DisasterKind::Drought,
        epicenter,
        severity,
        affected,
    });
}

pub fn disaster_eligible(game: &Game, kind: DisasterKind, id: PlotId) -> bool {
    let Some(p) = game.board.get(id) else {
        return false;
    };
    match kind {
        DisasterKind::Flood => {
            floodplain(p) || (p.river && floodable_land(p) && !has_river_edge(&game.board, id))
        }
        DisasterKind::Drought => DroughtHistory::new(game).eligible(game, id),
        DisasterKind::Storm => query::is_water(p),
        DisasterKind::Hurricane => p.terrain == Terrain::Ocean,
        DisasterKind::Volcano => super::volcanoes::natural_eruption_eligible(game, id),
        DisasterKind::ForestFire => forest_fires::can_ignite(game, id),
        DisasterKind::Blizzard => matches!(p.terrain, Terrain::Tundra | Terrain::Snow),
        DisasterKind::Sandstorm => p.terrain == Terrain::Desert,
        DisasterKind::Tornado => matches!(p.terrain, Terrain::Grassland | Terrain::Plains),
        DisasterKind::NuclearAccident => reactors::reactor_at(game, id).is_some_and(|(id, d)| {
            d.buildings.is_unpillaged(reactors::NUCLEAR_PLANT)
                && reactors::accident_weight(game, id, 1).is_some()
        }),
        DisasterKind::MeteorShower => meteors::impact_eligible(game, id, p),
    }
}
pub fn disaster_candidates(game: &Game) -> Vec<(DisasterKind, PlotId)> {
    let drought = DroughtHistory::new(game);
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
            DisasterKind::MeteorShower,
        ] {
            let eligible = match kind {
                DisasterKind::Drought => drought.eligible(game, id),
                _ => disaster_eligible(game, kind, id),
            };
            if eligible {
                result.push((kind, id));
            }
        }
    }
    result.extend(game.districts.iter().filter_map(|(id, district)| {
        (district.buildings.is_unpillaged(reactors::NUCLEAR_PLANT)
            && reactors::accident_weight(game, id, 1).is_some())
        .then_some((DisasterKind::NuclearAccident, district.plot))
    }));
    result
}

/// Initial footprint at ordinary severity. Active fires and moving weather
/// resolve their later spread separately.
pub fn disaster_footprint(game: &Game, kind: DisasterKind, epicenter: PlotId) -> Vec<PlotId> {
    if kind == DisasterKind::Flood {
        return river_flood(game, epicenter, 2).affected;
    }
    if kind == DisasterKind::Volcano {
        return volcanic_footprint(game, epicenter, 2);
    }
    if kind == DisasterKind::Drought {
        return drought_footprint(game, epicenter);
    }
    if let Some(storm) = kind.storm_profile(2) {
        return storm.footprint(game, epicenter);
    }
    if matches!(kind, DisasterKind::ForestFire | DisasterKind::MeteorShower) {
        return disaster_eligible(game, kind, epicenter)
            .then_some(epicenter)
            .into_iter()
            .collect();
    }
    let mut ids = BTreeSet::from([epicenter]);
    ids.extend(game.board.neighbors(epicenter));
    ids.into_iter()
        .filter(|&id| game.board.get(id).is_some())
        .collect()
}
pub(super) fn advance_weather(rules: &Ruleset, game: &mut Game) {
    forest_fires::advance(rules, game);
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
    if carbon::authored_world_carbon(game).is_some() {
        authored_deforestation_percent(game)
    } else {
        100 + deforestation::modifier(game)
    }
}

fn authored_deforestation_percent(game: &Game) -> i32 {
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
    let points = if let Some(raw) = carbon::authored_world_carbon(game) {
        i64::from(raw) * i64::from(deforestation_percent(game))
            / 100
            / i64::from(carbon::authored_carbon_units_per_point(game))
    } else {
        (2.0 * carbon::temperature_change(game)).floor() as i64
    };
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
        "farm" | "camp" | "plantation" | "pasture" | "cahokia_mounds" | "terrace_farm"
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
        .is_some_and(HazardMetadata::coastal_flooded)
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

    /// Flood history uses the first recorded river for an overlapping Floodplains tile.
    fn first_river_at(&self, plot: PlotId) -> Option<RiverEdge> {
        self.rivers_at(plot).next()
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

pub(super) fn legacy_river_corridor(board: &Board, start: PlotId) -> BTreeSet<PlotId> {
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
    flood_corridor(board, &network, start)
}

fn flood_corridor(board: &Board, network: &RiverNetwork, start: PlotId) -> BTreeSet<PlotId> {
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

fn mapped_floodplains(
    board: &Board,
    network: &RiverNetwork,
    start: PlotId,
    corridor: &BTreeSet<PlotId>,
) -> Vec<PlotId> {
    let river = network.river_at(start).map(|(id, _)| id);
    let banks = river.map_or(corridor, |id| &network.river(id).banks);
    banks
        .iter()
        .copied()
        .filter(|&plot| {
            board.get(plot).is_some_and(floodplain) && network.first_river_at(plot) == river
        })
        .collect()
}

fn add_river_flood(history: &mut BTreeMap<PlotId, u32>, floodplains: Vec<PlotId>) {
    for plot in floodplains {
        let count = history.entry(plot).or_default();
        *count = count.saturating_add(1);
    }
}

pub(crate) fn initialize_river_flood_history(game: &mut Game) {
    if game.systems.environment.river_flood_history.is_some() {
        return;
    }
    let mut previous = game
        .systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Disaster {
                kind: DisasterKind::Flood,
                epicenter,
                ..
            } => Some(*epicenter),
            _ => None,
        })
        .peekable();
    if previous.peek().is_none() {
        return;
    }
    let board = &game.board;
    let network = RiverNetwork::new(board.geometry(), &board.river_edges);
    let mut history = BTreeMap::new();
    for epicenter in previous {
        let corridor = flood_corridor(board, &network, epicenter);
        add_river_flood(
            &mut history,
            mapped_floodplains(board, &network, epicenter, &corridor),
        );
    }
    game.systems.environment.river_flood_history = Some(history);
}

pub(super) fn record_river_flood(game: &mut Game, floodplains: Vec<PlotId>) {
    initialize_river_flood_history(game);
    let history = game
        .systems
        .environment
        .river_flood_history
        .get_or_insert_with(BTreeMap::new);
    add_river_flood(history, floodplains);
}

fn flood_protection(game: &Game, corridor: &BTreeSet<PlotId>) -> (bool, bool) {
    let floodplains = || {
        corridor
            .iter()
            .filter_map(|&id| game.board.get(id).filter(|p| floodplain(p)))
    };
    if floodplains().any(|p| {
        p.district
            .and_then(|id| game.districts.get(id))
            .is_some_and(|d| d.kind == "dam" && crate::production::district_operational(d))
    }) {
        return (true, false);
    }
    (
        false,
        floodplains().any(|p| p.wonder.as_deref() == Some("great_bath")),
    )
}

/// The defenses actually responsible for mitigating a flood on this river.
pub fn river_flood_protection(game: &Game, plot: PlotId) -> (bool, bool) {
    flood_protection(game, &river_corridor(game, plot))
}

pub(super) fn pillage_flood_building(rules: &Ruleset, district: &mut District) -> bool {
    if matches!(district.kind.as_str(), "city_center" | "wonder")
        || rules
            .districts
            .get(district.kind.as_str())
            .is_some_and(|definition| definition.defensible)
    {
        return false;
    }
    let Some(key) = district
        .buildings
        .unpillaged()
        .filter_map(|key| {
            rules
                .buildings
                .get(key)
                .map(|building| (key, building.cost))
        })
        .max_by_key(|&(key, cost)| (cost, std::cmp::Reverse(key)))
        .map(|(key, _)| key.clone())
    else {
        return false;
    };
    if matches!(key.as_str(), "flood_barrier" | "dar_e_mehr") {
        return false;
    }
    district.buildings.set_pillaged(&key, true);
    true
}

pub(super) struct RiverFlood {
    pub(super) affected: Vec<PlotId>,
    pub(super) protection: (bool, bool),
    pub(super) floodplains: Vec<PlotId>,
}

pub(super) fn river_flood(game: &Game, start: PlotId, severity: u32) -> RiverFlood {
    let board = &game.board;
    let network = RiverNetwork::new(board.geometry(), &board.river_edges);
    let corridor = flood_corridor(board, &network, start);
    let protection = flood_protection(game, &corridor);
    let physical = has_river_edge(board, start);
    let mut affected: Vec<_> = corridor
        .iter()
        .copied()
        .filter(|&plot| !physical || board.get(plot).is_some_and(floodplain))
        .collect();
    affected.sort_unstable_by_key(|&plot| (board.distance(start, plot), plot));
    affected.truncate(4 * severity as usize);
    affected.sort_unstable();
    RiverFlood {
        affected,
        protection,
        floodplains: mapped_floodplains(board, &network, start, &corridor),
    }
}
