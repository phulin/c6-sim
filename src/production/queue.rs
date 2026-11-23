//! Saved future orders share the city's existing placement and investment lifecycle.
use super::{
    SelectionPlan, apply_investment, apply_selection, continuous, placed_district,
    plan_queue_activation, release_unstarted, retire_active, unavailable_building_repair,
};
use crate::{
    ids::CityId,
    model::{City, Game, Production},
    query::construction,
    rules::{Ruleset, compiled_construction::ConstructionCatalog},
};
use serde::{Deserialize, Serialize};

/// Includes the active commitment and all waiting orders.
pub const PRODUCTION_QUEUE_LIMIT: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueueEdit {
    Append {
        item: Production,
    },
    RemoveActive,
    /// Zero-based index in the list of waiting orders.
    Remove {
        index: u8,
    },
    /// Insert at `to` after removing `from`, both in the list of waiting orders.
    Move {
        from: u8,
        to: u8,
    },
    /// Exchange the selected order with a waiting order at this index.
    SwapActive {
        index: u8,
    },
    Retry,
}

pub(crate) enum QueuePlan {
    Start(SelectionPlan),
    Append {
        city: CityId,
        item: Production,
        placement: Option<SelectionPlan>,
    },
    RemoveActive {
        city: CityId,
    },
    Remove {
        city: CityId,
        index: usize,
    },
    Move {
        city: CityId,
        from: usize,
        to: usize,
    },
    SwapActive {
        city: CityId,
        index: usize,
        selection: SelectionPlan,
    },
    Retry {
        city: CityId,
        selection: SelectionPlan,
    },
}

pub(super) fn repeatable(rules: &Ruleset, item: &Production) -> bool {
    match item {
        Production::Unit(_) => true,
        Production::Project(key) => {
            use crate::space_race::SpaceProject;
            matches!(
                SpaceProject::from_key(key),
                None | Some(SpaceProject::TerrestrialLaser | SpaceProject::LagrangeLaser)
            ) && crate::congress::decommissioned_plant(key).is_none()
                && !crate::fortifications::recovery(rules, item)
                && key != "move_capital"
        }
        _ => false,
    }
}

fn order_count(c: &City) -> usize {
    c.production_bank.queue.len() + usize::from(c.production.is_some())
}

pub(crate) fn has_queue_room(c: &City) -> bool {
    order_count(c) < PRODUCTION_QUEUE_LIMIT
}

pub(crate) fn check_direct_selection(
    rules: &Ruleset,
    city: &City,
    item: &Production,
) -> Result<(), String> {
    if city.production.is_none()
        && !has_queue_room(city)
        && (repeatable(rules, item) || !city.production_bank.queue.contains(item))
    {
        return Err("production queue is full".into());
    }
    Ok(())
}

pub(crate) fn check_append(rules: &Ruleset, city: &City, item: &Production) -> Result<(), String> {
    if !has_queue_room(city) {
        return Err("production queue is full".into());
    }
    if continuous(rules, item) {
        return Err("continuous processes require direct production selection".into());
    }
    if !repeatable(rules, item)
        && (city.production.as_ref() == Some(item) || city.production_bank.queue.contains(item))
    {
        return Err("production order already scheduled".into());
    }
    Ok(())
}

pub(crate) fn can_swap_active(rules: &Ruleset, c: &City, item: &Production) -> bool {
    c.production
        .as_ref()
        .is_some_and(|active| active != item && !continuous(rules, active))
}

pub(crate) fn plan_queue_edit(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    edit: &QueueEdit,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<QueuePlan, String> {
    let c = game.cities.get(city).ok_or("unknown production city")?;
    let queue = &c.production_bank.queue;
    let valid_index = |index| {
        let index = usize::from(index);
        (index < queue.len())
            .then_some(index)
            .ok_or("production queue index out of bounds")
    };
    match edit {
        QueueEdit::Append { item } => {
            check_append(rules, c, item)?;
            let starting = c.production.is_none() && queue.is_empty();
            let spatial = matches!(
                item,
                Production::District { .. } | Production::Wonder { .. }
            );
            if starting || spatial {
                let mut item = item.clone();
                item.bind_wonder_kind(game.systems.wonder_types.as_ref());
                construction::confirm_spatial_acquisition(rules, game, city, &item, None, catalog)?;
                let plan =
                    super::lifecycle::plan_selection(rules, game, city, item, false, catalog)?;
                if starting {
                    return Ok(QueuePlan::Start(plan));
                }
                return Ok(QueuePlan::Append {
                    city,
                    item: plan.item.clone(),
                    placement: Some(plan),
                });
            }
            let mut item = item.clone();
            item.bind_unit_kind(&game.units);
            item.bind_project_kind(game.systems.project_names.as_ref());
            item.bind_building_kind(game.systems.building_names.as_ref());
            construction::truth_can_enqueue(rules, game, city, &item)?;
            Ok(QueuePlan::Append {
                city,
                item,
                placement: None,
            })
        }
        QueueEdit::RemoveActive => {
            if c.production.is_none() {
                return Err("no active production order".into());
            }
            Ok(QueuePlan::RemoveActive { city })
        }
        QueueEdit::Remove { index } => Ok(QueuePlan::Remove {
            city,
            index: valid_index(*index)?,
        }),
        QueueEdit::Move { from, to } => {
            if from == to {
                return Err("production queue position is unchanged".into());
            }
            Ok(QueuePlan::Move {
                city,
                from: valid_index(*from)?,
                to: valid_index(*to)?,
            })
        }
        QueueEdit::SwapActive { index } => {
            let index = valid_index(*index)?;
            let item = &queue[index];
            if !can_swap_active(rules, c, item) {
                return Err("active production order cannot be swapped with this order".into());
            }
            Ok(QueuePlan::SwapActive {
                city,
                index,
                selection: plan_queue_activation(rules, game, city, item.clone(), catalog)?,
            })
        }
        QueueEdit::Retry => Ok(QueuePlan::Retry {
            city,
            selection: plan_head(rules, game, city, catalog)?
                .ok_or("no waiting production queue head")?,
        }),
    }
}

pub(crate) fn apply_queue_edit(rules: &Ruleset, game: &mut Game, plan: QueuePlan) {
    match plan {
        QueuePlan::Start(selection) => {
            apply_selection(rules, game, selection);
        }
        QueuePlan::Append {
            city,
            item,
            placement,
        } => {
            if let Some(plan) = placement {
                apply_investment(rules, game, &plan);
            }
            game.cities
                .get_mut(city)
                .unwrap()
                .production_bank
                .queue
                .push(item);
        }
        QueuePlan::RemoveActive { city } => {
            retire_active(rules, game, city);
            advance_queue(rules, game, city);
        }
        QueuePlan::Remove { city, index } => {
            game.cities
                .get_mut(city)
                .unwrap()
                .production_bank
                .queue
                .remove(index);
            if index == 0 {
                advance_queue(rules, game, city);
            }
        }
        QueuePlan::Move { city, from, to } => {
            let queue = &mut game.cities.get_mut(city).unwrap().production_bank.queue;
            let item = queue.remove(from);
            queue.insert(to, item);
            if from == 0 || to == 0 {
                advance_queue(rules, game, city);
            }
        }
        QueuePlan::SwapActive {
            city,
            index,
            selection,
        } => {
            let previous = retire_active(rules, game, city).unwrap();
            game.cities.get_mut(city).unwrap().production_bank.queue[index] = previous;
            apply_selection(rules, game, selection);
        }
        QueuePlan::Retry { city, selection } => start_head(rules, game, city, selection),
    }
}

fn plan_head(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<Option<SelectionPlan>, String> {
    let Some(c) = game.cities.get(city).filter(|c| c.production.is_none()) else {
        return Ok(None);
    };
    c.production_bank
        .queue
        .first()
        .map(|item| plan_queue_activation(rules, game, city, item.clone(), catalog))
        .transpose()
}

fn start_head(rules: &Ruleset, game: &mut Game, city: CityId, selection: SelectionPlan) {
    game.cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .queue
        .remove(0);
    apply_selection(rules, game, selection);
}

/// Waiting units pass ordinary training checks when they reach the front.
pub(crate) fn advance_queue(rules: &Ruleset, game: &mut Game, city: CityId) {
    loop {
        match plan_head(rules, game, city, None) {
            Ok(Some(selection)) => {
                start_head(rules, game, city, selection);
                return;
            }
            Err(reason) => {
                let c = game.cities.get(city).unwrap();
                let reject_head = match c.production_bank.queue.first() {
                    Some(Production::Unit(_)) => true,
                    Some(item @ Production::Project(_)) => {
                        reason == construction::INSUFFICIENT_STRATEGIC_STOCK
                            || crate::fortifications::recovery(rules, item)
                                && crate::fortifications::recovery_gate(rules, game, city).is_err()
                    }
                    Some(item) => unavailable_building_repair(rules, game, city, item),
                    None => false,
                };
                if !reject_head {
                    return;
                }
                let c = game.cities.get_mut(city).unwrap();
                let rejected = c.production_bank.queue.remove(0);
                if matches!(rejected, Production::Project(_)) {
                    release_unstarted(rules, game, city, &rejected);
                    if crate::fortifications::recovery(rules, &rejected) {
                        game.cities
                            .get_mut(city)
                            .unwrap()
                            .production_bank
                            .remove(&rejected);
                    }
                }
            }
            Ok(None) => return,
        }
    }
}

/// Readiness of the first waiting order when the city has no active order.
/// A blocked head remains a valid saved directive, and the policy can edit it.
pub fn queue_head_status(rules: &Ruleset, game: &Game, city: CityId) -> Option<Result<(), String>> {
    plan_head(rules, game, city, None)
        .transpose()
        .map(|plan| plan.map(|_| ()))
}

pub(super) fn validate_queue(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    c: &City,
) -> Result<(), String> {
    if order_count(c) > PRODUCTION_QUEUE_LIMIT {
        return Err("production queue exceeds its limit".into());
    }
    let queue = &c.production_bank.queue;
    for (index, item) in queue.iter().enumerate() {
        let valid = match item {
            Production::Unit(order) => rules.units.get(order.as_str()).is_some_and(|def| {
                def.acquisition == crate::rules::UnitAcquisition::Trainable
                    && (order.formation == crate::model::UnitFormation::Single
                        || crate::formation_production::eligible(def))
            }),
            Production::Building(key) => rules.buildings.contains_key(key.as_str()),
            Production::District { kind, plot, layout } => {
                c.production_bank.investment(item).is_some()
                    && placed_district(game, city, kind, *plot)
                        .and_then(|id| game.districts.get(id))
                        .is_some_and(|district| district.layout == *layout)
            }
            Production::Wonder { .. } => c.production_bank.investment(item).is_some(),
            Production::Project(key) => {
                rules.projects.contains_key(key.as_str()) && !continuous(rules, item)
            }
            Production::Repair(target) => match target {
                crate::tactics::RepairTarget::District(id) => {
                    game.districts.get(*id).is_some_and(|d| d.city == city)
                }
                crate::tactics::RepairTarget::Building { district, building } => {
                    game.districts
                        .get(*district)
                        .is_some_and(|d| d.city == city)
                        && rules.buildings.contains_key(building)
                }
                crate::tactics::RepairTarget::Wonder(plot) => {
                    crate::production::pillaged_wonder_at(game, city, *plot).is_some()
                }
            },
        };
        if !valid {
            return Err("invalid production queue order".into());
        }
        if !repeatable(rules, item)
            && (c.production.as_ref() == Some(item) || queue[..index].contains(item))
        {
            return Err("duplicate unique production queue order".into());
        }
    }
    Ok(())
}
