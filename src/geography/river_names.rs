//! Discover and name Rivers registered by the map.
use crate::{
    hex::Board,
    ids::*,
    model::{Game, Key, PlayerKind, Terrain},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiverNameDefinition {
    pub key: Key,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub civilizations: Vec<Key>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedRiver {
    /// The authored or historical name key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name_key: Key,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock_name_ordinal: Option<StockRiverNameOrdinal>,
    pub discoverer: PlayerId,
    /// Land banks associated with this River when it was named.
    pub banks: BTreeSet<PlotId>,
}

/// A River's index in the stock Gathering Storm name table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StockRiverNameOrdinal(u16);

impl StockRiverNameOrdinal {
    pub fn ordinal(self) -> u16 {
        self.0
    }
}

const STOCK_NAME_COUNT: u16 = 259;

const STOCK_CIVILIZATION_NAMES: &[(&str, &[u16])] = &[
    (
        "america",
        &[11, 34, 35, 43, 118, 119, 140, 153, 163, 179, 197, 254],
    ),
    ("arabia", &[21, 53, 79, 132, 208, 231, 232, 233]),
    ("brazil", &[4, 105, 149, 164, 185, 210]),
    ("canada", &[14, 35, 56, 91, 104, 154, 179, 254]),
    ("china", &[8, 66, 151, 181, 194, 201, 243, 250, 251]),
    ("egypt", &[18, 39, 132, 177]),
    ("england", &[166, 169, 170, 171, 174, 175, 176, 206]),
    ("france", &[102, 117, 161, 162, 190]),
    ("germany", &[40, 51, 138, 161, 244]),
    ("greece", &[1, 54, 67, 112, 130, 196]),
    ("hungary", &[40, 95, 156, 209, 255]),
    ("inca", &[9, 16, 32, 107, 114, 155, 222, 239, 246]),
    ("india", &[28, 58, 61, 73, 86, 96, 129, 186, 249]),
    ("japan", &[0, 76, 92, 121, 193, 204, 205, 213]),
    ("kongo", &[36, 74, 84, 184, 219]),
    ("mali", &[20, 57, 131, 183, 191]),
    (
        "maori",
        &[
            87, 88, 113, 157, 158, 202, 214, 234, 235, 236, 237, 238, 245,
        ],
    ),
    ("norway", &[60, 65, 135, 146, 159]),
    ("ottoman", &[10, 93, 123, 180, 253]),
    ("phoenicia", &[25, 79, 101, 115, 145]),
    ("rome", &[12, 139, 152, 178, 207]),
    ("russia", &[8, 42, 45, 47, 99, 133, 136, 226, 229, 252]),
    ("scythia", &[47, 198, 226, 229]),
    ("spain", &[48, 50, 63, 64, 80, 199]),
    ("sumeria", &[44, 53, 62, 90, 208]),
    ("sweden", &[38, 72, 94, 103, 217]),
];

/// Authored name definitions in selection order.
pub fn catalog(rules: &Ruleset) -> &[RiverNameDefinition] {
    rules.river_names.as_deref().unwrap_or_default()
}

fn uses_stock_names(rules: &Ruleset) -> bool {
    rules.river_names.is_none() && rules.id == crate::content::STOCK_RULESET_ID
}

/// Standalone display labels for existing saves that used the earlier name keys.
const LEGACY_NAMES: &[(&str, &str)] = &[
    ("connecticut", "Connecticut River"),
    ("hudson", "Hudson River"),
    ("darling", "Darling River"),
    ("murrumbidgee", "Murrumbidgee River"),
    ("sao_francisco", "São Francisco River"),
    ("tocantins", "Tocantins River"),
    ("fraser", "Fraser River"),
    ("mackenzie", "Mackenzie River"),
    ("pearl", "Pearl River"),
    ("yangtze", "Yangtze River"),
    ("nile", "Nile River"),
    ("severn", "River Severn"),
    ("trent", "River Trent"),
    ("loire", "Loire River"),
    ("seine", "Seine River"),
    ("elbe", "Elbe River"),
    ("weser", "Weser River"),
    ("ganges", "Ganges River"),
    ("narmada", "Narmada River"),
    ("kiso", "Kiso River"),
    ("shinano", "Shinano River"),
    ("po", "Po River"),
    ("tiber", "Tiber River"),
    ("lena", "Lena River"),
    ("volga", "Volga River"),
    ("danube", "Danube River"),
    ("mekong", "Mekong River"),
    ("parana", "Paraná River"),
    ("zambezi", "Zambezi River"),
];

fn legacy_name(key: &str) -> Option<&'static str> {
    LEGACY_NAMES
        .iter()
        .find_map(|&(legacy, label)| (key == legacy).then_some(label))
}

fn land(board: &Board, plot: PlotId) -> bool {
    board
        .get(plot)
        .is_some_and(|p| !matches!(p.terrain, Terrain::Coast | Terrain::Ocean))
}

fn land_crossings(board: &Board) -> impl Iterator<Item = ((PlotId, PlotId), RiverId)> {
    board
        .shared_river_registrations()
        .filter(move |&((a, b), _)| {
            land(board, a) && land(board, b) && board.is_river_crossing(a, b)
        })
}

pub(crate) fn has_pending_plots(rules: &Ruleset, game: &Game) -> bool {
    let names = &game.systems.geography.river_names;
    if game.board.river_registrations().is_empty()
        || names.len() == game.board.rivers().len()
        || if uses_stock_names(rules) {
            names.len() >= usize::from(STOCK_NAME_COUNT)
                && names
                    .values()
                    .filter(|name| name.stock_name_ordinal.is_some())
                    .count()
                    == usize::from(STOCK_NAME_COUNT)
        } else {
            names.len() >= catalog(rules).len()
        }
    {
        return false;
    }
    land_crossings(&game.board).any(|(_, river)| !names.contains_key(&river))
}

pub(crate) fn pending_at(game: &Game, plot: PlotId) -> impl Iterator<Item = RiverId> + '_ {
    let board = &game.board;
    let names = &game.systems.geography.river_names;
    let bank_is_land = land(board, plot);
    board
        .river_crossings_at(plot)
        .iter()
        .filter_map(move |&(opposite, river)| {
            (bank_is_land
                && !names.contains_key(&river)
                && land(board, opposite)
                && board.is_river_crossing(plot, opposite))
            .then_some(river)
        })
}

pub(crate) fn records_at(
    game: &Game,
    plot: PlotId,
) -> impl Iterator<Item = (RiverId, &NamedRiver)> {
    game.board
        .river_ids_at(plot)
        .iter()
        .copied()
        .filter_map(move |river| {
            let named = game.systems.geography.river_names.get(&river)?;
            named.banks.contains(&plot).then_some((river, named))
        })
}

pub(crate) fn named_at<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    plot: PlotId,
) -> impl Iterator<Item = (RiverId, &'a str)> {
    records_at(game, plot).filter_map(move |(river, named)| {
        let label = if uses_stock_names(rules) {
            legacy_name(&named.name_key)
        } else {
            catalog(rules)
                .iter()
                .find(|definition| definition.key == named.name_key)
                .map(|definition| definition.name.as_str())
        }?;
        Some((river, label))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Name<'a> {
    Authored(&'a str),
    Stock(StockRiverNameOrdinal),
}

#[derive(Default)]
struct NamePools<'a> {
    preferred: Vec<Name<'a>>,
    fallback: Vec<Name<'a>>,
}

impl<'a> NamePools<'a> {
    fn stock(
        names: &BTreeMap<RiverId, NamedRiver>,
        civilization: &str,
        other_civilizations: &BTreeSet<&str>,
    ) -> Self {
        let used: BTreeSet<_> = names
            .values()
            .filter_map(|name| name.stock_name_ordinal)
            .collect();
        let mut reserved = BTreeSet::new();
        let mut preferred = &[][..];
        for &(civ, ordinals) in STOCK_CIVILIZATION_NAMES {
            if civ == civilization {
                preferred = ordinals;
            } else if other_civilizations.contains(civ) {
                reserved.extend(ordinals.iter().copied());
            }
        }
        let available = |ordinal| {
            let name = StockRiverNameOrdinal(ordinal);
            (!used.contains(&name)).then_some(Name::Stock(name))
        };
        Self {
            preferred: preferred.iter().copied().filter_map(available).collect(),
            fallback: (0..STOCK_NAME_COUNT)
                .filter(|ordinal| !reserved.contains(ordinal))
                .filter_map(available)
                .collect(),
        }
    }

    fn authored(
        rules: &'a Ruleset,
        names: &BTreeMap<RiverId, NamedRiver>,
        civilization: &str,
        other_civilizations: &BTreeSet<&str>,
    ) -> Self {
        let used: BTreeSet<_> = names.values().map(|name| name.name_key.as_str()).collect();
        let mut pools = Self::default();
        for definition in catalog(rules) {
            if used.contains(definition.key.as_str()) {
                continue;
            }
            let name = Name::Authored(&definition.key);
            if definition
                .civilizations
                .iter()
                .any(|civ| civ == civilization)
            {
                pools.preferred.push(name);
            }
            if !definition
                .civilizations
                .iter()
                .any(|civ| other_civilizations.contains(civ.as_str()))
            {
                pools.fallback.push(name);
            }
        }
        pools
    }

    fn draw(&mut self, rng: &mut crate::rng::Rng) -> Option<Name<'a>> {
        if let Some(index) = rng.below_u64(self.preferred.len() as u64) {
            let name = self.preferred.remove(index as usize);
            if let Some(index) = self.fallback.iter().position(|&entry| entry == name) {
                self.fallback.remove(index);
            }
            return Some(name);
        }
        let index = rng.below_u64(self.fallback.len() as u64)?;
        Some(self.fallback.remove(index as usize))
    }
}

pub(crate) fn discover_at(rules: &Ruleset, game: &mut Game, actor: PlayerId, plot: PlotId) {
    let mut rivers = Vec::new();
    for river in pending_at(game, plot) {
        if !rivers.contains(&river) {
            rivers.push(river);
        }
    }
    discover(rules, game, actor, rivers);
}

pub(crate) fn discover(rules: &Ruleset, game: &mut Game, actor: PlayerId, ids: Vec<RiverId>) {
    if ids.is_empty() {
        return;
    }
    let Some(player) = game.players.get(actor) else {
        return;
    };
    if !player.alive || player.kind != PlayerKind::Major {
        return;
    }
    let civilization = &player.civilization;
    // Eliminated majors remain in the roster and reserve their names.
    let other_civilizations: BTreeSet<_> = game
        .players
        .iter()
        .filter(|(_, player)| {
            player.kind == PlayerKind::Major && player.civilization != *civilization
        })
        .map(|(_, player)| player.civilization.as_str())
        .collect();
    let names = &mut game.systems.geography.river_names;
    let mut pools = if uses_stock_names(rules) {
        NamePools::stock(names, civilization, &other_civilizations)
    } else {
        NamePools::authored(rules, names, civilization, &other_civilizations)
    };

    for id in ids {
        if names.contains_key(&id) {
            continue;
        }
        let banks: BTreeSet<_> = land_crossings(&game.board)
            .filter(|&(_, river)| river == id)
            .flat_map(|((a, b), _)| [a, b])
            .collect();
        if banks.is_empty() {
            continue;
        }
        let Some(name) = pools.draw(&mut game.rng.gameplay) else {
            // Further unnamed Rivers reached by this civilization use the same pool.
            break;
        };
        let (name_key, stock_name_ordinal) = match name {
            Name::Authored(key) => (key.to_owned(), None),
            Name::Stock(ordinal) => (String::new(), Some(ordinal)),
        };
        names.insert(
            id,
            NamedRiver {
                name_key,
                stock_name_ordinal,
                discoverer: actor,
                banks,
            },
        );
    }
}

pub(super) fn validate(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let mut definitions = BTreeSet::new();
    for definition in catalog(rules) {
        if definition.key.is_empty()
            || definition.name.trim().is_empty()
            || !definitions.insert(&definition.key)
            || definition
                .civilizations
                .iter()
                .any(|civ| !rules.civilizations.contains_key(civ))
        {
            return Err("invalid River name definition".into());
        }
    }
    let mut used = BTreeSet::new();
    let mut used_stock = BTreeSet::new();
    for (&river, name) in &game.systems.geography.river_names {
        let valid_name = match name.stock_name_ordinal {
            Some(ordinal) => {
                uses_stock_names(rules)
                    && ordinal.0 < STOCK_NAME_COUNT
                    && name.name_key.is_empty()
                    && used_stock.insert(ordinal)
            }
            None => {
                (definitions.contains(&name.name_key)
                    || uses_stock_names(rules) && legacy_name(&name.name_key).is_some())
                    && used.insert(&name.name_key)
            }
        };
        if game.board.river_floodplains(river).is_none()
            || !valid_name
            || name.banks.is_empty()
            || name
                .banks
                .iter()
                .any(|&plot| !game.board.river_ids_at(plot).contains(&river))
            || !game
                .players
                .get(name.discoverer)
                .is_some_and(|p| p.kind == PlayerKind::Major)
        {
            return Err("invalid River name assignment".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    #[test]
    fn pending_banks_preserve_qualified_edge_order_after_terrain_changes() {
        use crate::{
            model::Plot,
            setup::{GameConfig, new_game},
        };

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        game.board = Board::new(4, 3, false, Plot::default());
        game.systems.geography.river_names.clear();
        let bank = PlotId(6);
        let neighbors = game.board.neighbors(bank);
        let [first, second] = [RiverId(11), RiverId(3)];
        for (&opposite, river) in neighbors.iter().zip([first, second, first, second]) {
            assert!(game.board.set_river_id(bank, opposite, river));
        }
        assert_eq!(game.board.river_ids_at(bank), [first, second]);

        for (terrain, candidates, order) in [
            (
                Terrain::Coast,
                &[second, first, second][..],
                [second, first],
            ),
            (
                Terrain::Grassland,
                &[first, second, first, second][..],
                [first, second],
            ),
        ] {
            game.board.get_mut(neighbors[0]).unwrap().terrain = terrain;
            assert!(has_pending_plots(&rules, &game));
            assert_eq!(pending_at(&game, bank).collect::<Vec<_>>(), candidates);
            let mut expected = game.clone();
            let mut actual = game.clone();
            discover(&rules, &mut expected, actor, order.to_vec());
            discover_at(&rules, &mut actual, actor, bank);
            assert_eq!(
                actual.systems.geography.river_names,
                expected.systems.geography.river_names
            );
            assert_eq!(actual.rng, expected.rng);
            assert!(!has_pending_plots(&rules, &actual));
        }

        assert!(game.board.set_river(bank, neighbors[0], false));
        assert_eq!(
            pending_at(&game, bank).collect::<Vec<_>>(),
            [second, first, second]
        );
    }

    #[test]
    fn stock_names_draw_the_exact_american_and_japanese_pools_in_order() {
        for (civilization, mut expected) in [
            (
                "america",
                vec![11, 34, 35, 43, 118, 119, 140, 153, 163, 179, 197, 254],
            ),
            ("japan", vec![0, 76, 92, 121, 193, 204, 205, 213]),
        ] {
            let mut pool = NamePools::stock(&BTreeMap::new(), civilization, &BTreeSet::new());
            let mut rng = Rng::stock_gameplay(913_775);
            let mut expected_rng = rng.clone();
            while !expected.is_empty() {
                let index = expected_rng.below(expected.len() as u32).unwrap() as usize;
                let ordinal = StockRiverNameOrdinal(expected.remove(index));
                assert_eq!(pool.draw(&mut rng), Some(Name::Stock(ordinal)));
                assert!(!pool.fallback.contains(&Name::Stock(ordinal)));
            }
            assert_eq!(rng, expected_rng);
        }
    }

    #[test]
    fn stock_fallback_excludes_used_ordinals_and_every_link_to_another_major() {
        // Scythia reserves 47, 226, and 229 even when their other linked
        // civilization, Russia, has no seat.
        let used = NamedRiver {
            name_key: String::new(),
            stock_name_ordinal: Some(StockRiverNameOrdinal(0)),
            discoverer: PlayerId(0),
            banks: BTreeSet::new(),
        };
        let names = BTreeMap::from([(RiverId(12), used)]);
        let mut pool = NamePools::stock(&names, "australia", &BTreeSet::from(["scythia"]));
        let mut expected: Vec<_> = (0..STOCK_NAME_COUNT)
            .filter(|ordinal| ![0, 47, 198, 226, 229].contains(ordinal))
            .collect();
        let mut rng = Rng::stock_gameplay(940_412);
        let mut expected_rng = rng.clone();
        while !expected.is_empty() {
            let index = expected_rng.below(expected.len() as u32).unwrap() as usize;
            assert_eq!(
                pool.draw(&mut rng),
                Some(Name::Stock(StockRiverNameOrdinal(expected.remove(index))))
            );
        }
        assert_eq!(pool.draw(&mut rng), None);
        assert_eq!(rng, expected_rng);
    }
}
