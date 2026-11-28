//! Saved future orders and their activation through the production lifecycle.
use super::{
    SelectionPlan, apply_investment, apply_selection, continuous, placed_district,
    plan_queue_activation, release_unstarted, retire_active, unavailable_building_repair,
};
use crate::{
    ids::CityId,
    model::{City, DistrictLayout, Game, Production, WonderLayout},
    query::construction,
    rules::{Ruleset, compiled_construction::ConstructionCatalog},
};
use serde::{Deserialize, Serialize};

/// Includes the active commitment and all waiting orders.
pub const PRODUCTION_QUEUE_LIMIT: usize = 8;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProductionQueue(Vec<QueuedProduction>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum QueuedProduction {
    ExplicitWonder {
        explicit_wonder_placement: Production,
    },
    Order(Production),
}

impl QueuedProduction {
    pub(crate) fn item(&self) -> &Production {
        match self {
            Self::ExplicitWonder {
                explicit_wonder_placement,
            } => explicit_wonder_placement,
            Self::Order(item) => item,
        }
    }

    fn item_mut(&mut self) -> &mut Production {
        match self {
            Self::ExplicitWonder {
                explicit_wonder_placement,
            } => explicit_wonder_placement,
            Self::Order(item) => item,
        }
    }

    pub(crate) fn explicit_wonder(&self) -> bool {
        matches!(self, Self::ExplicitWonder { .. })
    }
}

impl ProductionQueue {
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn first(&self) -> Option<&Production> {
        self.get(0)
    }
    pub fn get(&self, index: usize) -> Option<&Production> {
        self.entry(index).map(QueuedProduction::item)
    }
    pub fn iter(&self) -> impl Iterator<Item = &Production> {
        self.0.iter().map(QueuedProduction::item)
    }
    pub fn contains(&self, item: &Production) -> bool {
        self.iter().any(|queued| queued == item)
    }
    pub fn push(&mut self, item: Production) {
        self.0.push(QueuedProduction::Order(item));
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub(crate) fn entry(&self, index: usize) -> Option<&QueuedProduction> {
        self.0.get(index)
    }
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Production> {
        self.0.iter_mut().map(QueuedProduction::item_mut)
    }
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&Production) -> bool) {
        self.0.retain(|entry| keep(entry.item()));
    }
    pub(crate) fn insert(&mut self, index: usize, entry: QueuedProduction) {
        self.0.insert(index, entry);
    }
}

impl From<Vec<Production>> for ProductionQueue {
    fn from(items: Vec<Production>) -> Self {
        Self(items.into_iter().map(QueuedProduction::Order).collect())
    }
}

impl std::ops::Index<usize> for ProductionQueue {
    type Output = Production;

    fn index(&self, index: usize) -> &Production {
        self.0[index].item()
    }
}

impl<T: AsRef<[Production]>> PartialEq<T> for ProductionQueue {
    fn eq(&self, other: &T) -> bool {
        self.iter().eq(other.as_ref())
    }
}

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
        entry: QueuedProduction,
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
    SwapSpatialFront {
        city: CityId,
        index: usize,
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

pub(crate) fn stock_spatial_order(rules: &Ruleset, item: &Production) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
        && matches!(
            item,
            Production::District { .. } | Production::Wonder { .. }
        )
}

pub(super) fn keeps_waiting_copy(rules: &Ruleset, item: &Production) -> bool {
    repeatable(rules, item) || stock_spatial_order(rules, item)
}

pub(crate) fn placed_wonder_order<'a>(city: &'a City, item: &Production) -> Option<&'a Production> {
    let Production::Wonder { kind, .. } = item else {
        return None;
    };
    city.production_bank.investments.iter().map(|entry| &entry.item).find(|prior| {
        matches!(prior, Production::Wonder { kind: prior_kind, .. } if prior_kind == kind)
    })
}

pub(crate) fn explicit_wonder_plot_occupied(
    game: &Game,
    city: CityId,
    entry: &QueuedProduction,
) -> bool {
    entry.explicit_wonder()
        && matches!(entry.item(), Production::Wonder { kind, plot, .. }
            if game.world.wonder_sites.get(plot).is_some_and(|site| site.city == city && site.kind == *kind))
}

pub(super) fn take_active_entry(city: &mut City) -> Option<QueuedProduction> {
    let item = city.production.take()?;
    Some(match city.production_bank.explicit_wonder_front.take() {
        Some(explicit_wonder_placement) => QueuedProduction::ExplicitWonder {
            explicit_wonder_placement,
        },
        None => QueuedProduction::Order(item),
    })
}

fn retire_active_entry(rules: &Ruleset, game: &mut Game, city: CityId) -> QueuedProduction {
    let explicit = game
        .cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .explicit_wonder_front
        .take();
    let previous = retire_active(rules, game, city).unwrap();
    match explicit {
        Some(explicit_wonder_placement) => QueuedProduction::ExplicitWonder {
            explicit_wonder_placement,
        },
        None => QueuedProduction::Order(previous),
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
        && (keeps_waiting_copy(rules, item) || !city.production_bank.queue.contains(item))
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
    if !keeps_waiting_copy(rules, item)
        && (city.production.as_ref() == Some(item) || city.production_bank.queue.contains(item))
    {
        return Err("production order already scheduled".into());
    }
    Ok(())
}

pub(crate) fn can_swap_active(rules: &Ruleset, c: &City, item: &Production) -> bool {
    c.production.as_ref().is_some_and(|active| {
        (active != item || stock_spatial_order(rules, item)) && !continuous(rules, active)
    })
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
                item.bind_district_kind(game.systems.district_types.as_ref());
                item.bind_wonder_kind(game.systems.wonder_types.as_ref());
                if stock_spatial_order(rules, &item) {
                    let placed = placed_wonder_order(c, &item);
                    if placed.is_some_and(|prior| prior != &item)
                        && !valid_wonder_footprint(rules, game, &item)
                    {
                        return Err("invalid queued wonder footprint".into());
                    }
                    let admission = placed.unwrap_or(&item);
                    construction::confirm_spatial_acquisition(
                        rules, game, city, admission, None, catalog,
                    )?;
                    construction::selection_payment(rules, game, city, admission, false, catalog)?;
                    let entry =
                        if matches!(item, Production::Wonder { .. }) && placed != Some(&item) {
                            QueuedProduction::ExplicitWonder {
                                explicit_wonder_placement: item,
                            }
                        } else {
                            QueuedProduction::Order(item)
                        };
                    return Ok(QueuePlan::Append {
                        city,
                        entry,
                        placement: None,
                    });
                }
                construction::confirm_spatial_acquisition(rules, game, city, &item, None, catalog)?;
                let plan = super::lifecycle::plan_selection(rules, game, city, item, catalog)?;
                if starting {
                    return Ok(QueuePlan::Start(plan));
                }
                return Ok(QueuePlan::Append {
                    city,
                    entry: QueuedProduction::Order(plan.item.clone()),
                    placement: Some(plan),
                });
            }
            let mut item = item.clone();
            item.bind_unit_kind(&game.units);
            item.bind_project_kind(game.systems.project_names.as_ref());
            item.bind_building_kind(game.systems.building_names.as_ref());
            construction::truth_can_enqueue(rules, game, city, &item, catalog)?;
            Ok(QueuePlan::Append {
                city,
                entry: QueuedProduction::Order(item),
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
            if stock_spatial_order(rules, item) {
                return Ok(QueuePlan::SwapSpatialFront { city, index });
            }
            Ok(QueuePlan::SwapActive {
                city,
                index,
                selection: plan_queue_activation(
                    rules,
                    game,
                    city,
                    queue.entry(index).unwrap(),
                    catalog,
                )?,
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
            entry,
            placement,
        } => {
            if let Some(plan) = placement {
                apply_investment(rules, game, &plan);
            }
            let c = game.cities.get_mut(city).unwrap();
            let starting = c.production.is_none() && c.production_bank.queue.is_empty();
            c.production_bank.queue.0.push(entry);
            if starting {
                advance_queue(rules, game, city);
            }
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
                .0
                .remove(index);
            if index == 0 {
                advance_queue(rules, game, city);
            }
        }
        QueuePlan::Move { city, from, to } => {
            let queue = &mut game.cities.get_mut(city).unwrap().production_bank.queue;
            let item = queue.0.remove(from);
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
            let previous = retire_active_entry(rules, game, city);
            game.cities.get_mut(city).unwrap().production_bank.queue.0[index] = previous;
            apply_selection(rules, game, selection);
        }
        QueuePlan::SwapSpatialFront { city, index } => {
            let previous = retire_active_entry(rules, game, city);
            let queue = &mut game.cities.get_mut(city).unwrap().production_bank.queue;
            let selected = std::mem::replace(&mut queue.0[index], previous);
            queue.insert(0, selected);
            advance_queue(rules, game, city);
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
        .entry(0)
        .map(|entry| plan_queue_activation(rules, game, city, entry, catalog))
        .transpose()
}

fn start_head(rules: &Ruleset, game: &mut Game, city: CityId, selection: SelectionPlan) {
    game.cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .queue
        .0
        .remove(0);
    apply_selection(rules, game, selection);
}

/// Check each new front against current admission, discarding rejected heads when required.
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
                    Some(Production::Building(_)) => rules.id == crate::content::STOCK_RULESET_ID,
                    Some(item) if stock_spatial_order(rules, item) => true,
                    Some(item) => unavailable_building_repair(rules, game, city, item),
                    None => false,
                };
                if !reject_head {
                    return;
                }
                let c = game.cities.get_mut(city).unwrap();
                let rejected = c.production_bank.queue.0.remove(0);
                let rejected = rejected.item();
                if matches!(rejected, Production::Project(_)) {
                    release_unstarted(rules, game, city, rejected);
                    if crate::fortifications::recovery(rules, rejected) {
                        game.cities
                            .get_mut(city)
                            .unwrap()
                            .production_bank
                            .remove(rejected);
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

pub(crate) fn valid_wonder_footprint(rules: &Ruleset, game: &Game, item: &Production) -> bool {
    let Production::Wonder { kind, plot, layout } = item else {
        return false;
    };
    let geometry = game.board.geometry();
    game.board.get(*plot).is_some()
        && rules
            .wonders
            .get(kind.as_str())
            .is_some_and(|def| match layout {
                WonderLayout::SinglePlot => !def.has_canal_layout() && !def.has_bridge_layout(),
                WonderLayout::Canal(plan) => {
                    def.has_canal_layout() && plan.valid_shape(geometry, *plot)
                }
                WonderLayout::Bridge { axis } => {
                    def.has_bridge_layout()
                        && crate::bridges::endpoints(geometry, *plot, *axis).is_some()
                }
            })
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
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let geometry = game.board.geometry();
    if let Some(request) = &c.production_bank.explicit_wonder_front
        && (!stock
            || !valid_wonder_footprint(rules, game, request)
            || !matches!((c.production.as_ref(), request),
                (Some(Production::Wonder { kind, .. }), Production::Wonder { kind: expected_kind, .. })
                if kind == expected_kind))
    {
        return Err("invalid explicit wonder queue front".into());
    }
    for (index, entry) in queue.0.iter().enumerate() {
        let item = entry.item();
        let valid = match item {
            Production::Unit(order) => rules.units.get(order.as_str()).is_some_and(|def| {
                def.acquisition == crate::rules::UnitAcquisition::Trainable
                    && (order.formation == crate::model::UnitFormation::Single
                        || crate::formation_production::eligible(def))
            }),
            Production::Building(key) => rules.buildings.contains_key(key.as_str()),
            Production::District { kind, plot, layout } => {
                if c.production_bank.investment(item).is_some() {
                    placed_district(game, city, kind, *plot)
                        .and_then(|id| game.districts.get(id))
                        .is_some_and(|district| district.layout == *layout)
                } else {
                    stock
                        && kind != "city_center"
                        && *plot != c.plot
                        && geometry.distance(c.plot, *plot).is_some_and(|d| d <= 3)
                        && rules
                            .districts
                            .get(kind.as_str())
                            .is_some_and(|def| match layout {
                                DistrictLayout::SinglePlot => !def.naval_passage,
                                DistrictLayout::NavalPassage { ports } => {
                                    def.naval_passage
                                        && crate::canals::ports_valid(geometry, *plot, *ports)
                                }
                            })
                }
            }
            Production::Wonder { .. } if entry.explicit_wonder() => {
                stock && valid_wonder_footprint(rules, game, item)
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
        if !valid || entry.explicit_wonder() && !matches!(item, Production::Wonder { .. }) {
            return Err("invalid production queue order".into());
        }
        if !keeps_waiting_copy(rules, item)
            && (c.production.as_ref() == Some(item)
                || queue.0[..index].iter().any(|prior| prior.item() == item))
        {
            return Err("duplicate unique production queue order".into());
        }
    }
    Ok(())
}
