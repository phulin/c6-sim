//! Definition-driven ownership normalization, an explicit approximate simulator profile.
use crate::{
    civilization::{ContentKind, infrastructure, owns, owns_district},
    ids::*,
    model::*,
    rules::Ruleset,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

/// A transfer checks whole families, including ambiguous authored replacements.
struct Recipient<'a> {
    player: &'a Player,
    district_replacements: Vec<DistrictKind>,
    building_replacements: Vec<&'a str>,
}

impl<'a> Recipient<'a> {
    fn new(rules: &'a Ruleset, player: &'a Player) -> Self {
        let mut recipient = Self {
            player,
            district_replacements: vec![],
            building_replacements: vec![],
        };
        for (kind, declaration) in rules.unique_districts.iter() {
            if declaration.replaces.is_some() && owns_district(player, declaration) {
                recipient.district_replacements.push(kind);
            }
        }
        for (key, declaration) in &rules.unique_content {
            if declaration.kind == ContentKind::Building
                && declaration.replaces.is_some()
                && owns(player, declaration)
            {
                recipient.building_replacements.push(key.as_str());
            }
        }
        recipient
    }
}

fn recipient_district(
    rules: &Ruleset,
    recipient: &Recipient<'_>,
    kind: DistrictKind,
) -> Result<(DistrictKind, DistrictKind), String> {
    let family = infrastructure::district_root(rules, kind).map_err(|error| error.to_string())?;
    let mut applicable = vec![];
    for &candidate in &recipient.district_replacements {
        if infrastructure::district_root(rules, candidate).map_err(|error| error.to_string())?
            == family
        {
            applicable.push(candidate);
        }
    }
    // Comparable ancestor aliases are one choice: select their most-specific
    // applicable leaf. Two incomparable applicable leaves are ambiguous.
    let mut leaves = applicable.iter().filter(|&&candidate| {
        !applicable.iter().any(|&other| {
            other != candidate && infrastructure::district_matches(rules, other, candidate)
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

fn recipient_building<'a>(
    rules: &'a Ruleset,
    recipient: &Recipient<'a>,
    key: &'a str,
) -> Result<(&'a str, &'a str), String> {
    let kind = ContentKind::Building;
    let family = infrastructure::root(rules, kind, key).map_err(|error| error.to_string())?;
    let mut applicable = vec![];
    for &candidate in &recipient.building_replacements {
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
    kind: DistrictKind,
    buildings_by_target: BTreeMap<&'a str, &'a str>,
}

struct ValidatedTransfer<'a> {
    city: CityId,
    removed: Vec<(DistrictId, &'a District)>,
    sites: Vec<ValidatedSite<'a>>,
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
                    kind: site.kind,
                    buildings: site
                        .buildings_by_target
                        .into_iter()
                        .map(|(new, old)| (old.into(), new.into()))
                        .collect(),
                })
                .collect(),
        }
    }
}

struct Site {
    id: DistrictId,
    kind: DistrictKind,
    buildings: BTreeMap<String, String>,
}
pub(crate) struct Plan {
    city: CityId,
    removed: Vec<DistrictId>,
    sites: Vec<Site>,
}
/// Snapshot/configuration and EndTurn admission boundary for automatic rebellion.
/// Caller has validated the replacement graph once; no mutation or Game clone.
pub(crate) fn validate_automatic_transfer_state(
    rules: &Ruleset,
    game: &Game,
) -> Result<(), String> {
    validate_automatic_transfers(rules, game, None)
}

fn free_cities(game: &Game) -> &Player {
    if let Some((_, player)) = crate::lifecycle::free_cities_recipient(game) {
        return player;
    }
    static FALLBACK: OnceLock<Player> = OnceLock::new();
    FALLBACK.get_or_init(|| Player {
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Player::default()
    })
}

fn validate_automatic_transfers(
    rules: &Ruleset,
    game: &Game,
    owner: Option<PlayerId>,
) -> Result<(), String> {
    let free = Recipient::new(rules, free_cities(game));
    // Reject ambiguous prospective Free Cities configuration even before a city
    // installs that family; ancestor aliases remain a single comparable choice.
    let mut families = BTreeSet::new();
    let mut district_families = BTreeSet::new();
    for kind in rules.unique_districts.keys() {
        let family =
            infrastructure::district_root(rules, kind).map_err(|error| error.to_string())?;
        if district_families.insert(family) {
            recipient_district(rules, &free, family)
                .map_err(|error| format!("unsupported automatic city transfer: {error}"))?;
        }
    }
    for (key, declaration) in &rules.unique_content {
        if declaration.kind == ContentKind::Building {
            let family = infrastructure::root(rules, declaration.kind, key)
                .map_err(|error| error.to_string())?;
            if families.insert(family) {
                recipient_building(rules, &free, family)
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
    let free = Recipient::new(rules, free_cities(game));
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

    let mut removed = vec![];
    let mut sites = vec![];
    for &id in &state.districts {
        let district = game.districts.get(id).ok_or("missing transfer district")?;
        if district.city != city {
            return Err("transfer district belongs to another city".into());
        }
        if !crate::production::district_completed(district) {
            removed.push((id, district));
            continue;
        }
        let (kind, family) = recipient_district(rules, recipient, district.kind)?;
        if crate::ordinary_content::government_plaza_district(rules, district.kind)
            || district.kind != family
                && kind != family
                && kind != district.kind
                && rules
                    .unique_districts
                    .get(district.kind)
                    .is_some_and(|u| !owns_district(recipient.player, u))
        {
            removed.push((id, district));
            continue;
        }
        let mut buildings_by_target = BTreeMap::new();
        for old in district.buildings.installed() {
            let (new, _) = recipient_building(rules, recipient, old)?;
            if buildings_by_target.insert(new, old.as_str()).is_some() {
                return Err("captured building inventory rekey collision".into());
            }
            if !infrastructure::district_matches(rules, kind, rules.buildings[new].district) {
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
    state.production_bank.investments.clear();
    building_keys
}
