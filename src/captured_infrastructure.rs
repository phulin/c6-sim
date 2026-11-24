//! Definition-driven ownership normalization, an explicit approximate simulator profile.
use crate::{
    civilization::{ContentKind, infrastructure, owns},
    ids::*,
    model::*,
    production::ProductionInvestment,
    rules::Ruleset,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

/// A transfer checks whole families, including ambiguous authored replacements.
struct Recipient<'a> {
    player: &'a Player,
    district_replacements: Vec<&'a str>,
    building_replacements: Vec<&'a str>,
}

impl<'a> Recipient<'a> {
    fn new(rules: &'a Ruleset, player: &'a Player) -> Self {
        let mut recipient = Self {
            player,
            district_replacements: vec![],
            building_replacements: vec![],
        };
        for (key, declaration) in &rules.unique_content {
            let replacements = match declaration.kind {
                ContentKind::District => &mut recipient.district_replacements,
                ContentKind::Building => &mut recipient.building_replacements,
                _ => continue,
            };
            if declaration.replaces.is_some() && owns(player, declaration) {
                replacements.push(key.as_str());
            }
        }
        recipient
    }
}

fn recipient_kind<'a>(
    rules: &'a Ruleset,
    recipient: &Recipient<'a>,
    kind: ContentKind,
    key: &'a str,
) -> Result<(&'a str, &'a str), String> {
    let family = infrastructure::root(rules, kind, key).map_err(|error| error.to_string())?;
    let replacements = match kind {
        ContentKind::District => &recipient.district_replacements,
        ContentKind::Building => &recipient.building_replacements,
        _ => unreachable!(),
    };
    let mut applicable = vec![];
    for &candidate in replacements {
        if infrastructure::root(rules, kind, candidate).map_err(|error| error.to_string())?
            == family
        {
            applicable.push(candidate);
        }
    }
    // Comparable ancestor aliases are one choice: select their most-specific
    // applicable leaf. Two incomparable applicable leaves are ambiguous.
    let mut leaves = applicable.iter().filter(|candidate| {
        !applicable.iter().any(|other| {
            other != *candidate && infrastructure::matches_ancestor(rules, kind, other, candidate)
        })
    });
    let replacement = leaves.next().copied().unwrap_or(family);
    if leaves.next().is_some() {
        Err(format!(
            "ambiguous recipient infrastructure family: {family}"
        ))
    } else {
        Ok((replacement, family))
    }
}

struct ValidatedSite<'a> {
    id: DistrictId,
    district: &'a District,
    kind: &'a str,
    buildings_by_target: BTreeMap<&'a str, &'a str>,
}

struct ValidatedTransfer<'a> {
    city: CityId,
    removed: Vec<(DistrictId, &'a District)>,
    sites: Vec<ValidatedSite<'a>>,
    items: Vec<(&'a ProductionInvestment, Cow<'a, Production>)>,
}

impl ValidatedTransfer<'_> {
    fn into_plan(self) -> Plan {
        Plan {
            city: self.city,
            removed: self.removed.into_iter().map(|(id, _)| id).collect(),
            sites: self
                .sites
                .into_iter()
                .map(|site| Site {
                    id: site.id,
                    kind: site.kind.into(),
                    buildings: site
                        .buildings_by_target
                        .into_iter()
                        .map(|(new, old)| (old.into(), new.into()))
                        .collect(),
                })
                .collect(),
            items: self
                .items
                .into_iter()
                .map(|(entry, item)| {
                    let mut retained = entry.clone();
                    if let Cow::Owned(item) = item {
                        retained.item = item;
                    }
                    retained
                })
                .collect(),
        }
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
    items: Vec<ProductionInvestment>,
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
    let free = Recipient::new(rules, free_cities(game, &fallback));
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
                recipient_kind(rules, &free, declaration.kind, family)
                    .map_err(|error| format!("unsupported automatic city transfer: {error}"))?;
            }
        }
    }
    validate_city_transfers(rules, game, &free, owner)
}

/// Owned cities only. The ruleset families were checked when the simulator was built.
fn validate_city_transfers(
    rules: &Ruleset,
    game: &Game,
    free: &Recipient<'_>,
    owner: Option<PlayerId>,
) -> Result<(), String> {
    for (city, state) in game.cities.iter() {
        if owner.is_none_or(|owner| state.owner == owner)
            && game
                .players
                .get(state.owner)
                .is_some_and(|p| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
        {
            validate_city(rules, game, city, free)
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
    let free = Recipient::new(rules, free_cities(game, &fallback));
    validate_city_transfers(rules, game, &free, owner)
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
    let recipient = Recipient::new(rules, player);
    Ok(validate_city(rules, game, city, &recipient)?.into_plan())
}
fn validate_city<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
    recipient: &Recipient<'a>,
) -> Result<ValidatedTransfer<'a>, String> {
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
            removed.push((id, district));
            continue;
        }
        let (kind, family) =
            recipient_kind(rules, recipient, ContentKind::District, &district.kind)?;
        if crate::ordinary_content::government_plaza_district(rules, &district.kind)
            || district.kind != family
                && kind != family
                && kind != district.kind.as_str()
                && rules
                    .unique_content
                    .get(district.kind.as_str())
                    .is_some_and(|u| !owns(recipient.player, u))
        {
            removed.push((id, district));
            continue;
        }
        let mut buildings_by_target = BTreeMap::new();
        for old in district.buildings.installed() {
            let (new, _) = recipient_kind(rules, recipient, ContentKind::Building, old)?;
            if buildings_by_target.insert(new, old.as_str()).is_some() {
                return Err("captured building inventory rekey collision".into());
            }
            if !infrastructure::matches_ancestor(
                rules,
                ContentKind::District,
                kind,
                &rules.buildings[new].district,
            ) {
                return Err("captured building requires a different district".into());
            }
        }
        sites.push(ValidatedSite {
            id,
            district,
            kind,
            buildings_by_target,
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
        if plan.districts.iter().any(|side| {
            removed.iter().any(|(_, district)| district.plot == side.plot)
                || sites.iter().any(|site|
                    site.district.plot == side.plot && site.district.kind != site.kind)
        }))
    }) {
        return Err("unsupported captured normalization of linked reserved districts".into());
    }
    // Reuse exactly the ordinary removal owner's direct-site predicate. All
    // branches with indirect linked-side deletion were rejected above.
    let survives = |item: &Production| {
        !removed.iter().any(|(id, district)| {
            crate::production::district_order_removed(rules, *id, district, item)
        })
    };
    let mut items = vec![];
    for entry in investments {
        if !survives(&entry.item) {
            continue;
        }
        let mut item = Cow::Borrowed(&entry.item);
        match &entry.item {
            Production::District { kind, plot, layout } => {
                let (replacement, _) =
                    recipient_kind(rules, recipient, ContentKind::District, kind)?;
                if kind.as_str() != replacement {
                    item = Cow::Owned(Production::District {
                        kind: game.district_kind_for_key(replacement),
                        plot: *plot,
                        layout: layout.clone(),
                    });
                }
            }
            Production::Building(key) => {
                let (replacement, _) =
                    recipient_kind(rules, recipient, ContentKind::Building, key)?;
                if key.as_str() != replacement {
                    item = Cow::Owned(Production::Building(
                        game.building_kind_for_key(replacement),
                    ));
                }
            }
            Production::Repair(crate::tactics::RepairTarget::Building { building, district }) => {
                let (replacement, _) =
                    recipient_kind(rules, recipient, ContentKind::Building, building)?;
                if building != replacement {
                    item = Cow::Owned(Production::Repair(crate::tactics::RepairTarget::Building {
                        district: *district,
                        building: replacement.into(),
                    }));
                }
            }
            _ => {}
        }
        if items.iter().any(|(_, previous)| previous == &item) {
            return Err("captured production investment rekey collision".into());
        }
        items.push((entry, item));
    }
    crate::culture::preflight_captured_works(
        game,
        city,
        |old| {
            // The last surviving site wins when multiple sites install the same key.
            sites.iter().rev().find_map(|site| {
                site.buildings_by_target
                    .iter()
                    .find_map(|(&new, &key)| (key == old).then_some(new))
            })
        },
        |key| {
            removed
                .iter()
                .any(|(_, district)| district.buildings.installed().any(|old| old == key))
        },
    )?;
    Ok(ValidatedTransfer {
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
