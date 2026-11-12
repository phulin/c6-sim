//! Definition-driven ownership normalization, an explicit approximate simulator profile.
use crate::{civilization::ContentKind, ids::*, model::*, rules::Ruleset};
use std::collections::{BTreeMap, BTreeSet};

fn exists(rules: &Ruleset, kind: ContentKind, key: &str) -> bool {
    match kind {
        ContentKind::District => rules.districts.contains_key(key),
        ContentKind::Building => rules.buildings.contains_key(key),
        _ => false,
    }
}
fn base(rules: &Ruleset, kind: ContentKind, key: &str) -> Result<String, String> {
    let mut seen = BTreeSet::new();
    let mut current = key;
    loop {
        if !exists(rules, kind, current) || !seen.insert(current) {
            return Err(format!(
                "invalid or cyclic captured infrastructure family: {key}"
            ));
        }
        let Some(unique) = rules.unique_content.get(current) else {
            break;
        };
        if unique.kind != kind {
            return Err(format!("incompatible infrastructure declaration: {key}"));
        }
        let Some(parent) = unique.replaces.as_deref() else {
            break;
        };
        current = parent;
    }
    Ok(current.into())
}
pub(crate) fn same_family(
    rules: &Ruleset,
    kind: ContentKind,
    actual: &str,
    expected: &str,
) -> bool {
    base(rules, kind, actual)
        .ok()
        .zip(base(rules, kind, expected).ok())
        .is_some_and(|(a, b)| a == b)
}
pub(crate) fn validate_rules(rules: &Ruleset) -> Result<(), String> {
    for (key, declaration) in &rules.unique_content {
        if !matches!(
            declaration.kind,
            ContentKind::District | ContentKind::Building
        ) {
            continue;
        }
        let family = base(rules, declaration.kind, key)?;
        if declaration.kind == ContentKind::Building {
            let installed = &rules.buildings[key].district;
            let original = &rules.buildings[&family].district;
            if base(rules, ContentKind::District, installed)?
                != base(rules, ContentKind::District, original)?
            {
                return Err(format!("incompatible building district family: {key}"));
            }
        }
    }
    Ok(())
}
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
fn descends_from(rules: &Ruleset, candidate: &str, ancestor: &str) -> bool {
    let mut current = candidate;
    while let Some(parent) = rules
        .unique_content
        .get(current)
        .and_then(|u| u.replaces.as_deref())
    {
        if parent == ancestor {
            return true;
        }
        current = parent;
    }
    false
}
fn recipient_kind(
    rules: &Ruleset,
    player: &Player,
    kind: ContentKind,
    key: &str,
) -> Result<String, String> {
    let family = base(rules, kind, key)?;
    let mut applicable = vec![];
    for (candidate, declaration) in &rules.unique_content {
        if declaration.kind == kind
            && declaration.replaces.is_some()
            && owns(player, declaration)
            && base(rules, kind, candidate)? == family
        {
            applicable.push(candidate);
        }
    }
    // Comparable ancestor aliases are one choice: select their most-specific
    // applicable leaf. Two incomparable applicable leaves are ambiguous.
    let leaves: Vec<_> = applicable
        .iter()
        .filter(|candidate| {
            !applicable
                .iter()
                .any(|other| other != *candidate && descends_from(rules, other, candidate))
        })
        .collect();
    match leaves.as_slice() {
        [] => Ok(family),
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
    let fallback = Player {
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Player::default()
    };
    let free = game
        .players
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::FreeCities)
        .map_or(&fallback, |(_, p)| p);
    // Reject ambiguous prospective Free Cities configuration even before a city
    // installs that family; ancestor aliases remain a single comparable choice.
    let mut families = BTreeSet::new();
    for (key, declaration) in &rules.unique_content {
        if matches!(
            declaration.kind,
            ContentKind::District | ContentKind::Building
        ) {
            let family = base(rules, declaration.kind, key)?;
            if families.insert((declaration.kind as u8, family.clone())) {
                recipient_kind(rules, free, declaration.kind, &family)
                    .map_err(|error| format!("unsupported automatic city transfer: {error}"))?;
            }
        }
    }
    for (city, state) in game.cities.iter() {
        if game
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
/// Only actor-owned, currently due unrest missions can reach zero-loyalty
/// rebellion during activation upkeep; travel and ready states do not choose missions.
pub(crate) fn upkeep_loyalty_targets(game: &Game, actor: PlayerId) -> BTreeSet<CityId> {
    game.systems
        .espionage
        .spies
        .iter()
        .filter_map(|(id, spy)| {
            if !game
                .units
                .get(*id)
                .is_some_and(|unit| unit.owner == actor && unit.kind == "spy")
            {
                return None;
            }
            match spy.status {
                crate::espionage::MissionState::Active {
                    city,
                    mission: crate::espionage::Mission::FomentUnrest,
                    due,
                    ..
                } if due <= game.turn => Some(city),
                _ => None,
            }
        })
        .collect()
}
pub(crate) fn preflight_end_turn(
    rules: &Ruleset,
    game: &Game,
    round: bool,
    targets: &BTreeSet<CityId>,
) -> Result<(), String> {
    if !round && targets.is_empty() {
        return Ok(());
    }
    validate_rules(rules)?;
    if round {
        return validate_automatic_transfer_state(rules, game);
    }
    let fallback = Player {
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Player::default()
    };
    let free = game
        .players
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::FreeCities)
        .map_or(&fallback, |(_, p)| p);
    for &city in targets {
        if game
            .cities
            .get(city)
            .and_then(|c| game.players.get(c.owner))
            .is_some_and(|p| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
        {
            prepare_validated(rules, game, city, free)
                .map_err(|error| format!("unsupported automatic city transfer: {error}"))?;
        }
    }
    Ok(())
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
    validate_rules(rules)?;
    prepare_validated(rules, game, city, player)
}
fn prepare_validated(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    player: &Player,
) -> Result<Plan, String> {
    let state = game.cities.get(city).ok_or("unknown transfer city")?;
    let mut removed = vec![];
    let mut sites = vec![];
    for &id in &state.districts {
        let district = game.districts.get(id).ok_or("missing transfer district")?;
        if district.city != city {
            return Err("transfer district belongs to another city".into());
        }
        let kind = recipient_kind(rules, player, ContentKind::District, &district.kind)?;
        let family = base(rules, ContentKind::District, &district.kind)?;
        if crate::ordinary_content::government_plaza_district(rules, &district.kind)
            || district.kind != family
                && kind != family
                && kind != district.kind
                && rules
                    .unique_content
                    .get(&district.kind)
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
            if base(
                rules,
                ContentKind::District,
                &rules.buildings[&new].district,
            )? != family
            {
                return Err("captured building belongs to incompatible district family".into());
            }
            buildings.insert(old.clone(), new);
        }
        sites.push(Site {
            id,
            kind,
            buildings,
        });
    }
    // Linked reservations carry their own side kinds. Stock sides have no
    // uniques; custom changes require a separate coherent canal-plan migration.
    if state.production_bank.investments.iter().any(|entry| {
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
    for entry in &state.production_bank.investments {
        if !survives(&entry.item) {
            continue;
        }
        let mut item = entry.item.clone();
        match &mut item {
            Production::District { kind, .. } => {
                *kind = recipient_kind(rules, player, ContentKind::District, kind)?
            }
            Production::Building(key) => {
                *key = recipient_kind(rules, player, ContentKind::Building, key)?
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
        let d = game.districts.get_mut(site.id).unwrap();
        d.kind = site.kind;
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
