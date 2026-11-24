use super::water_territories;
use crate::{
    content::STOCK_RULESET_ID,
    hex::HexGeometry,
    ids::{PlayerId, PlotId},
    model::{Game, MapSize, PlayerKind},
    query::is_water,
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const MAX_LAKE_PLOTS: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum WaterRole {
    Lake,
    Sea,
    Ocean,
}

impl WaterRole {
    fn minimum_size(self, map_size: MapSize) -> Option<usize> {
        match (self, map_size) {
            (Self::Lake, MapSize::Duel | MapSize::Standard) => Some(1),
            (Self::Sea, MapSize::Duel) => Some(3),
            (Self::Sea, MapSize::Standard) => Some(5),
            (Self::Ocean, MapSize::Duel) => Some(6),
            (Self::Ocean, MapSize::Standard) => Some(10),
            _ => None,
        }
    }

    fn name_count(self) -> u16 {
        match self {
            Self::Lake => 268,
            Self::Sea => 189,
            Self::Ocean => 9,
        }
    }

    // The Lake and Sea reservations are verified for the supported opening roster.
    fn civilization_names(self, civilization: &str) -> &'static [u16] {
        match (self, civilization) {
            (Self::Lake, "america") => {
                &[24, 30, 42, 79, 89, 101, 126, 139, 140, 142, 160, 162, 193]
            }
            (Self::Lake, "japan") => &[72, 103, 107, 108, 130, 157],
            (Self::Sea, "america") => &[24, 30, 31, 46, 47, 68, 83, 89, 121, 140],
            (Self::Sea, "japan") => &[3, 50, 61, 128, 134, 138, 147, 148, 150, 152, 185],
            _ => &[],
        }
    }
}

/// The lowest plot ID in a water territory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WaterTerritoryId(pub PlotId);

/// The index within one stock Lake, Sea or Ocean name table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StockWaterNameOrdinal(u16);

impl StockWaterNameOrdinal {
    pub fn ordinal(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedWater {
    pub name_ordinal: StockWaterNameOrdinal,
    pub discoverer: PlayerId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaterTerritory {
    pub role: WaterRole,
    /// The generic terrain-class pass excludes the first plot from its count.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub residual: bool,
    pub measured_size: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<NamedWater>,
}

impl WaterTerritory {
    fn can_be_named(&self, map_size: MapSize) -> bool {
        self.name.is_none()
            && self
                .role
                .minimum_size(map_size)
                .is_some_and(|minimum| self.measured_size >= minimum)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Territories {
    pub plots: BTreeMap<PlotId, WaterTerritoryId>,
    pub territories: BTreeMap<WaterTerritoryId, WaterTerritory>,
}

impl Territories {
    pub(super) fn is_empty(&self) -> bool {
        self.plots.is_empty() && self.territories.is_empty()
    }

    fn insert(
        &mut self,
        id: WaterTerritoryId,
        plots: Vec<PlotId>,
        role: WaterRole,
        residual: bool,
    ) {
        self.territories.insert(
            id,
            WaterTerritory {
                role,
                residual,
                measured_size: plots.len() - usize::from(residual),
                name: None,
            },
        );
        self.plots.extend(plots.into_iter().map(|plot| (plot, id)));
    }
}

pub(crate) fn initialize_water_territories(game: &mut Game) {
    let geography = &mut game.systems.geography;
    if !geography.water_territories.is_empty() {
        return;
    }
    let state = &mut geography.water_territories;
    let board = &game.board;
    for territory in water_territories::partition(board, &geography.wonders) {
        let id = WaterTerritoryId(territory.plots[0]);
        state.insert(id, territory.plots, territory.role, false);
    }

    let mut residual: BTreeSet<_> = board
        .ids()
        .filter(|&plot| is_water(board.get(plot).unwrap()) && !state.plots.contains_key(&plot))
        .collect();
    let geometry = board.geometry();
    let mut neighbors = [PlotId(0); 6];
    while let Some(seed) = residual.pop_first() {
        let mut plots = vec![seed];
        let mut index = 0;
        while index < plots.len() {
            for &neighbor in geometry.neighbors_into(plots[index], &mut neighbors) {
                if residual.remove(&neighbor) {
                    plots.push(neighbor);
                }
            }
            index += 1;
        }
        state.insert(WaterTerritoryId(seed), plots, WaterRole::Ocean, true);
    }
}

pub(crate) fn has_pending_water(game: &Game) -> bool {
    game.systems
        .geography
        .water_territories
        .territories
        .values()
        .any(|territory| territory.can_be_named(game.map_size))
}

pub(crate) fn pending_water_at(game: &Game, plot: PlotId) -> bool {
    let state = &game.systems.geography.water_territories;
    state
        .plots
        .get(&plot)
        .and_then(|id| state.territories.get(id))
        .is_some_and(|territory| {
            territory.can_be_named(game.map_size) && game.board.get(plot).is_some_and(is_water)
        })
}

pub(crate) fn discover_water_at(game: &mut Game, actor: PlayerId, plot: PlotId) {
    if !pending_water_at(game, plot) {
        return;
    }
    let Some(player) = game.players.get(actor) else {
        return;
    };
    if !player.alive || player.kind != PlayerKind::Major {
        return;
    }
    let state = &mut game.systems.geography.water_territories;
    let id = state.plots[&plot];
    let role = state.territories[&id].role;
    let mut unavailable: BTreeSet<_> = state
        .territories
        .values()
        .filter(|territory| territory.role == role)
        .filter_map(|territory| territory.name.map(|name| name.name_ordinal.0))
        .collect();
    let mut candidates: Vec<_> = role
        .civilization_names(&player.civilization)
        .iter()
        .copied()
        .filter(|ordinal| !unavailable.contains(ordinal))
        .collect();
    if candidates.is_empty() {
        for (_, rival) in game
            .players
            .iter()
            .filter(|(id, player)| *id != actor && player.kind == PlayerKind::Major)
        {
            unavailable.extend(role.civilization_names(&rival.civilization));
        }
        candidates.extend((0..role.name_count()).filter(|ordinal| !unavailable.contains(ordinal)));
    }
    let Some(ticket) = game.rng.gameplay.below(candidates.len() as u32) else {
        return;
    };
    state.territories.get_mut(&id).unwrap().name = Some(NamedWater {
        name_ordinal: StockWaterNameOrdinal(candidates[ticket as usize]),
        discoverer: actor,
    });
}

pub(super) fn validate_territories(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let state = &game.systems.geography.water_territories;
    if state.is_empty() {
        return Ok(());
    }
    if rules.id != STOCK_RULESET_ID || !matches!(game.map_size, MapSize::Duel | MapSize::Standard) {
        return Err("water territories require a supported stock map size".into());
    }
    let mut sizes = BTreeMap::<WaterTerritoryId, usize>::new();
    for (&plot, &id) in &state.plots {
        if plot < id.0 || game.board.get(plot).is_none() || !state.territories.contains_key(&id) {
            return Err("invalid water territory membership".into());
        }
        *sizes.entry(id).or_default() += 1;
    }
    let mut used_names = BTreeSet::new();
    for (&id, territory) in &state.territories {
        if state.plots.get(&id.0) != Some(&id)
            || territory.residual && territory.role != WaterRole::Ocean
            || sizes
                .get(&id)
                .map(|size| size - usize::from(territory.residual))
                != Some(territory.measured_size)
        {
            return Err("invalid water territory size or seed".into());
        }
        if let Some(name) = territory.name
            && (territory
                .role
                .minimum_size(game.map_size)
                .is_none_or(|min| territory.measured_size < min)
                || name.name_ordinal.0 >= territory.role.name_count()
                || !used_names.insert((territory.role, name.name_ordinal))
                || game
                    .players
                    .get(name.discoverer)
                    .is_none_or(|p| p.kind != PlayerKind::Major))
        {
            return Err("invalid water name assignment".into());
        }
    }
    Ok(())
}

/// A water Landmass of at most nine plots is a lake. Coast, Ocean and Ice can
/// share a Landmass because only the water flag matters for connectivity.
pub fn is_lake(game: &Game, plot: PlotId) -> bool {
    let board = &game.board;
    lake_from_water_knowledge(board.geometry(), plot, |id| {
        Some(board.get(id).is_some_and(is_water))
    }) == Some(true)
}

/// Classify a plot using only the supplied water flags. Missing facts leave
/// the result unresolved when both a lake and a non-lake are possible.
pub(crate) fn lake_from_water_knowledge(
    geometry: HexGeometry,
    plot: PlotId,
    water: impl Fn(PlotId) -> Option<bool>,
) -> Option<bool> {
    if plot.0 as usize >= geometry.plot_count() {
        return Some(false);
    }
    let origin = water(plot);
    if origin == Some(false) {
        return Some(false);
    }

    let mut unexplored_boundary = false;
    // Assume the origin is water. Even this case can sometimes rule out a lake
    // when the origin itself is uncharted.
    if exceeds_lake_size(geometry, plot, |id| match water(id) {
        Some(value) => value,
        None => {
            unexplored_boundary = true;
            false
        }
    }) {
        return Some(false);
    }
    origin?;
    if unexplored_boundary && exceeds_lake_size(geometry, plot, |id| water(id) != Some(false)) {
        return None;
    }
    Some(true)
}

/// The first ten connected plots suffice, so a traversal never scans a sea.
fn exceeds_lake_size(
    geometry: HexGeometry,
    origin: PlotId,
    mut water: impl FnMut(PlotId) -> bool,
) -> bool {
    let mut seen = [origin; MAX_LAKE_PLOTS];
    let mut count = 1;
    let mut index = 0;
    let mut neighbors = [origin; 6];
    while index < count {
        for &next in geometry.neighbors_into(seen[index], &mut neighbors) {
            if !seen[..count].contains(&next) && water(next) {
                if count == seen.len() {
                    return true;
                }
                seen[count] = next;
                count += 1;
            }
        }
        index += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::Board,
        model::{Feature, Plot, Terrain},
        rng::Rng,
        rules::Ruleset,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn water_names_use_role_pools_and_residual_sizes() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                map_size: MapSize::Standard,
                major_players: 2,
                city_states: 0,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let (america, japan) = (PlayerId(0), PlayerId(1));
        game.players.get_mut(america).unwrap().civilization = "america".into();
        game.players.get_mut(japan).unwrap().civilization = "japan".into();
        game.systems.geography = Default::default();
        game.board = Board::new(14, 1, false, Plot::default());
        game.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Coast;
        for plot in 2..13 {
            game.board.get_mut(PlotId(plot)).unwrap().terrain = Terrain::Ocean;
        }
        let ice = game.board.get_mut(PlotId(7)).unwrap();
        ice.terrain = Terrain::Coast;
        ice.feature = Some(Feature::Ice);
        initialize_water_territories(&mut game);

        let lake = WaterTerritoryId(PlotId(0));
        let ocean = WaterTerritoryId(PlotId(2));
        let state = &game.systems.geography.water_territories;
        assert_eq!(state.territories.len(), 2);
        assert_eq!(state.territories[&lake].role, WaterRole::Lake);
        assert_eq!(state.territories[&lake].measured_size, 1);
        assert_eq!(state.territories[&ocean].role, WaterRole::Ocean);
        assert_eq!(state.territories[&ocean].measured_size, 10);
        assert!(state.territories[&ocean].residual);
        assert_eq!(state.plots[&PlotId(7)], ocean);

        game.rng.gameplay = Rng::stock_gameplay(913_775);
        let mut expected = game.rng.gameplay.clone();
        let lake_names = [24, 30, 42, 79, 89, 101, 126, 139, 140, 142, 160, 162, 193];
        let lake_name = lake_names[expected.below(lake_names.len() as u32).unwrap() as usize];
        let ocean_name = expected.below(9).unwrap() as u16;
        discover_water_at(&mut game, america, PlotId(0));
        discover_water_at(&mut game, japan, PlotId(7));
        discover_water_at(&mut game, america, PlotId(2));
        let state = &game.systems.geography.water_territories;
        assert_eq!(
            state.territories[&lake].name,
            Some(NamedWater {
                name_ordinal: StockWaterNameOrdinal(lake_name),
                discoverer: america,
            })
        );
        assert_eq!(
            state.territories[&ocean].name,
            Some(NamedWater {
                name_ordinal: StockWaterNameOrdinal(ocean_name),
                discoverer: japan,
            })
        );
        assert_eq!(game.rng.gameplay, expected);
        validate_territories(&rules, &game).unwrap();
    }

    #[test]
    fn water_landmass_counts_ocean_ice_and_wrapped_connections() {
        let mut game = new_game(&Ruleset::stock(), GameConfig::default()).unwrap();
        game.board = Board::new(12, 1, true, Plot::default());
        game.systems.geography = Default::default();
        let coast = PlotId(0);
        let ice = PlotId(11);
        let shore = PlotId(1);
        game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
        for id in 4..12 {
            game.board.get_mut(PlotId(id)).unwrap().terrain = Terrain::Ocean;
        }
        game.board.get_mut(ice).unwrap().feature = Some(Feature::Ice);
        assert!(is_lake(&game, coast));
        assert!(is_lake(&game, ice));
        assert!(crate::geography::has_freshwater(&game, shore));
        assert!(!is_lake(&game, shore));
        assert!(!is_lake(&game, PlotId(12)));

        game.board.get_mut(PlotId(3)).unwrap().terrain = Terrain::Ocean;
        assert!(!is_lake(&game, coast));
        assert!(!is_lake(&game, ice));
        assert!(!crate::geography::has_freshwater(&game, shore));

        game.board.wrap_x = false;
        assert!(is_lake(&game, coast));
        assert!(is_lake(&game, ice));
        assert!(crate::geography::has_freshwater(&game, shore));
    }

    #[test]
    fn water_landmass_projection_uses_both_bounds_on_size() {
        let origin = PlotId(0);
        let tiny = HexGeometry::new(1, 2, true).unwrap();
        assert_eq!(
            lake_from_water_knowledge(tiny, origin, |id| (id == origin).then_some(true)),
            Some(true)
        );
        assert_eq!(lake_from_water_knowledge(tiny, origin, |_| None), None);

        let row = HexGeometry::new(12, 1, false).unwrap();
        let projection = |known_water, known_land| {
            lake_from_water_knowledge(row, origin, |id| {
                if id.0 < known_water {
                    Some(true)
                } else if id.0 == known_land {
                    Some(false)
                } else {
                    None
                }
            })
        };
        assert_eq!(projection(9, 11), None);
        assert_eq!(projection(9, 9), Some(true));
        assert_eq!(projection(10, 11), Some(false));
        assert_eq!(projection(0, 0), Some(false));
    }
}
