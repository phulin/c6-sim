use super::*;
pub(crate) use crate::hex::RiverEdge;
use crate::hex::{Board, Hex, HexGeometry, river_edge};
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::model::WonderKind;
use crate::store::StoreRevision;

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

pub(super) fn stock_storm_origin_eligible(
    game: &Game,
    kind: DisasterKind,
    severity: u32,
    plot: PlotId,
) -> bool {
    if (kind == DisasterKind::Tornado && severity == 1) || !disaster_eligible(game, kind, plot) {
        return false;
    }
    if severity != 3 || !matches!(kind, DisasterKind::Blizzard | DisasterKind::Hurricane) {
        return true;
    }
    let Some(center) = game.board.hex(plot) else {
        return false;
    };
    // Check all six coordinate slots before collapsing any wrapped aliases.
    let mut eligible_neighbor = false;
    for direction in 0..Hex::DIRECTIONS.len() {
        let Some(neighbor) = game.board.id_at(center.neighbor(direction)) else {
            return false;
        };
        eligible_neighbor |= disaster_eligible(game, kind, neighbor);
    }
    eligible_neighbor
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

    pub(super) fn stock_footprint(self, game: &Game, plot: PlotId) -> Vec<PlotId> {
        let geometry = game.board.geometry();
        let Some(center) = geometry.hex(plot) else {
            return Vec::new();
        };
        let mut affected = vec![plot];
        let mut visit = |hex| {
            if let Some(id) = geometry.id_at(hex)
                && !affected.contains(&id)
            {
                affected.push(id);
            }
        };
        match self.footprint {
            StormFootprint::Center => {}
            StormFootprint::CrossTrack => {
                for direction in [5, 4] {
                    visit(center.neighbor(direction));
                }
            }
            StormFootprint::Radius(1) => {
                for direction in [5, 0, 1, 2, 3, 4] {
                    visit(center.neighbor(direction));
                }
            }
            StormFootprint::Radius(radius) => {
                for dq in -radius..=radius {
                    for dr in (-radius).max(-radius - dq)..=radius.min(radius - dq) {
                        visit(Hex {
                            q: center.q + dq,
                            r: center.r + dr,
                        });
                    }
                }
            }
        }
        affected
    }

    pub(super) fn unit_damage(self, kind: DisasterKind, water: bool) -> i32 {
        match (kind, self.severe, water) {
            (DisasterKind::Hurricane, false, true) => 40,
            (DisasterKind::Hurricane, true, true) => 70,
            (_, true, _) => 50,
            _ => 0,
        }
    }

    pub(super) fn authored_impact(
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
            pillage_improvement: improvement % 8 < if self.severe { 8 } else { 5 },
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
pub(super) fn damage_improvement(game: &mut Game, plot: PlotId, destroy: bool) -> bool {
    let tile = game.board.get_mut(plot).unwrap();
    let Some(improvement) = tile.improvement.as_mut() else {
        return false;
    };
    match improvement.kind {
        ImprovementKind::MountainTunnel
        | ImprovementKind::QhapaqNan
        | ImprovementKind::SkiResort => false,
        kind if destroy
            && !matches!(
                kind,
                ImprovementKind::GreatWall | ImprovementKind::RockHewnChurch
            ) =>
        {
            game.remove_improvement(plot);
            true
        }
        _ => {
            let changed = !improvement.pillaged;
            improvement.pillaged = true;
            changed
        }
    }
}

pub(super) fn pillage_buildings(rules: &Ruleset, game: &mut Game, id: DistrictId) -> bool {
    let district = game.districts.get(id).unwrap();
    let damaged: Vec<_> = district
        .buildings
        .unpillaged()
        .filter(|&kind| kind != BuildingKind::DarEMehr)
        .collect();
    for kind in &damaged {
        crate::tactics::pillage_building(rules, game, id, *kind);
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

fn drought_coastal_tiles(game: &Game) -> Vec<bool> {
    let board = &game.board;
    let geometry = board.geometry();
    let mut coastal = vec![false; board.plots.len()];
    let mut seen = vec![false; board.plots.len()];
    let mut water_body = Vec::new();
    let mut shore = Vec::new();
    let mut neighbors = [PlotId(0); 6];
    for start in board.ids() {
        if seen[start.0 as usize] || !board.get(start).is_some_and(query::is_water) {
            continue;
        }
        seen[start.0 as usize] = true;
        water_body.clear();
        shore.clear();
        water_body.push(start);
        let mut cursor = 0;
        while let Some(&water) = water_body.get(cursor) {
            cursor += 1;
            let mut navigable = None;
            for &adjacent in geometry.neighbors_into(water, &mut neighbors) {
                let index = adjacent.0 as usize;
                if seen.get(index) != Some(&false) {
                    continue;
                }
                let Some(tile) = board.get(adjacent) else {
                    continue;
                };
                if query::is_water(tile) {
                    seen[index] = true;
                    water_body.push(adjacent);
                } else if !coastal[index]
                    && drought_terrain(tile)
                    && *navigable.get_or_insert_with(|| {
                        // Ice adds to the water body's size. The coast requires navigable water.
                        board.get(water).is_some_and(query::is_navigable_water)
                            && geography::passable(game, water)
                    })
                {
                    shore.push(index);
                }
            }
        }
        if water_body.len() >= 10 {
            for &index in &shore {
                coastal[index] = true;
            }
        }
    }
    coastal
}

pub(super) struct DroughtPlacement {
    geometry: HexGeometry,
    allowed: Vec<bool>,
}

pub(super) struct DroughtFootprint([PlotId; 7]);

impl DroughtPlacement {
    pub(super) fn new(game: &Game) -> Self {
        let geometry = game.board.geometry();
        let mut allowed = drought_coastal_tiles(game);
        for (allowed, tile) in allowed.iter_mut().zip(game.board.plots.iter()) {
            *allowed = !*allowed && drought_terrain(tile) && tile.feature.is_none() && !tile.river;
        }
        let storm_tiles = game
            .systems
            .environment
            .storm_tracks
            .iter()
            .flat_map(|track| &track.affected);
        let wonder_tiles = game
            .systems
            .geography
            .wonders
            .values()
            .flat_map(|wonder| &wonder.tiles);
        for &plot in storm_tiles.chain(wonder_tiles) {
            if let Some(allowed) = allowed.get_mut(plot.0 as usize) {
                *allowed = false;
            }
        }

        let mut neighbors = [PlotId(0); 6];
        for &(bank, opposite) in &game.board.river_edges {
            if bank < opposite
                && geometry
                    .neighbors_into(bank, &mut neighbors)
                    .contains(&opposite)
            {
                for plot in [bank, opposite] {
                    if let Some(allowed) = allowed.get_mut(plot.0 as usize) {
                        *allowed = false;
                    }
                }
            }
        }
        Self { geometry, allowed }
    }

    pub(super) fn footprint(&self, center: PlotId) -> Option<DroughtFootprint> {
        let eligible = |plot: PlotId| self.allowed.get(plot.0 as usize) == Some(&true);
        if !eligible(center) {
            return None;
        }
        let hex = self.geometry.hex(center)?;
        let mut affected = [center; 7];
        // Native order starts southeast and keeps any alias from horizontal wrapping.
        for (plot, direction) in affected[1..].iter_mut().zip([5, 4, 3, 2, 1, 0]) {
            *plot = self
                .geometry
                .id_at(hex.neighbor(direction))
                .filter(|&plot| eligible(plot))?;
        }
        Some(DroughtFootprint(affected))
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

pub(super) fn resolve_drought(game: &mut Game, epicenter: PlotId, severity: u32) {
    let affected = drought_footprint(game, epicenter);
    apply_drought(game, epicenter, severity, affected, false);
}

pub(super) fn resolve_scheduled_drought(
    game: &mut Game,
    severity: u32,
    DroughtFootprint(affected): DroughtFootprint,
) {
    apply_drought(game, affected[0], severity, affected.to_vec(), true);
}

fn apply_drought(
    game: &mut Game,
    epicenter: PlotId,
    severity: u32,
    affected: Vec<PlotId>,
    scheduled: bool,
) {
    const DESTRUCTION_SALT: u64 = 0x6982_d37e_16f9_749c;
    let speed = u64::from(speed_percent(game));
    let turns = if severity == 3 { 10 } else { 5 };
    let duration = (turns * speed / 100) as u32;
    let end = game
        .turn
        .saturating_add(if scheduled { duration } else { duration.max(1) });
    let seed = storm_step_seed(game, epicenter) ^ DESTRUCTION_SALT;
    let phase = game.systems.environment.climate_phase;
    let desertification =
        (!scheduled && phase >= 5).then(|| Desertification::new(game, epicenter, phase));
    let mut victims = BTreeSet::new();
    for &plot in &affected {
        let destroy = severity == 3
            && if scheduled {
                game.rng.gameplay.native_below(100) < 30
            } else {
                mix_u64(seed ^ u64::from(plot.0)) % 100 < 30
            };
        if scheduled {
            // The guaranteed pillage row rolls even when destruction already hit.
            game.rng.gameplay.native_below(100);
        }
        let tile = game.board.get(plot).unwrap();
        let owner = tile.owner;
        let city = game.cities.iter().find_map(|(id, city)| {
            (city.territory.contains(&plot) && (!scheduled || Some(city.owner) == owner))
                .then_some(id)
        });
        let can_damage = (!scheduled || city.is_some())
            && !city.is_some_and(|id| crate::diplomacy::environmental_damage_immune(game, id))
            && tile.improvement.as_ref().is_some_and(|i| {
                drought_affects_improvement(i.kind)
                    || (scheduled
                        && matches!(
                            i.kind,
                            ImprovementKind::OutbackStation
                                | ImprovementKind::Mekewap
                                | ImprovementKind::Hacienda
                        ))
            });
        if can_damage && damage_improvement(game, plot, destroy) {
            crate::resources::note_luxury_plot_change(game, plot);
            victims.extend(owner);
        }
        let hazard = game.systems.environment.hazards.entry(plot).or_default();
        hazard.drought_until = hazard.drought_until.max(end);
        if let Some(desertification) = desertification {
            desertification.apply(hazard, plot);
        }
        if scheduled {
            storm_effects::remove_climate_fertility(game, plot);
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
        river: None,
    });
}

pub fn disaster_eligible(game: &Game, kind: DisasterKind, id: PlotId) -> bool {
    let Some(p) = game.board.get(id) else {
        return false;
    };
    match kind {
        DisasterKind::Flood => flood_eligible(&game.board, id, p),
        DisasterKind::Drought => DroughtPlacement::new(game).footprint(id).is_some(),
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
    let drought = DroughtPlacement::new(game);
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
                DisasterKind::Drought => drought.footprint(id).is_some(),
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
        return river_flood(
            game,
            epicenter,
            2,
            game.board.first_floodplain_river(epicenter),
        )
        .map_or_else(Vec::new, |flood| flood.affected);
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
            DisasterOccurrence::new(w.kind, w.plot, w.severity),
            affected.into_iter().collect(),
            (false, false),
        );
        w.remaining -= 1;
        if w.remaining > 0 && steps == STORM_MOVEMENT {
            game.systems.environment.weather.push(w);
        }
    }
    super::storm_tracks::advance(rules, game);
    forest_fires::advance(rules, game);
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
    100 + deforestation::modifier(game)
}

pub fn climate_phase_for_emissions(game: &Game) -> u8 {
    let points = (2.0 * carbon::temperature_change(game)).floor() as i64;
    points.saturating_sub(1).clamp(0, 7) as u8
}

/// Barriers reclaim flooded land immediately; permanently submerged tiles remain sea.
pub fn reconcile_barriers(game: &mut Game) {
    let state = &mut game.systems.environment;
    let coastal_floods = state.hazards.coastal_floods();
    if coastal_floods.is_empty() {
        return;
    }

    let protected: BTreeSet<_> = state
        .barrier_cities
        .operating(&game.districts)
        .iter()
        .filter_map(|&id| game.cities.get(id))
        .flat_map(|city| city.territory.intersection(coastal_floods).copied())
        .collect();
    for plot in protected {
        game.systems.environment.hazards.reclaim_coastal_flood(plot);
        crate::resources::note_luxury_plot_change(game, plot);
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct BarrierCities {
    revision: Option<StoreRevision>,
    operating: BTreeSet<CityId>,
}

impl BarrierCities {
    fn operating(
        &mut self,
        districts: &crate::store::Store<DistrictId, District>,
    ) -> &BTreeSet<CityId> {
        let revision = districts.revision();
        if self.revision != Some(revision) {
            self.operating = districts
                .iter()
                .filter_map(|(_, district)| {
                    district
                        .building_operational(BuildingKind::FloodBarrier)
                        .then_some(district.city)
                })
                .collect();
            self.revision = Some(revision);
        }
        &self.operating
    }
}

pub fn has_fallout(game: &Game, plot: PlotId) -> bool {
    game.systems
        .environment
        .hazards
        .get_with_effect(plot, PlotEffects::FALLOUT)
        .is_some_and(|h| h.fallout_until > game.turn)
}
pub fn clear_fallout(game: &mut Game, plot: PlotId) {
    if let Some(h) = game.systems.environment.hazards.get_mut(&plot) {
        h.fallout_until = 0;
    }
    crate::resources::note_luxury_plot_change(game, plot);
}

pub(crate) fn drought_at(game: &Game, plot: PlotId) -> bool {
    game.systems
        .environment
        .hazards
        .get(&plot)
        .is_some_and(|h| h.drought_active(game.turn))
}

pub(crate) fn drought_affects_improvement(kind: ImprovementKind) -> bool {
    matches!(
        kind,
        ImprovementKind::Farm
            | ImprovementKind::Camp
            | ImprovementKind::Plantation
            | ImprovementKind::Pasture
            | ImprovementKind::CahokiaMounds
            | ImprovementKind::TerraceFarm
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
        .is_some_and(|i| i.kind == ImprovementKind::Stepwell && !i.pillaged)
    {
        return true;
    }
    game.cities.iter().any(|(city, c)| {
        tile.owner == Some(c.owner)
            && c.territory.contains(&plot)
            && game.districts.iter().any(|(_, d)| {
                d.city == city
                    && matches!(
                        d.kind,
                        DistrictKind::Aqueduct | DistrictKind::Bath | DistrictKind::Dam
                    )
                    && crate::production::district_operational(d)
            })
    })
}
pub fn flood_at(game: &Game, plot: PlotId) -> bool {
    game.systems
        .environment
        .hazards
        .get_with_effect(plot, PlotEffects::COASTAL_FLOOD)
        .is_some_and(|hazard| coastal_flood_at(game, plot, hazard))
}

pub(super) fn coastal_flood_at(game: &Game, plot: PlotId, hazard: &HazardMetadata) -> bool {
    hazard.coastal_flooded()
        && !game.cities.iter().any(|(city, c)| {
            c.territory.contains(&plot)
                && buildings(game, city).any(|b| b == BuildingKind::FloodBarrier)
        })
}

fn floodable_land(plot: &Plot) -> bool {
    !plot.hills && plot.terrain != Terrain::Mountain && !crate::query::is_water(plot)
}

pub(crate) fn floodplain(plot: &Plot) -> bool {
    plot.feature == Some(Feature::Floodplains) && floodable_land(plot)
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

/// The least edge identifies each component of unassigned edges.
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
        Self::from_edges(geometry, edges, std::iter::empty())
    }

    pub(crate) fn for_board(board: &Board) -> Self {
        Self::from_edges(
            board.geometry(),
            &board.river_edges,
            board.shared_river_registrations().map(|(edge, _)| edge),
        )
    }

    fn from_edges(
        geometry: HexGeometry,
        edges: &BTreeSet<RiverEdge>,
        registrations: impl Iterator<Item = RiverEdge>,
    ) -> Self {
        let mut visited: BTreeSet<_> = registrations.collect();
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

    /// Favor the inferred river occupying the most sides, with stable component order breaking ties.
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

    pub(crate) fn components(&self) -> impl Iterator<Item = (RiverEdge, &River)> {
        self.rivers.iter().map(|(&id, river)| (id, river))
    }
}

pub(crate) fn on_dam_completed(rules: &Ruleset, game: &mut Game, city: CityId, plot: PlotId) {
    let board = &game.board;
    let explicit = board.first_floodplain_river(plot);
    let legacy = std::cell::OnceCell::new();
    let competing: Vec<_> = game
        .districts
        .iter()
        .filter(|(_, d)| {
            d.city != city
                && d.kind == DistrictKind::Dam
                && !crate::production::district_completed(d)
        })
        .filter(
            |(_, d)| match (explicit, board.first_floodplain_river(d.plot)) {
                (Some(a), Some(b)) => a == b,
                (None, None) => {
                    let network = legacy.get_or_init(|| RiverNetwork::for_board(board));
                    network.river_at(plot).is_some_and(|(river, _)| {
                        network.river_at(d.plot).is_some_and(|(id, _)| id == river)
                    })
                }
                _ => false,
            },
        )
        .map(|(id, _)| id)
        .collect();
    for id in competing {
        crate::lifecycle::remove_district(rules, game, id);
    }
}

fn legacy_river_eligible(board: &Board, plot: PlotId) -> bool {
    board
        .get(plot)
        .is_some_and(|p| floodplain(p) || (p.river && floodable_land(p)))
        && !has_river_edge(board, plot)
        && board.first_floodplain_river(plot).is_none()
}

fn flood_eligible(board: &Board, id: PlotId, tile: &Plot) -> bool {
    if !floodplain(tile) {
        return tile.river && legacy_river_eligible(board, id);
    }
    board.first_floodplain_river(id).is_some()
        || board.river_ids_at(id).is_empty()
        || board
            .neighbors(id)
            .into_iter()
            .any(|other| board.is_river_crossing(id, other) && board.river_id(id, other).is_none())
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

/// The selected river's banks and any independently mapped Floodplains.
pub fn river_corridor(game: &Game, start: PlotId) -> BTreeSet<PlotId> {
    let board = &game.board;
    if let Some(river) = board
        .first_floodplain_river(start)
        .or_else(|| board.river_ids_at(start).first().copied())
    {
        return board
            .river_registrations()
            .iter()
            .copied()
            .filter(|registration| registration.river() == river)
            .flat_map(|registration| registration.banks(board).into_iter().flatten())
            .chain(
                board
                    .river_floodplains(river)
                    .into_iter()
                    .flatten()
                    .copied(),
            )
            .collect();
    }
    inferred_flood_corridor(board, &RiverNetwork::for_board(board), start)
}

fn inferred_flood_corridor(
    board: &Board,
    network: &RiverNetwork,
    start: PlotId,
) -> BTreeSet<PlotId> {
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

fn inferred_floodplains(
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
            board.get(plot).is_some_and(floodplain)
                && board.first_floodplain_river(plot).is_none()
                && network.rivers_at(plot).next() == river
        })
        .collect()
}

/// Currently floodable plots mapped to an explicit river, in plot ID order.
pub fn river_flood_candidates(game: &Game, river: RiverId) -> Vec<PlotId> {
    let mut plots: Vec<_> = game
        .board
        .river_floodplains(river)
        .into_iter()
        .flatten()
        .copied()
        .filter(|&plot| game.board.get(plot).is_some_and(floodplain))
        .collect();
    plots.sort_unstable();
    plots
}

/// Initial footprint of a particular river at ordinary severity.
pub fn river_flood_footprint(game: &Game, river: RiverId, epicenter: PlotId) -> Vec<PlotId> {
    river_flood(game, epicenter, 2, Some(river)).map_or_else(Vec::new, |flood| flood.affected)
}

fn add_river_flood(history: &mut BTreeMap<PlotId, u32>, floodplains: Vec<PlotId>) {
    for plot in floodplains {
        let count = history.entry(plot).or_default();
        *count = count.saturating_add(1);
    }
}

pub(crate) fn initialize_river_flood_history(game: &mut Game) {
    let state = &mut game.systems.environment;
    let rebuild_inferred = state.river_flood_history.is_none();
    let rebuild_explicit = state.explicit_river_flood_history.is_none();
    if !rebuild_inferred && !rebuild_explicit {
        return;
    }
    let previous = state.events.iter().filter_map(|event| match event {
        Event::Disaster {
            kind: DisasterKind::Flood,
            epicenter,
            river,
            ..
        } if river.is_some() && rebuild_explicit || river.is_none() && rebuild_inferred => {
            Some((*epicenter, *river))
        }
        _ => None,
    });
    let board = &game.board;
    let network = std::cell::OnceCell::new();
    for (epicenter, river) in previous {
        if let Some(river) = river {
            let count = state
                .explicit_river_flood_history
                .get_or_insert_with(BTreeMap::new)
                .entry(river)
                .or_default();
            *count = count.saturating_add(1);
        } else {
            let network = network.get_or_init(|| RiverNetwork::for_board(board));
            let corridor = inferred_flood_corridor(board, network, epicenter);
            add_river_flood(
                state.river_flood_history.get_or_insert_with(BTreeMap::new),
                inferred_floodplains(board, network, epicenter, &corridor),
            );
        }
    }
}

pub(super) fn record_river_flood(
    game: &mut Game,
    river: Option<RiverId>,
    floodplains: Vec<PlotId>,
) {
    let state = &game.systems.environment;
    if river.is_some() && state.explicit_river_flood_history.is_none()
        || river.is_none() && state.river_flood_history.is_none()
    {
        initialize_river_flood_history(game);
    }
    let state = &mut game.systems.environment;
    if let Some(river) = river {
        let count = state
            .explicit_river_flood_history
            .get_or_insert_with(BTreeMap::new)
            .entry(river)
            .or_default();
        *count = count.saturating_add(1);
    } else {
        add_river_flood(
            state.river_flood_history.get_or_insert_with(BTreeMap::new),
            floodplains,
        );
    }
}

/// The number of resolved floods in an explicit river's recorded history.
pub fn river_flood_count(game: &Game, river: RiverId) -> u32 {
    game.systems
        .environment
        .explicit_river_flood_history
        .as_ref()
        .and_then(|history| history.get(&river))
        .copied()
        .unwrap_or_default()
}

fn flood_protection<'a>(
    game: &Game,
    mut members: impl Iterator<Item = &'a Plot> + Clone,
) -> (bool, bool) {
    if members.clone().any(|p| {
        p.district
            .and_then(|id| game.districts.get(id))
            .is_some_and(|d| {
                d.kind == DistrictKind::Dam && crate::production::district_operational(d)
            })
    }) {
        return (true, false);
    }
    (
        false,
        members.any(|p| p.wonder == Some(WonderKind::GreatBath)),
    )
}

fn inferred_flood_protection(game: &Game, corridor: &BTreeSet<PlotId>) -> (bool, bool) {
    flood_protection(
        game,
        corridor
            .iter()
            .filter_map(|&id| game.board.get(id).filter(|p| floodplain(p))),
    )
}

/// The defenses actually responsible for mitigating a flood on this river.
pub fn river_flood_protection(game: &Game, plot: PlotId) -> (bool, bool) {
    if let Some(river) = game.board.first_floodplain_river(plot) {
        return river_flood_protection_for(game, river);
    }
    let network = RiverNetwork::for_board(&game.board);
    inferred_flood_protection(game, &inferred_flood_corridor(&game.board, &network, plot))
}

/// The defenses on the Floodplains mapped to a particular river.
pub fn river_flood_protection_for(game: &Game, river: RiverId) -> (bool, bool) {
    flood_protection(
        game,
        game.board
            .river_floodplains(river)
            .into_iter()
            .flatten()
            .filter_map(|&plot| game.board.get(plot)),
    )
}

pub(super) fn pillage_flood_building(rules: &Ruleset, district: &mut District) -> bool {
    if matches!(district.kind, DistrictKind::CityCenter)
        || rules
            .districts
            .get(district.kind)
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
    if matches!(key, BuildingKind::FloodBarrier | BuildingKind::DarEMehr) {
        return false;
    }
    district.buildings.set_pillaged(key, true);
    true
}

pub(super) struct RiverFlood {
    pub(super) affected: Vec<PlotId>,
    pub(super) protection: (bool, bool),
    pub(super) floodplains: Vec<PlotId>,
}

pub(super) fn river_flood(
    game: &Game,
    start: PlotId,
    severity: u32,
    river: Option<RiverId>,
) -> Option<RiverFlood> {
    let board = &game.board;
    let (mut affected, protection, floodplains) = if let Some(river) = river {
        let affected = river_flood_candidates(game, river);
        if !affected.contains(&start) {
            return None;
        }
        (
            affected,
            river_flood_protection_for(game, river),
            Vec::new(),
        )
    } else {
        let network = RiverNetwork::for_board(board);
        let corridor = inferred_flood_corridor(board, &network, start);
        let physical = has_river_edge(board, start);
        let affected = corridor
            .iter()
            .copied()
            .filter(|&plot| !physical || board.get(plot).is_some_and(floodplain))
            .collect();
        (
            affected,
            inferred_flood_protection(game, &corridor),
            inferred_floodplains(board, &network, start, &corridor),
        )
    };
    affected.sort_unstable_by_key(|&plot| (board.distance(start, plot), plot));
    affected.truncate(4 * severity as usize);
    affected.sort_unstable();
    Some(RiverFlood {
        affected,
        protection,
        floodplains,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::{GameConfig, new_game};

    #[test]
    fn drought_coast_needs_navigable_shore_and_counts_ice_toward_water_body_size() {
        let mut game = new_game(&Ruleset::stock(), GameConfig::default()).unwrap();
        game.board = Board::new(12, 1, false, Plot::default());
        game.systems.geography.wonders.clear();
        let water = PlotId(9);
        let shore = PlotId(10);
        game.board.get_mut(shore).unwrap().terrain = Terrain::Plains;
        for plot in (1..=9).map(PlotId) {
            let tile = game.board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Ocean;
            tile.feature = Some(Feature::Ice);
        }
        game.board.get_mut(water).unwrap().feature = None;
        assert!(!drought_coastal_tiles(&game)[shore.0 as usize]);

        game.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Coast;
        assert!(drought_coastal_tiles(&game)[shore.0 as usize]);
        game.board.get_mut(water).unwrap().feature = Some(Feature::Ice);
        assert!(!drought_coastal_tiles(&game)[shore.0 as usize]);
    }
}
