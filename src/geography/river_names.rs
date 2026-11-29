//! Discover and name Rivers registered by the map.
use crate::{
    hex::Board,
    ids::*,
    model::{CivilizationKind, Game, Key, PlayerKind, Terrain},
    rules::Ruleset,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error, ser::SerializeMap};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiverNameDefinition {
    pub key: Key,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub civilizations: Vec<CivilizationKind>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedRiver {
    #[serde(flatten)]
    name: RiverNameIdentity,
    pub discoverer: PlayerId,
    /// Land banks associated with this River when it was named.
    pub banks: BTreeSet<PlotId>,
}

impl NamedRiver {
    pub(crate) fn with_name_key(
        name_key: Key,
        discoverer: PlayerId,
        banks: BTreeSet<PlotId>,
    ) -> Self {
        Self {
            name: RiverNameIdentity::from_key(name_key),
            discoverer,
            banks,
        }
    }

    /// The key used by an authored catalog or a historical save.
    pub fn name_key(&self) -> Option<&str> {
        self.name.key()
    }

    pub fn stock_name_ordinal(&self) -> Option<StockRiverNameOrdinal> {
        match self.name {
            RiverNameIdentity::Stock(ordinal) => Some(ordinal),
            _ => None,
        }
    }
}

/// A River's index in the stock Gathering Storm name table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct StockRiverNameOrdinal(u16);

impl StockRiverNameOrdinal {
    pub fn ordinal(self) -> u16 {
        self.0
    }
}

impl TryFrom<u16> for StockRiverNameOrdinal {
    type Error = &'static str;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        if value < STOCK_NAME_COUNT {
            Ok(Self(value))
        } else {
            Err("unknown stock River name ordinal")
        }
    }
}

impl From<StockRiverNameOrdinal> for u16 {
    fn from(value: StockRiverNameOrdinal) -> Self {
        value.ordinal()
    }
}

const STOCK_NAME_COUNT: u16 = 259;

const STOCK_CIVILIZATION_NAMES: &[(CivilizationKind, &[u16])] = &[
    (
        CivilizationKind::America,
        &[11, 34, 35, 43, 118, 119, 140, 153, 163, 179, 197, 254],
    ),
    (
        CivilizationKind::Arabia,
        &[21, 53, 79, 132, 208, 231, 232, 233],
    ),
    (CivilizationKind::Brazil, &[4, 105, 149, 164, 185, 210]),
    (
        CivilizationKind::Canada,
        &[14, 35, 56, 91, 104, 154, 179, 254],
    ),
    (
        CivilizationKind::China,
        &[8, 66, 151, 181, 194, 201, 243, 250, 251],
    ),
    (CivilizationKind::Egypt, &[18, 39, 132, 177]),
    (
        CivilizationKind::England,
        &[166, 169, 170, 171, 174, 175, 176, 206],
    ),
    (CivilizationKind::France, &[102, 117, 161, 162, 190]),
    (CivilizationKind::Germany, &[40, 51, 138, 161, 244]),
    (CivilizationKind::Greece, &[1, 54, 67, 112, 130, 196]),
    (CivilizationKind::Hungary, &[40, 95, 156, 209, 255]),
    (
        CivilizationKind::Inca,
        &[9, 16, 32, 107, 114, 155, 222, 239, 246],
    ),
    (
        CivilizationKind::India,
        &[28, 58, 61, 73, 86, 96, 129, 186, 249],
    ),
    (
        CivilizationKind::Japan,
        &[0, 76, 92, 121, 193, 204, 205, 213],
    ),
    (CivilizationKind::Kongo, &[36, 74, 84, 184, 219]),
    (CivilizationKind::Mali, &[20, 57, 131, 183, 191]),
    (
        CivilizationKind::Maori,
        &[
            87, 88, 113, 157, 158, 202, 214, 234, 235, 236, 237, 238, 245,
        ],
    ),
    (CivilizationKind::Norway, &[60, 65, 135, 146, 159]),
    (CivilizationKind::Ottoman, &[10, 93, 123, 180, 253]),
    (CivilizationKind::Phoenicia, &[25, 79, 101, 115, 145]),
    (CivilizationKind::Rome, &[12, 139, 152, 178, 207]),
    (
        CivilizationKind::Russia,
        &[8, 42, 45, 47, 99, 133, 136, 226, 229, 252],
    ),
    (CivilizationKind::Scythia, &[47, 198, 226, 229]),
    (CivilizationKind::Spain, &[48, 50, 63, 64, 80, 199]),
    (CivilizationKind::Sumeria, &[44, 53, 62, 90, 208]),
    (CivilizationKind::Sweden, &[38, 72, 94, 103, 217]),
];

/// Authored name definitions in selection order.
pub fn catalog(rules: &Ruleset) -> &[RiverNameDefinition] {
    rules.river_names.as_deref().unwrap_or_default()
}

fn uses_stock_names(rules: &Ruleset) -> bool {
    rules.river_names.is_none()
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct LegacyRiverName(usize);

impl LegacyRiverName {
    fn from_key(key: &str) -> Option<Self> {
        LEGACY_NAMES
            .iter()
            .position(|&(entry, _)| entry == key)
            .map(Self)
    }

    fn key(self) -> &'static str {
        LEGACY_NAMES[self.0].0
    }

    fn label(self) -> &'static str {
        LEGACY_NAMES[self.0].1
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RiverNameIdentity {
    Stock(StockRiverNameOrdinal),
    Legacy(LegacyRiverName),
    Authored(Key),
}

impl RiverNameIdentity {
    fn from_key(key: Key) -> Self {
        // A catalog may reuse a historical key. The selected rules resolve its label.
        match LegacyRiverName::from_key(&key) {
            Some(legacy) => Self::Legacy(legacy),
            None => Self::Authored(key),
        }
    }

    fn key(&self) -> Option<&str> {
        match self {
            Self::Stock(_) => None,
            Self::Legacy(legacy) => Some(legacy.key()),
            Self::Authored(key) => Some(key),
        }
    }
}

impl Serialize for RiverNameIdentity {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Keep the existing fields at the NamedRiver record level.
        let mut map = serializer.serialize_map(Some(1))?;
        match self {
            Self::Stock(ordinal) => map.serialize_entry("stock_name_ordinal", ordinal)?,
            Self::Legacy(legacy) => map.serialize_entry("name_key", legacy.key())?,
            Self::Authored(key) => map.serialize_entry("name_key", key)?,
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for RiverNameIdentity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            #[serde(default)]
            name_key: Key,
            #[serde(default)]
            stock_name_ordinal: Option<StockRiverNameOrdinal>,
        }

        let wire = Wire::deserialize(deserializer)?;
        match (wire.stock_name_ordinal, wire.name_key.is_empty()) {
            (Some(ordinal), true) => Ok(Self::Stock(ordinal)),
            (None, false) => Ok(Self::from_key(wire.name_key)),
            _ => Err(D::Error::custom("invalid River name identity")),
        }
    }
}

fn land(board: &Board, plot: PlotId) -> bool {
    board
        .get(plot)
        .is_some_and(|p| !matches!(p.terrain, Terrain::Coast | Terrain::Ocean))
}

fn land_crossings(
    board: &Board,
    mut includes: impl FnMut(RiverId) -> bool,
) -> impl Iterator<Item = (PlotId, PlotId)> {
    board
        .river_registrations()
        .iter()
        .filter_map(move |&registration| {
            if !includes(registration.river()) {
                return None;
            }
            let [Some(a), Some(b)] = registration.banks(board) else {
                return None;
            };
            (land(board, a) && land(board, b) && board.is_river_crossing(a, b)).then_some((a, b))
        })
}

pub(crate) fn has_available_names(rules: &Ruleset, game: &Game) -> bool {
    let names = &game.systems.geography.river_names;
    if game.board.river_edges.is_empty()
        || game.board.river_registrations().is_empty()
        || names.len() == game.board.rivers().len()
    {
        return false;
    }
    if uses_stock_names(rules) {
        names.len() < usize::from(STOCK_NAME_COUNT)
            || names
                .values()
                .filter(|name| name.stock_name_ordinal().is_some())
                .count()
                != usize::from(STOCK_NAME_COUNT)
    } else {
        names.len() < catalog(rules).len()
    }
}

pub(crate) fn has_unnamed_land_crossing(game: &Game) -> bool {
    land_crossings(&game.board, |river| {
        !game.systems.geography.river_names.contains_key(&river)
    })
    .next()
    .is_some()
}

pub(crate) fn pending_at(game: &Game, plot: PlotId) -> impl Iterator<Item = RiverId> + '_ {
    let board = &game.board;
    let names = &game.systems.geography.river_names;
    let banks = board.river_crossings_at(plot);
    let banks = if !banks.is_empty() && land(board, plot) {
        banks
    } else {
        &[]
    };
    banks.iter().filter_map(move |&(opposite, river)| {
        (!names.contains_key(&river)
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
            match named.name {
                RiverNameIdentity::Legacy(legacy) => Some(legacy.label()),
                _ => None,
            }
        } else {
            let key = named.name_key()?;
            catalog(rules)
                .iter()
                .find(|definition| definition.key == key)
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
        civilization: Option<CivilizationKind>,
        other_civilizations: &BTreeSet<CivilizationKind>,
    ) -> Self {
        let used: BTreeSet<_> = names
            .values()
            .filter_map(NamedRiver::stock_name_ordinal)
            .collect();
        let mut reserved = BTreeSet::new();
        let mut preferred = &[][..];
        for &(civ, ordinals) in STOCK_CIVILIZATION_NAMES {
            if Some(civ) == civilization {
                preferred = ordinals;
            } else if other_civilizations.contains(&civ) {
                reserved.extend(ordinals.iter().copied().map(StockRiverNameOrdinal));
            }
        }
        let available = |name| (!used.contains(&name)).then_some(Name::Stock(name));
        Self {
            preferred: preferred
                .iter()
                .copied()
                .map(StockRiverNameOrdinal)
                .filter_map(available)
                .collect(),
            fallback: (0..STOCK_NAME_COUNT)
                .map(StockRiverNameOrdinal)
                .filter(|ordinal| !reserved.contains(ordinal))
                .filter_map(available)
                .collect(),
        }
    }

    fn authored(
        rules: &'a Ruleset,
        names: &BTreeMap<RiverId, NamedRiver>,
        civilization: Option<CivilizationKind>,
        other_civilizations: &BTreeSet<CivilizationKind>,
    ) -> Self {
        let used: BTreeSet<_> = names.values().filter_map(NamedRiver::name_key).collect();
        let mut pools = Self::default();
        for definition in catalog(rules) {
            if used.contains(definition.key.as_str()) {
                continue;
            }
            let name = Name::Authored(&definition.key);
            if definition
                .civilizations
                .iter()
                .any(|civ| Some(*civ) == civilization)
            {
                pools.preferred.push(name);
            }
            if !definition
                .civilizations
                .iter()
                .any(|civ| other_civilizations.contains(civ))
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
    let civilization = player.major_civilization();
    // Eliminated majors remain in the roster and reserve their names.
    let other_civilizations: BTreeSet<_> = game
        .players
        .iter()
        .filter(|(_, player)| {
            player.kind == PlayerKind::Major && player.major_civilization() != civilization
        })
        .filter_map(|(_, player)| player.major_civilization())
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
        let banks: BTreeSet<_> = land_crossings(&game.board, |river| river == id)
            .flat_map(|(a, b)| [a, b])
            .collect();
        if banks.is_empty() {
            continue;
        }
        let Some(name) = pools.draw(&mut game.rng.gameplay) else {
            // Further unnamed Rivers reached by this civilization use the same pool.
            break;
        };
        let record = match name {
            Name::Authored(key) => NamedRiver::with_name_key(key.to_owned(), actor, banks),
            Name::Stock(ordinal) => NamedRiver {
                name: RiverNameIdentity::Stock(ordinal),
                discoverer: actor,
                banks,
            },
        };
        names.insert(id, record);
    }
}

pub(super) fn validate(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let mut definitions = BTreeSet::new();
    for definition in catalog(rules) {
        if definition.key.is_empty()
            || definition.name.trim().is_empty()
            || !definitions.insert(definition.key.as_str())
            || definition
                .civilizations
                .iter()
                .any(|civ| !rules.civilizations.contains_key(*civ))
        {
            return Err("invalid River name definition".into());
        }
    }
    let mut used = BTreeSet::new();
    for (&river, name) in &game.systems.geography.river_names {
        let valid_name = if uses_stock_names(rules) {
            matches!(
                name.name,
                RiverNameIdentity::Stock(_) | RiverNameIdentity::Legacy(_)
            )
        } else {
            name.name_key().is_some_and(|key| definitions.contains(key))
        };
        if game.board.river_floodplains(river).is_none()
            || !valid_name
            || !used.insert(&name.name)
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
    fn river_discovery_uses_live_land_crossings_and_deduplicates_wrapped_banks() {
        use crate::hex::{OwnedRiverEdge, RiverFlow, RiverSide};

        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(&rules, crate::setup::GameConfig::default()).unwrap();
        game.board = Board::new(6, 2, true, Default::default());
        game.systems.geography.river_names.clear();
        let actor = game.active_player;
        let named = RiverId(72);
        let pending = RiverId(4);
        assert!(game.board.set_river_id(PlotId(1), PlotId(2), named));
        discover_at(&rules, &mut game, actor, PlotId(1));
        let record = game.systems.geography.river_names[&named].clone();
        let mut expected_rng = game.rng.clone();

        let wrapped = OwnedRiverEdge {
            owner: PlotId(5),
            side: RiverSide::East,
        };
        assert_eq!(wrapped.opposite(&game.board), Some(PlotId(0)));
        for _ in 0..2 {
            game.board
                .register_native_river_edge(wrapped, RiverFlow::North, pending);
        }
        let border = OwnedRiverEdge {
            owner: PlotId(4),
            side: RiverSide::Southwest,
        };
        assert_eq!(border.opposite(&game.board), None);
        game.board
            .register_native_river_edge(border, RiverFlow::South, pending);
        assert!(has_unnamed_land_crossing(&game));
        game.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Coast;
        assert!(!has_unnamed_land_crossing(&game));
        assert!(pending_at(&game, PlotId(5)).next().is_none());
        game.board.clear_native_river_flags_at(PlotId(0));
        game.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Grassland;
        assert!(!has_unnamed_land_crossing(&game));
        discover_at(&rules, &mut game, actor, PlotId(5));
        assert_eq!(game.rng.gameplay, expected_rng.gameplay);

        game.board
            .register_native_river_edge(wrapped, RiverFlow::North, pending);
        assert!(has_unnamed_land_crossing(&game));
        discover_at(&rules, &mut game, actor, PlotId(5));
        assert_eq!(game.systems.geography.river_names[&named], record);
        let discovered = &game.systems.geography.river_names[&pending];
        assert_eq!(discovered.discoverer, actor);
        assert_eq!(discovered.banks, BTreeSet::from([PlotId(0), PlotId(5)]));
        assert!(!has_unnamed_land_crossing(&game));

        assert!(discovered.stock_name_ordinal().is_some());
        expected_rng.gameplay.below(1).unwrap();
        assert_eq!(game.rng, expected_rng);
    }

    #[test]
    fn river_name_records_preserve_stock_historical_and_authored_wire() {
        let stock = r#"{"stock_name_ordinal":258,"discoverer":0,"banks":[1,2]}"#;
        let legacy = r#"{"name_key":"nile","discoverer":0,"banks":[1,2]}"#;
        let authored = r#"{"name_key":"Nile","discoverer":0,"banks":[1,2]}"#;
        for (json, key, ordinal) in [
            (stock, None, Some(258)),
            (legacy, Some("nile"), None),
            (authored, Some("Nile"), None),
        ] {
            let record: NamedRiver = serde_json::from_str(json).unwrap();
            assert_eq!(record.name_key(), key);
            assert_eq!(record.stock_name_ordinal().map(u16::from), ordinal);
            assert_eq!(serde_json::to_string(&record).unwrap(), json);
        }

        let stock_with_empty_key =
            r#"{"name_key":"","stock_name_ordinal":258,"discoverer":0,"banks":[1,2]}"#;
        let record: NamedRiver = serde_json::from_str(stock_with_empty_key).unwrap();
        assert_eq!(serde_json::to_string(&record).unwrap(), stock);
    }

    #[test]
    fn river_name_records_reject_missing_conflicting_and_out_of_range_identities() {
        for json in [
            r#"{"discoverer":0,"banks":[1,2]}"#,
            r#"{"name_key":"nile","stock_name_ordinal":0,"discoverer":0,"banks":[1,2]}"#,
            r#"{"stock_name_ordinal":259,"discoverer":0,"banks":[1,2]}"#,
        ] {
            assert!(serde_json::from_str::<NamedRiver>(json).is_err(), "{json}");
        }
    }

    #[test]
    fn stock_names_draw_the_exact_american_and_japanese_pools_in_order() {
        for (civilization, mut expected) in [
            (
                Some(CivilizationKind::America),
                vec![11, 34, 35, 43, 118, 119, 140, 153, 163, 179, 197, 254],
            ),
            (
                Some(CivilizationKind::Japan),
                vec![0, 76, 92, 121, 193, 204, 205, 213],
            ),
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
}
