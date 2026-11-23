//! Discover and name Rivers registered by the map.
use crate::{
    hex::Board,
    ids::*,
    model::{Game, Key, PlayerKind, Terrain},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiverNameDefinition {
    pub key: Key,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub civilizations: Vec<Key>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedRiver {
    pub name_key: Key,
    pub discoverer: PlayerId,
    /// Land banks associated with this River when it was named.
    pub banks: BTreeSet<PlotId>,
}

/// The installed name definitions, in selection order.
pub fn catalog(rules: &Ruleset) -> &[RiverNameDefinition] {
    if let Some(definitions) = &rules.river_names {
        definitions
    } else if rules.id == crate::content::STOCK_RULESET_ID {
        &STOCK_NAMES
    } else {
        &[]
    }
}

/// Twenty-nine independently selected names, including thirteen civilization groups.
static STOCK_NAMES: LazyLock<Vec<RiverNameDefinition>> = LazyLock::new(|| {
    [
        ("connecticut", "Connecticut River", Some("america")),
        ("hudson", "Hudson River", Some("america")),
        ("darling", "Darling River", Some("australia")),
        ("murrumbidgee", "Murrumbidgee River", Some("australia")),
        ("sao_francisco", "São Francisco River", Some("brazil")),
        ("tocantins", "Tocantins River", Some("brazil")),
        ("fraser", "Fraser River", Some("canada")),
        ("mackenzie", "Mackenzie River", Some("canada")),
        ("pearl", "Pearl River", Some("china")),
        ("yangtze", "Yangtze River", Some("china")),
        ("nile", "Nile River", Some("egypt")),
        ("severn", "River Severn", Some("england")),
        ("trent", "River Trent", Some("england")),
        ("loire", "Loire River", Some("france")),
        ("seine", "Seine River", Some("france")),
        ("elbe", "Elbe River", Some("germany")),
        ("weser", "Weser River", Some("germany")),
        ("ganges", "Ganges River", Some("india")),
        ("narmada", "Narmada River", Some("india")),
        ("kiso", "Kiso River", Some("japan")),
        ("shinano", "Shinano River", Some("japan")),
        ("po", "Po River", Some("rome")),
        ("tiber", "Tiber River", Some("rome")),
        ("lena", "Lena River", Some("russia")),
        ("volga", "Volga River", Some("russia")),
        ("danube", "Danube River", None),
        ("mekong", "Mekong River", None),
        ("parana", "Paraná River", None),
        ("zambezi", "Zambezi River", None),
    ]
    .into_iter()
    .map(|(key, name, civilization)| RiverNameDefinition {
        key: key.into(),
        name: name.into(),
        civilizations: civilization.into_iter().map(str::to_owned).collect(),
    })
    .collect()
});

fn land_crossings(board: &Board) -> impl Iterator<Item = ((PlotId, PlotId), RiverId)> {
    let land = |plot| {
        board
            .get(plot)
            .is_some_and(|p| !matches!(p.terrain, Terrain::Coast | Terrain::Ocean))
    };
    board
        .river_registrations()
        .iter()
        .copied()
        .filter(move |&((a, b), _)| land(a) && land(b))
}

pub(crate) type PendingPlots = BTreeMap<PlotId, Vec<RiverId>>;

pub(crate) fn pending_plots(rules: &Ruleset, game: &Game) -> PendingPlots {
    let mut plots = BTreeMap::<_, Vec<_>>::new();
    if !game.board.river_registrations().is_empty()
        && game.systems.geography.river_names.len() < catalog(rules).len()
    {
        for ((a, b), river) in land_crossings(&game.board) {
            if !game.systems.geography.river_names.contains_key(&river) {
                for plot in [a, b] {
                    let rivers = plots.entry(plot).or_default();
                    if !rivers.contains(&river) {
                        rivers.push(river);
                    }
                }
            }
        }
    }
    plots
}

pub(crate) fn named_at<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    plot: PlotId,
) -> impl Iterator<Item = (RiverId, &'a str)> {
    game.board
        .river_ids_at(plot)
        .iter()
        .copied()
        .filter_map(move |river| {
            let named = game.systems.geography.river_names.get(&river)?;
            if !named.banks.contains(&plot) {
                return None;
            }
            let definition = catalog(rules)
                .iter()
                .find(|definition| definition.key == named.name_key)?;
            Some((river, definition.name.as_str()))
        })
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
        .map(|(_, player)| &player.civilization)
        .collect();
    let names = &mut game.systems.geography.river_names;
    let mut used: BTreeSet<_> = names.values().map(|name| name.name_key.clone()).collect();
    for id in ids {
        if names.contains_key(&id) {
            continue;
        }
        let available = || catalog(rules).iter().filter(|def| !used.contains(&def.key));
        let mut eligible: Vec<_> = available()
            .filter(|def| def.civilizations.contains(civilization))
            .collect();
        if eligible.is_empty() {
            eligible.extend(available().filter(|def| {
                !def.civilizations
                    .iter()
                    .any(|civ| other_civilizations.contains(civ))
            }));
        }
        let Some(index) = game.rng.gameplay.below_u64(eligible.len() as u64) else {
            // Further unnamed Rivers reached by this civilization use the same pool.
            break;
        };
        let name = eligible[index as usize].key.clone();
        used.insert(name.clone());
        let banks = land_crossings(&game.board)
            .filter(|&(_, river)| river == id)
            .flat_map(|((a, b), _)| [a, b])
            .collect();
        names.insert(
            id,
            NamedRiver {
                name_key: name,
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
            || rules.river_names.is_some()
                && definition
                    .civilizations
                    .iter()
                    .any(|civ| !rules.civilizations.contains_key(civ))
        {
            return Err("invalid River name definition".into());
        }
    }
    let mut used = BTreeSet::new();
    for (&river, name) in &game.systems.geography.river_names {
        if game.board.river_floodplains(river).is_none()
            || !definitions.contains(&name.name_key)
            || !used.insert(&name.name_key)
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
