//! Definition-driven ownership normalization, an explicit approximate simulator profile.
use crate::{
    civilization::{ContentKind, infrastructure},
    ids::*,
    model::*,
    rules::Ruleset,
};
use std::collections::{BTreeMap, BTreeSet};

fn owns(player: &Player, declaration: &crate::civilization::UniqueContent) -> bool {
    declaration
        .civilization
        .as_ref()
        .is_none_or(|c| c == &player.civilization)
        && declaration
            .leader
            .as_ref()
            .is_none_or(|l| l == &player.leader)
}
fn recipient_kind(
    rules: &Ruleset,
    player: &Player,
    kind: ContentKind,
    key: &str,
) -> Result<String, String> {
    let family = infrastructure::root(rules, kind, key).map_err(|error| error.to_string())?;
    let mut applicable = vec![];
    for (candidate, declaration) in &rules.unique_content {
        if declaration.kind == kind
            && declaration.replaces.is_some()
            && owns(player, declaration)
            && infrastructure::root(rules, kind, candidate).map_err(|error| error.to_string())?
                == family
        {
            applicable.push(candidate);
        }
    }
    // Comparable ancestor aliases are one choice: select their most-specific
    // applicable leaf. Two incomparable applicable leaves are ambiguous.
    let leaves: Vec<_> = applicable
        .iter()
        .filter(|candidate| {
            !applicable.iter().any(|other| {
                other != *candidate
                    && infrastructure::matches_ancestor(rules, kind, other, candidate)
            })
        })
        .collect();
    match leaves.as_slice() {
        [] => Ok(family.into()),
        [leaf] => Ok(leaf.to_string()),
        _ => Err(format!(
            "ambiguous recipient infrastructure family: {family}"
        )),
    }
}

struct Site {
    id: DistrictId,
    kind: String,
    buildings: BTreeMap<String, String>,
}
pub(crate) struct Plan {
    city: CityId,
    removed: Vec<DistrictId>,
    sites: Vec<Site>,
    items: Vec<crate::production::ProductionInvestment>,
}
/// Snapshot/configuration and EndTurn admission boundary for automatic rebellion.
/// Caller has validated the replacement graph once; no mutation or Game clone.
pub(crate) fn validate_automatic_transfer_state(
    rules: &Ruleset,
    game: &Game,
) -> Result<(), String> {
    validate_automatic_transfers(rules, game, None)
}

fn free_cities_fallback() -> Player {
    Player {
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Player::default()
    }
}

fn free_cities<'a>(game: &'a Game, fallback: &'a Player) -> &'a Player {
    crate::lifecycle::free_cities_recipient(game).map_or(fallback, |(_, p)| p)
}

fn validate_automatic_transfers(
    rules: &Ruleset,
    game: &Game,
    owner: Option<PlayerId>,
) -> Result<(), String> {
    let fallback = free_cities_fallback();
    let free = free_cities(game, &fallback);
    // Reject ambiguous prospective Free Cities configuration even before a city
    // installs that family; ancestor aliases remain a single comparable choice.
    let mut families = BTreeSet::new();
    for (key, declaration) in &rules.unique_content {
        if matches!(
            declaration.kind,
            ContentKind::District | ContentKind::Building
        ) {
            let family = infrastructure::root(rules, declaration.kind, key)
                .map_err(|error| error.to_string())?;
            if families.insert((declaration.kind as u8, family)) {
                recipient_kind(rules, free, declaration.kind, family)
                    .map_err(|error| format!("unsupported automatic city transfer: {error}"))?;
            }
        }
    }
    validate_city_transfers(rules, game, free, owner)
}

/// Owned cities only. The ruleset families were checked when the simulator was built.
fn validate_city_transfers(
    rules: &Ruleset,
    game: &Game,
    free: &Player,
    owner: Option<PlayerId>,
) -> Result<(), String> {
    for (city, state) in game.cities.iter() {
        if owner.is_none_or(|owner| state.owner == owner)
            && game
                .players
                .get(state.owner)
                .is_some_and(|p| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
        {
            prepare_validated(rules, game, city, free)
                .map_err(|error| format!("unsupported automatic city transfer: {error}"))?;
        }
    }
    Ok(())
}
pub(crate) fn preflight_end_turn(
    rules: &Ruleset,
    game: &Game,
    owner: Option<PlayerId>,
) -> Result<(), String> {
    // Simulator construction validated the immutable ruleset and its prospective
    // Free Cities families, so only the cities that may transfer are rechecked here.
    let fallback = free_cities_fallback();
    validate_city_transfers(rules, game, free_cities(game, &fallback), owner)
}
/// Pure preflight, shared by command admission and the direct transfer helper.
pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    recipient: PlayerId,
) -> Result<Plan, String> {
    let player = game
        .players
        .get(recipient)
        .ok_or("unknown transfer recipient")?;
    prepare_for_player(rules, game, city, player)
}
pub(crate) fn prepare_for_player(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    player: &Player,
) -> Result<Plan, String> {
    infrastructure::validate_rules(rules)?;
    prepare_validated(rules, game, city, player)
}
fn prepare_validated(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    player: &Player,
) -> Result<Plan, String> {
    let state = game.cities.get(city).ok_or("unknown transfer city")?;
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let mut removed = vec![];
    let mut sites = vec![];
    for &id in &state.districts {
        let district = game.districts.get(id).ok_or("missing transfer district")?;
        if district.city != city {
            return Err("transfer district belongs to another city".into());
        }
        if stock && !crate::production::district_completed(district) {
            removed.push(id);
            continue;
        }
        let kind = recipient_kind(rules, player, ContentKind::District, &district.kind)?;
        let family = infrastructure::root(rules, ContentKind::District, &district.kind)
            .map_err(|error| error.to_string())?;
        if crate::ordinary_content::government_plaza_district(rules, &district.kind)
            || district.kind != family
                && kind != family
                && kind != district.kind.as_str()
                && rules
                    .unique_content
                    .get(district.kind.as_str())
                    .is_some_and(|u| !owns(player, u))
        {
            removed.push(id);
            continue;
        }
        let mut buildings = BTreeMap::new();
        let mut targets = BTreeSet::new();
        for old in district.buildings.installed() {
            let new = recipient_kind(rules, player, ContentKind::Building, old)?;
            if !targets.insert(new.clone()) {
                return Err("captured building inventory rekey collision".into());
            }
            if !infrastructure::matches_ancestor(
                rules,
                ContentKind::District,
                &kind,
                &rules.buildings[&new].district,
            ) {
                return Err("captured building requires a different district".into());
            }
            buildings.insert(old.clone(), new);
        }
        sites.push(Site {
            id,
            kind,
            buildings,
        });
    }
    let investments = if stock {
        &[]
    } else {
        state.production_bank.investments.as_slice()
    };
    // Authored linked reservations carry their own side kinds. Changing them
    // requires migrating the whole Canal plan.
    if investments.iter().any(|entry| {
        matches!(&entry.item,
        Production::Wonder { layout: WonderLayout::Canal(plan), .. }
        if plan.districts.iter().any(|side| removed.iter().any(|id|
            game.districts.get(*id).is_some_and(|d| d.plot == side.plot))
            || sites.iter().any(|site| game.districts.get(site.id).is_some_and(|d|
                d.plot == side.plot && d.kind != site.kind))))
    }) {
        return Err("unsupported captured normalization of linked reserved districts".into());
    }
    // Reuse exactly the ordinary removal owner's direct-site predicate. All
    // branches with indirect linked-side deletion were rejected above.
    let survives = |item: &Production| {
        !removed.iter().any(|id| {
            crate::production::district_order_removed(
                rules,
                *id,
                game.districts.get(*id).unwrap(),
                item,
            )
        })
    };
    let mut items = vec![];
    for entry in investments {
        if !survives(&entry.item) {
            continue;
        }
        let mut item = entry.item.clone();
        match &mut item {
            Production::District { kind, .. } => {
                let replacement = recipient_kind(rules, player, ContentKind::District, kind)?;
                if kind.as_str() != replacement {
                    *kind = game.district_kind_for_key(&replacement);
                }
            }
            Production::Building(key) => {
                let replacement = recipient_kind(rules, player, ContentKind::Building, key)?;
                if key.as_str() != replacement {
                    *key = game.building_kind_for_key(&replacement);
                }
            }
            Production::Repair(crate::tactics::RepairTarget::Building { building, .. }) => {
                *building = recipient_kind(rules, player, ContentKind::Building, building)?
            }
            _ => {}
        }
        if items
            .iter()
            .any(|entry: &crate::production::ProductionInvestment| entry.item == item)
        {
            return Err("captured production investment rekey collision".into());
        }
        let mut retained = entry.clone();
        retained.item = item;
        items.push(retained);
    }
    let building_keys = sites
        .iter()
        .flat_map(|site| site.buildings.clone())
        .collect();
    let removed_buildings = removed
        .iter()
        .flat_map(|id| {
            game.districts
                .get(*id)
                .unwrap()
                .buildings
                .installed()
                .cloned()
        })
        .collect();
    crate::culture::preflight_captured_works(game, city, &building_keys, &removed_buildings)?;
    Ok(Plan {
        city,
        removed,
        sites,
        items,
    })
}
pub(crate) fn apply(rules: &Ruleset, game: &mut Game, plan: Plan) -> BTreeMap<String, String> {
    for id in plan.removed {
        crate::lifecycle::remove_district(rules, game, id);
    }
    let mut building_keys = BTreeMap::new();
    for site in plan.sites {
        let mut kind = site.kind.into();
        game.bind_district_kind(&mut kind);
        let d = game.districts.get_mut(site.id).unwrap();
        d.kind = kind;
        d.buildings.rekey(&site.buildings);
        building_keys.extend(site.buildings);
    }
    let ids = game.cities.get(plan.city).unwrap().districts.clone();
    for id in ids {
        crate::fortifications::initialize_district(rules, game, id);
    }
    let state = game.cities.get_mut(plan.city).unwrap();
    // This is the complete preflighted surviving bank, with original receipts,
    // start turns and work. No zip/truncation or collision-merging can occur.
    state.production_bank.investments = plan.items;
    building_keys
}
