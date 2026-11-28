use crate::{
    civilization::ContentKind,
    hex::visit_plot_rings,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, Key, PlayerKind, Production, Unit, UnitKind},
    production, query,
    rules::{Domain, FormationClass, Ruleset, StockUnitLocationLayer, UnitAcquisition, UnitClass},
    standard_rules::definition_order::{BUILDINGS, DISTRICTS, entries, unit_entries},
    tactics::RepairTarget,
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Reinforcements {
    revolts: Vec<Revolt>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    targets: BTreeMap<PlayerId, Targets>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Revolt {
    pub city: CityId,
    pub turns_since_attempt: u32,
    /// Generic unit types made available by the former owner's last training checks.
    pub trainable: BTreeSet<Key>,
    /// Outer Defense buildings the former owner could start at the revolt.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub defensive_buildings: BTreeSet<Key>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Targets {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    refresh_pending: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    age_pending: bool,
    contacts: BTreeMap<UnitId, Contact>,
    high_priority: BTreeMap<UnitId, PlayerId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Contact {
    owner: PlayerId,
    kind: UnitKind,
    plot: PlotId,
    age: u8,
}

impl Reinforcements {
    pub(super) fn is_empty(&self) -> bool {
        self.revolts.is_empty()
    }

    pub fn for_city(&self, city: CityId) -> Option<&Revolt> {
        self.revolts.iter().find(|revolt| revolt.city == city)
    }

    pub(super) fn valid(&self, game: &Game) -> bool {
        let mut seen = BTreeSet::new();
        self.revolts
            .iter()
            .all(|revolt| seen.insert(revolt.city) && free_city_owner(game, revolt.city).is_some())
    }
}

fn free_city_owner(game: &Game, city: CityId) -> Option<PlayerId> {
    let owner = game.cities.get(city)?.owner;
    game.players
        .get(owner)
        .filter(|player| player.alive && player.kind == PlayerKind::FreeCities)
        .map(|_| owner)
}

pub(crate) fn start_revolt(rules: &Ruleset, game: &mut Game, city: CityId, owner: PlayerId) {
    let revolt = Revolt {
        city,
        turns_since_attempt: 0,
        trainable: trainable_types(rules, game, city),
        defensive_buildings: rules
            .buildings
            .iter()
            .filter(|(key, building)| {
                building.defense > 0
                    && query::construction::check_revolt_building_snapshot(rules, game, city, key)
                        .is_ok()
            })
            .map(|(key, _)| key.clone())
            .collect(),
    };
    let defender = best_combat_unit(rules, &revolt.trainable, UnitClass::Melee);
    game.systems
        .npc
        .free_city_reinforcements
        .revolts
        .push(revolt);
    if let Some(kind) = defender {
        deploy(rules, game, owner, city, kind, 2);
    }
}

pub(crate) fn remove_city(game: &mut Game, city: CityId) {
    let owner = game.cities.get(city).map(|city| city.owner);
    game.systems
        .npc
        .free_city_reinforcements
        .revolts
        .retain(|revolt| revolt.city != city);
    if let Some(owner) = owner
        && !has_revolts(game, owner)
    {
        game.systems
            .npc
            .free_city_reinforcements
            .targets
            .remove(&owner);
    }
}

fn has_revolts(game: &Game, owner: PlayerId) -> bool {
    game.systems
        .npc
        .free_city_reinforcements
        .revolts
        .iter()
        .any(|revolt| free_city_owner(game, revolt.city) == Some(owner))
}

fn trainable_types(rules: &Ruleset, game: &Game, city: CityId) -> BTreeSet<Key> {
    rules
        .units
        .iter()
        .filter_map(|(key, unit)| {
            if unit.acquisition != UnitAcquisition::Trainable
                || unit.class == UnitClass::Religious
                || unit.can_spread_religion
                || unit.can_found
                || unit.formation_class() == FormationClass::Civilian && unit.charges == 0
            {
                return None;
            }
            let generic = match rules.unique_content.get(key) {
                Some(unique) if unique.kind == ContentKind::Unit => unique.replaces.as_deref()?,
                _ => key.as_str(),
            };
            // The candidate needn't pay its own strategic cost. A successor can
            // still obsolete it if the former owner has the stock to recruit it.
            let order = Production::Unit(key.as_str().into());
            query::construction::check_active_unit_training(rules, game, city, &order)
                .is_ok()
                .then(|| generic.into())
        })
        .collect()
}

fn best_combat_unit<'r>(
    rules: &'r Ruleset,
    mask: &BTreeSet<Key>,
    class: UnitClass,
) -> Option<&'r str> {
    unit_entries(&rules.units)
        .enumerate()
        .filter(|(_, (key, unit))| {
            unit.domain == Domain::Land
                && unit.class == class
                && unit.melee > 0
                && mask.contains(key.as_str())
        })
        .max_by_key(|(index, (_, unit))| (unit.melee, Reverse(*index)))
        .map(|(_, (key, _))| key.as_str())
}

pub(crate) fn activate(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    if rules.id != crate::content::STOCK_RULESET_ID
        || game
            .players
            .get(owner)
            .is_none_or(|player| player.kind != PlayerKind::FreeCities)
    {
        return;
    }
    let slots: Vec<_> = game
        .systems
        .npc
        .free_city_reinforcements
        .revolts
        .iter()
        .enumerate()
        .filter(|(_, revolt)| free_city_owner(game, revolt.city) == Some(owner))
        .map(|(index, revolt)| (index, revolt.city))
        .collect();
    if slots.is_empty() {
        return;
    }
    for (index, city) in slots {
        reinforce(rules, game, owner, index, city);
        choose_production(rules, game, index, city);
    }
    let targets = game
        .systems
        .npc
        .free_city_reinforcements
        .targets
        .entry(owner)
        .or_default();
    targets.refresh_pending = true;
    targets.age_pending = true;
}

fn reinforce(rules: &Ruleset, game: &mut Game, owner: PlayerId, index: usize, city: CityId) {
    let counter = &mut game.systems.npc.free_city_reinforcements.revolts[index].turns_since_attempt;
    let due = *counter >= 4;
    *counter = counter.saturating_add(1);
    if !due {
        return;
    }

    // Associated Free City units have no other stock controller in the simulator.
    let (mut military, mut workers) = (0, 0);
    for (&id, &home) in &game.systems.npc.free_city_defenders {
        if home != city {
            continue;
        }
        let charges = if let Some(unit) = game.units.get(id) {
            (unit.owner == owner && unit.hp > 0).then_some(unit.charges)
        } else {
            game.units
                .unplaced(id)
                .filter(|unit| unit.owner == owner)
                .and_then(|unit| rules.units.get_kind(&unit.kind))
                .map(|definition| definition.charges)
        };
        match charges {
            Some(0) => military += 1,
            Some(_) => workers += 1,
            None => {}
        }
    }
    if military >= 6 {
        return;
    }

    let center = game.cities.get(city).unwrap().plot;
    let repair =
        workers == 0 && needs_repair(game, center) && !nearby_cached_threat(game, owner, center);
    let class = (!repair).then(|| {
        [UnitClass::Melee, UnitClass::Ranged, UnitClass::LightCavalry]
            [game.rng.gameplay.native_below(3) as usize]
    });
    let revolt = &mut game.systems.npc.free_city_reinforcements.revolts[index];
    revolt.turns_since_attempt = 0;
    let kind = match class {
        Some(class) => best_combat_unit(rules, &revolt.trainable, class),
        None => revolt.trainable.contains("builder").then_some("builder"),
    };
    if let Some(kind) = kind {
        deploy(rules, game, owner, city, kind, 1);
    }
}

fn choose_production(rules: &Ruleset, game: &mut Game, index: usize, city: CityId) {
    let state = game.cities.get(city).unwrap();
    if state.production.is_some() || !state.production_bank.queue.is_empty() {
        return;
    }
    let districts = || {
        state
            .districts
            .iter()
            .filter_map(|&id| game.districts.get(id).map(|district| (id, district)))
    };
    let plan = |item| production::plan_direct_selection(rules, game, city, item, None).ok();
    let district_repair = entries(&rules.districts, DISTRICTS).find_map(|(kind, _)| {
        let mut matching = districts().filter(|(_, district)| district.kind == kind.as_str());
        let (id, first) = matching.next()?;
        if !first.pillaged || !matching.clone().all(|(_, district)| district.pillaged) {
            return None;
        }
        std::iter::once(id)
            .chain(matching.map(|(id, _)| id))
            .find_map(|id| plan(Production::Repair(RepairTarget::District(id))))
    });
    let selection = district_repair.or_else(|| {
        entries(&rules.buildings, BUILDINGS).find_map(|(building, _)| {
            districts()
                .filter(|(_, district)| district.buildings.is_pillaged(building))
                .find_map(|(district, _)| {
                    plan(Production::Repair(RepairTarget::Building {
                        district,
                        building: building.clone(),
                    }))
                })
        })
    });
    let selection = selection.or_else(|| {
        let saved = &game.systems.npc.free_city_reinforcements.revolts[index].defensive_buildings;
        // Stock keeps scanning after it finds a legal defensive building.
        entries(&rules.buildings, BUILDINGS)
            .filter(|(building, _)| saved.contains(*building))
            .filter_map(|(building, _)| plan(Production::Building(building.as_str().into())))
            .last()
    });
    if let Some(selection) = selection {
        production::apply_direct_selection(rules, game, selection);
    }
}

fn needs_repair(game: &Game, center: PlotId) -> bool {
    let geometry = game.board.geometry();
    let Some(center) = geometry.hex(center) else {
        return false;
    };
    let mut repair = false;
    visit_plot_rings(center, 3, |hex| {
        repair |= geometry
            .id_at(hex)
            .and_then(|plot| game.board.get(plot))
            .and_then(|tile| tile.improvement.as_ref())
            .is_some_and(|improvement| improvement.pillaged);
    });
    repair
}

fn nearby_cached_threat(game: &Game, owner: PlayerId, center: PlotId) -> bool {
    game.systems
        .npc
        .free_city_reinforcements
        .targets
        .get(&owner)
        .is_some_and(|targets| {
            targets.high_priority.iter().any(|(&id, &enemy)| {
                game.units.get(id).is_some_and(|unit| {
                    unit.owner == enemy
                        && unit.hp > 0
                        && game
                            .board
                            .distance(center, unit.plot)
                            .is_some_and(|distance| distance < 6)
                })
            })
        })
}

pub(crate) fn note_war(game: &mut Game, first: PlayerId, second: PlayerId) {
    for owner in [first, second] {
        if has_revolts(game, owner) {
            game.systems
                .npc
                .free_city_reinforcements
                .targets
                .entry(owner)
                .or_default()
                .refresh_pending = true;
        }
    }
}

pub(crate) fn remember_at_deactivation(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    if !has_revolts(game, owner) {
        return;
    }
    let visible: BTreeMap<_, _> = visible_units(rules, game, owner)
        .filter(|&(_, _, layer)| layer == StockUnitLocationLayer::Main)
        .map(|(id, unit, _)| (id, contact(unit)))
        .collect();
    game.systems
        .npc
        .free_city_reinforcements
        .targets
        .entry(owner)
        .or_default()
        .contacts
        .extend(visible);
}

pub(crate) fn refresh_targets(rules: &Ruleset, game: &mut Game) {
    let owner = game.active_player;
    let Some(targets) = game
        .systems
        .npc
        .free_city_reinforcements
        .targets
        .get(&owner)
    else {
        return;
    };
    if !targets.refresh_pending {
        return;
    }

    let mut targets = game
        .systems
        .npc
        .free_city_reinforcements
        .targets
        .remove(&owner)
        .unwrap();
    if targets.age_pending {
        targets.contacts.retain(|_, contact| {
            contact.age = contact.age.saturating_add(1);
            contact.age <= 1
        });
    }
    let candidates = collect_visible_targets(rules, game, owner, &mut targets.contacts);
    let player = game.players.get(owner).unwrap();
    let protected_plots: Vec<_> = player
        .cities
        .iter()
        .filter_map(|&id| game.cities.get(id))
        .flat_map(|city| {
            std::iter::once(city.plot).chain(
                city.districts
                    .iter()
                    .filter_map(|&id| game.districts.get(id))
                    .map(|district| district.plot),
            )
        })
        .collect();
    let remembered = targets
        .contacts
        .iter()
        .filter(|&(&id, contact)| remembered_live(rules, game, owner, id, contact))
        .map(|(&id, contact)| (id, contact.owner));
    targets.high_priority = candidates
        .into_iter()
        .chain(remembered)
        .filter(|&(id, _)| close_to_friendly_plot(rules, game, id, &protected_plots))
        .collect();
    targets.refresh_pending = false;
    targets.age_pending = false;
    game.systems
        .npc
        .free_city_reinforcements
        .targets
        .insert(owner, targets);
}

fn remembered_live(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    id: UnitId,
    last: &Contact,
) -> bool {
    last.age == 1
        && rules.units.get_kind(&last.kind).is_some_and(|definition| {
            definition.class != UnitClass::Religious && definition.melee > 0
        })
        && game.units.get(id).is_some_and(|unit| {
            unit.owner == last.owner
                && hostile(game, owner, unit)
                && !game
                    .players
                    .get(owner)
                    .unwrap()
                    .visible
                    .contains(&unit.plot)
                && game
                    .board
                    .distance(unit.plot, last.plot)
                    .is_some_and(|distance| distance <= 2)
        })
}

fn visible_units<'g>(
    rules: &'g Ruleset,
    game: &'g Game,
    owner: PlayerId,
) -> impl Iterator<Item = (UnitId, &'g Unit, StockUnitLocationLayer)> {
    let player = game.players.get(owner).unwrap();
    game.units.iter().filter_map(move |(id, unit)| {
        (unit.hp > 0
            && player.visible.contains(&unit.plot)
            && crate::visibility::unit_visible(rules, game, owner, id))
        .then(|| rules.stock_unit_location_layer(&unit.kind))
        .flatten()
        .map(|layer| (id, unit, layer))
    })
}

fn collect_visible_targets(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    contacts: &mut BTreeMap<UnitId, Contact>,
) -> BTreeMap<UnitId, PlayerId> {
    let mut targets = BTreeMap::new();
    let mut main_layer = BTreeMap::new();
    for (id, unit, layer) in visible_units(rules, game, owner) {
        if layer == StockUnitLocationLayer::Main {
            contacts.insert(id, contact(unit));
        }
        if !hostile(game, owner, unit) {
            continue;
        }
        let Some(definition) = rules.units.get_kind(&unit.kind) else {
            continue;
        };
        if layer != StockUnitLocationLayer::Main {
            if definition.formation_class() == FormationClass::Support {
                targets.insert(id, unit.owner);
            }
            continue;
        }
        if definition.domain == Domain::Air
            || game.board.get(unit.plot).is_none_or(|tile| {
                tile.city.is_some()
                    || query::movement::defensible_district_on_tile(rules, game, tile)
                        .is_some_and(crate::production::district_operational)
            })
        {
            continue;
        }
        let strengths =
            crate::tactics::stock_raw_combat_strengths(rules, game, id, unit, definition);
        if !strengths.is_combat() {
            continue;
        }
        let candidate = (
            strengths.melee,
            Reverse(game.units.plot_entry_order(id)),
            Reverse(id),
            unit.owner,
        );
        let best = main_layer.entry(unit.plot).or_insert(candidate);
        *best = (*best).max(candidate);
    }
    targets.extend(
        main_layer
            .into_values()
            .map(|(_, _, Reverse(id), enemy)| (id, enemy)),
    );
    targets
}

fn hostile(game: &Game, observer: PlayerId, unit: &Unit) -> bool {
    unit.hp > 0
        && game
            .players
            .get(unit.owner)
            .is_some_and(|owner| owner.alive)
        && crate::systems::is_at_war(game, observer, unit.owner)
}

fn contact(unit: &Unit) -> Contact {
    Contact {
        owner: unit.owner,
        kind: unit.kind.clone(),
        plot: unit.plot,
        age: 0,
    }
}

fn close_to_friendly_plot(
    rules: &Ruleset,
    game: &Game,
    unit: UnitId,
    protected_plots: &[PlotId],
) -> bool {
    let Some(plot) = game.units.get(unit).map(|unit| unit.plot) else {
        return false;
    };
    let Some(stats) = query::unescorted_unit_stats(rules, game, unit) else {
        return false;
    };
    protected_plots.iter().any(|&site| {
        game.board.distance(site, plot).is_some_and(|distance| {
            if stats.ranged > 0 || stats.bombard > 0 {
                distance <= stats.range
            } else {
                u64::from(distance) * 4 < stats.movement.quarters() * 2
            }
        })
    })
}

fn deploy(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    city: CityId,
    kind: &str,
    count: usize,
) {
    let center = game.cities.get(city).unwrap().plot;
    for plot in deployment_plots(rules, game, owner, center, count) {
        let unit = crate::engine::create_unit(rules, game, owner, kind, plot);
        game.systems.npc.free_city_defenders.insert(unit, city);
    }
}

fn deployment_plots(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    center: PlotId,
    count: usize,
) -> Vec<PlotId> {
    let geometry = game.board.geometry();
    let Some(center) = geometry.hex(center) else {
        return Vec::new();
    };
    let blocked: BTreeSet<_> = game
        .units
        .iter()
        .map(|(_, unit)| unit.plot)
        .chain(query::great_person_occupants(game, |_| true).map(|person| person.plot))
        .collect();
    let mut slots = Vec::with_capacity(count);
    visit_plot_rings(center, 3, |hex| {
        if slots.len() < count
            && let Some(plot) = geometry.id_at(hex)
            && let Some(tile) = game.board.get(plot)
            && tile.district.is_none()
            && tile.city.is_none()
            && query::is_passable_land(tile)
            && crate::geography::passable(game, plot)
            && tile.owner.is_none_or(|territory_owner| {
                territory_owner == owner
                    || crate::systems::is_at_war(game, owner, territory_owner)
                    || crate::diplomacy::has_open_borders(rules, game, territory_owner, owner)
            })
            && !blocked.contains(&plot)
            && !slots.contains(&plot)
        {
            slots.push(plot);
        }
    });
    slots
}
