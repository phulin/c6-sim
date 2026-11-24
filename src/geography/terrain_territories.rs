//! Terrain territories fixed at map setup and named when first discovered.
use crate::{
    content::STOCK_RULESET_ID,
    hex::Board,
    ids::{PlayerId, PlotId},
    model::{Game, MapSize, PlayerKind, Terrain},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The first plot of a connected Desert territory in row-major order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DesertTerritoryId(pub PlotId);

/// A Desert name's index in the stock Gathering Storm name table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StockDesertNameOrdinal(u16);

impl StockDesertNameOrdinal {
    pub fn ordinal(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedDesert {
    pub name_ordinal: StockDesertNameOrdinal,
    pub discoverer: PlayerId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesertTerritory {
    /// Native land territory size excludes its first plot.
    pub measured_size: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<NamedDesert>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub desert_plots: BTreeMap<PlotId, DesertTerritoryId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deserts: BTreeMap<DesertTerritoryId, DesertTerritory>,
}

impl State {
    pub(super) fn is_empty(&self) -> bool {
        self.desert_plots.is_empty() && self.deserts.is_empty()
    }
}

const STOCK_NAME_COUNT: u16 = 50;
const STOCK_CIVILIZATION_NAMES: &[(&str, &[u16])] = &[("america", &[7, 8, 14, 28, 42])];

fn stock_civilization_names(civilization: &str) -> &'static [u16] {
    STOCK_CIVILIZATION_NAMES
        .iter()
        .find_map(|&(key, names)| (key == civilization).then_some(names))
        .unwrap_or_default()
}

fn minimum_measured_size(map_size: MapSize) -> Option<usize> {
    match map_size {
        MapSize::Duel => Some(3),
        MapSize::Standard => Some(4),
        _ => None,
    }
}

/// Register the Desert partition on the final board before opening sight.
pub(crate) fn initialize(game: &mut Game) {
    if game.ruleset_id == STOCK_RULESET_ID
        && minimum_measured_size(game.map_size).is_some()
        && game.systems.geography.terrain_territories.is_empty()
    {
        game.systems.geography.terrain_territories = partition_deserts(&game.board);
    }
}

fn partition_deserts(board: &Board) -> State {
    let mut state = State::default();
    let mut remaining: BTreeSet<_> = board
        .ids()
        .filter(|&id| {
            board
                .get(id)
                .is_some_and(|tile| tile.terrain == Terrain::Desert)
        })
        .collect();
    let geometry = board.geometry();
    let mut neighbors = [PlotId(0); 6];
    while let Some(seed) = remaining.pop_first() {
        let id = DesertTerritoryId(seed);
        let mut stack = vec![seed];
        let mut measured_size = 0;
        while let Some(plot) = stack.pop() {
            state.desert_plots.insert(plot, id);
            for &neighbor in geometry.neighbors_into(plot, &mut neighbors) {
                if remaining.remove(&neighbor) {
                    stack.push(neighbor);
                    measured_size += 1;
                }
            }
        }
        state.deserts.insert(
            id,
            DesertTerritory {
                measured_size,
                name: None,
            },
        );
    }
    state
}

fn candidates(game: &Game, actor: PlayerId, civilization: &str) -> Vec<StockDesertNameOrdinal> {
    let mut unavailable: BTreeSet<_> = game
        .systems
        .geography
        .terrain_territories
        .deserts
        .values()
        .filter_map(|territory| territory.name.map(|name| name.name_ordinal.0))
        .collect();
    let preferred: Vec<_> = stock_civilization_names(civilization)
        .iter()
        .copied()
        .filter(|ordinal| !unavailable.contains(ordinal))
        .map(StockDesertNameOrdinal)
        .collect();
    if !preferred.is_empty() {
        return preferred;
    }

    // Eliminated majors remain in the roster and continue to reserve names.
    for (_, player) in game
        .players
        .iter()
        .filter(|(id, player)| *id != actor && player.kind == PlayerKind::Major)
    {
        unavailable.extend(stock_civilization_names(&player.civilization));
    }
    (0..STOCK_NAME_COUNT)
        .filter(|ordinal| !unavailable.contains(ordinal))
        .map(StockDesertNameOrdinal)
        .collect()
}

/// Assign one globally unused Desert name from a major player's positive sight callback.
pub(crate) fn discover_at(game: &mut Game, actor: PlayerId, plot: PlotId) {
    if !pending_at(game, plot) {
        return;
    }
    let id = game.systems.geography.terrain_territories.desert_plots[&plot];
    let Some(player) = game.players.get(actor) else {
        return;
    };
    if !player.alive || player.kind != PlayerKind::Major {
        return;
    }

    let names = candidates(game, actor, &player.civilization);
    let Some(ticket) = game.rng.gameplay.below(names.len() as u32) else {
        return;
    };
    game.systems
        .geography
        .terrain_territories
        .deserts
        .get_mut(&id)
        .unwrap()
        .name = Some(NamedDesert {
        name_ordinal: names[ticket as usize],
        discoverer: actor,
    });
}

pub(crate) fn has_pending_territories(game: &Game) -> bool {
    minimum_measured_size(game.map_size).is_some_and(|minimum| {
        game.systems
            .geography
            .terrain_territories
            .deserts
            .values()
            .any(|territory| territory.measured_size >= minimum && territory.name.is_none())
    })
}

pub(crate) fn pending_at(game: &Game, plot: PlotId) -> bool {
    let state = &game.systems.geography.terrain_territories;
    state
        .desert_plots
        .get(&plot)
        .and_then(|id| state.deserts.get(id))
        .is_some_and(|territory| {
            territory.name.is_none()
                && minimum_measured_size(game.map_size)
                    .is_some_and(|minimum| territory.measured_size >= minimum)
        })
}

pub(super) fn validate(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let state = &game.systems.geography.terrain_territories;
    if state.is_empty() {
        return Ok(());
    }
    let minimum = minimum_measured_size(game.map_size)
        .filter(|_| rules.id == STOCK_RULESET_ID)
        .ok_or("Desert territories require a supported stock map size")?;
    let mut sizes = BTreeMap::<DesertTerritoryId, usize>::new();
    for (&plot, &id) in &state.desert_plots {
        if plot < id.0 || game.board.get(plot).is_none() || !state.deserts.contains_key(&id) {
            return Err("invalid Desert territory membership".into());
        }
        *sizes.entry(id).or_default() += 1;
    }
    let mut used_names = BTreeSet::new();
    for (&id, territory) in &state.deserts {
        if state.desert_plots.get(&id.0) != Some(&id)
            || sizes.get(&id).map(|size| size - 1) != Some(territory.measured_size)
        {
            return Err("invalid Desert territory size or seed".into());
        }
        if let Some(name) = territory.name
            && (territory.measured_size < minimum
                || name.name_ordinal.0 >= STOCK_NAME_COUNT
                || !used_names.insert(name.name_ordinal)
                || game
                    .players
                    .get(name.discoverer)
                    .is_none_or(|player| player.kind != PlayerKind::Major))
        {
            return Err("invalid Desert name assignment".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        civilization::CivilizationSelection,
        model::Plot,
        rng::Rng,
        setup::{GameConfig, new_game_with_roster},
    };

    const AMERICA: PlayerId = PlayerId(0);
    const JAPAN: PlayerId = PlayerId(1);

    fn game(rules: &Ruleset, map_size: MapSize, board: Board) -> Game {
        let mut game = new_game_with_roster(
            rules,
            GameConfig {
                map_size,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
            &[
                CivilizationSelection {
                    civilization: "america".into(),
                    leader: "teddy_roosevelt".into(),
                },
                CivilizationSelection {
                    civilization: "japan".into(),
                    leader: "hojo_tokimune".into(),
                },
            ],
        )
        .unwrap();
        game.board = board;
        game.systems.geography = Default::default();
        game.rng.gameplay = Rng::stock_gameplay(913_775);
        initialize(&mut game);
        game
    }

    fn desert_row(width: u32, wrap_x: bool, desert_plots: impl IntoIterator<Item = u32>) -> Board {
        let mut board = Board::new(width, 1, wrap_x, Plot::default());
        for plot in desert_plots {
            board.plots[plot as usize].terrain = Terrain::Desert;
        }
        board
    }

    fn name(game: &Game, seed: u32) -> Option<NamedDesert> {
        game.systems.geography.terrain_territories.deserts[&DesertTerritoryId(PlotId(seed))].name
    }

    #[test]
    fn partition_groups_flat_and_hills_across_hex_rows_and_wrapped_edges() {
        let mut board = Board::new(8, 2, true, Plot::default());
        for plot in [0, 3, 4, 6, 7, 8, 12] {
            board.plots[plot].terrain = Terrain::Desert;
        }
        board.plots[7].hills = true;
        board.plots[5].terrain = Terrain::Mountain;
        let state = partition_deserts(&board);
        for (seed, members) in [(0, &[0, 6, 7, 8][..]), (3, &[3, 4, 12][..])] {
            let id = DesertTerritoryId(PlotId(seed));
            assert_eq!(state.deserts[&id].measured_size, members.len() - 1);
            for &plot in members {
                assert_eq!(state.desert_plots[&PlotId(plot)], id);
            }
        }
        assert_eq!(state.deserts.len(), 2);
        assert!(!state.desert_plots.contains_key(&PlotId(5)));

        board.wrap_x = false;
        let unwrapped = partition_deserts(&board);
        assert_eq!(unwrapped.deserts.len(), 3);
        assert_eq!(
            unwrapped.desert_plots[&PlotId(7)],
            DesertTerritoryId(PlotId(6))
        );
    }

    #[test]
    fn discovery_threshold_counts_nonseed_plots_and_allows_first_sight_of_seed() {
        let rules = Ruleset::stock();
        let board = desert_row(16, false, (0..3).chain(4..8).chain(10..15));
        for (map_size, seeds_to_name) in [
            (MapSize::Duel, &[4, 10][..]),
            (MapSize::Standard, &[10][..]),
        ] {
            let mut game = game(&rules, map_size, board.clone());
            let mut expected_rng = game.rng.gameplay.clone();
            let mut preferred = vec![7, 8, 14, 28, 42];
            for seed in [0, 4, 10] {
                discover_at(&mut game, AMERICA, PlotId(seed));
                if seeds_to_name.contains(&seed) {
                    let ticket = expected_rng.below(preferred.len() as u32).unwrap() as usize;
                    assert_eq!(
                        name(&game, seed).unwrap().name_ordinal.0,
                        preferred.remove(ticket)
                    );
                } else {
                    assert_eq!(name(&game, seed), None);
                }
                assert_eq!(game.rng.gameplay, expected_rng);
            }
        }
    }

    #[test]
    fn name_pools_preserve_order_reserve_eliminated_majors_and_never_reset() {
        let rules = Ruleset::stock();
        let board = desert_row(255, false, (0..255).filter(|plot| plot % 5 < 4));
        let mut game = game(&rules, MapSize::Duel, board);
        let mut expected_rng = game.rng.gameplay.clone();
        let mut preferred = vec![7, 8, 14, 28, 42];
        let mut fallback: Vec<_> = (0..50)
            .filter(|ordinal| !preferred.contains(ordinal))
            .collect();
        game.players.get_mut(AMERICA).unwrap().alive = false;
        assert_eq!(
            candidates(&game, JAPAN, "japan")
                .iter()
                .map(|ordinal| ordinal.0)
                .collect::<Vec<_>>(),
            fallback
        );
        game.players.get_mut(AMERICA).unwrap().alive = true;

        for (region, seed) in (0..255).step_by(5).enumerate() {
            let (actor, expected_pool) = match region {
                0 => (JAPAN, &mut fallback),
                1..=5 => (AMERICA, &mut preferred),
                6 => (AMERICA, &mut fallback),
                _ => (JAPAN, &mut fallback),
            };
            let expected = expected_rng
                .below(expected_pool.len() as u32)
                .map(|ticket| NamedDesert {
                    name_ordinal: StockDesertNameOrdinal(expected_pool.remove(ticket as usize)),
                    discoverer: actor,
                });
            discover_at(&mut game, actor, PlotId(seed + 3));
            assert_eq!(name(&game, seed), expected);
            assert_eq!(game.rng.gameplay, expected_rng);
        }
        assert_eq!(name(&game, 250), None);
        validate(&rules, &game).unwrap();
    }

    #[test]
    fn named_territory_is_global_and_membership_survives_terrain_change_and_save() {
        let rules = Ruleset::stock();
        let board = desert_row(5, false, 0..4);
        let mut game = game(&rules, MapSize::Duel, board);
        let before = game.rng.gameplay.clone();
        let minor = game.players.insert(crate::model::Player {
            kind: PlayerKind::CityState,
            alive: true,
            ..Default::default()
        });
        discover_at(&mut game, minor, PlotId(1));
        assert_eq!(name(&game, 0), None);
        assert_eq!(game.rng.gameplay, before);

        game.board.plots[1].terrain = Terrain::Mountain;
        discover_at(&mut game, AMERICA, PlotId(1));
        let first_name = name(&game, 0).unwrap();
        assert_eq!(first_name.discoverer, AMERICA);
        let after = game.rng.gameplay.clone();
        discover_at(&mut game, JAPAN, PlotId(3));
        assert_eq!(name(&game, 0), Some(first_name));
        assert_eq!(game.rng.gameplay, after);
        let json = serde_json::to_value(&game.systems.geography).unwrap();
        game.systems.geography = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(name(&game, 0), Some(first_name));
        validate(&rules, &game).unwrap();

        let mut legacy = json;
        legacy
            .as_object_mut()
            .unwrap()
            .remove("terrain_territories");
        game.systems.geography = serde_json::from_value(legacy).unwrap();
        assert!(game.systems.geography.terrain_territories.is_empty());
        validate(&rules, &game).unwrap();
    }
}
