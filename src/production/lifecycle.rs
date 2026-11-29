use super::*;
use crate::model::UnitKind;
#[cfg(test)]
use crate::research::{membership::CivicId, membership::TechnologyId};
use crate::{
    civilization::{ContentKind, replacement_for},
    environment::{CarbonUsage, record_carbon_payment, record_carbon_use},
    ids::{CityId, DistrictId, PlotId},
    model::{District, DistrictKind, Game, Player, UnitFormation, UnitOrder, WonderKind},
    rules::{Ruleset, compiled_construction::ConstructionCatalog},
    unit_economy::ResourcePayment,
};
use std::collections::BTreeSet;

pub fn district_completed(district: &District) -> bool {
    district.construction == ConstructionStatus::Complete
}

pub fn district_operational(district: &District) -> bool {
    district_completed(district) && !district.pillaged
}

pub(crate) fn is_stock_janissary(_rules: &Ruleset, kind: UnitKind) -> bool {
    kind == UnitKind::Janissary
}

pub(crate) fn charge_janissary_population(rules: &Ruleset, game: &mut Game, city: CityId) {
    let c = game.cities.get(city).unwrap();
    if c.population <= 2
        || c.owner != c.founder
        || !crate::civilization::traits::has(
            rules,
            game.players.get(c.owner).unwrap(),
            crate::civilization::traits::Trait::GrandVizier,
        )
    {
        return;
    }
    let previous = c.population;
    game.cities.get_mut(city).unwrap().population -= 1;
    crate::city_economy::population_changed(rules, game, city, previous);
}

pub fn continuous(rules: &Ruleset, item: &Production) -> bool {
    matches!(item, Production::Project(key) if rules.projects.get(*key).is_some_and(|d| d.process.is_some()))
}

pub fn progress(game: &Game, city: CityId) -> i32 {
    game.cities.get(city).map_or(0, |c| {
        c.production
            .as_ref()
            .map_or(0, |item| c.production_bank.invested(item))
    })
}

/// Physical placement is independent of which target is currently selected.
pub fn placed_district(
    game: &Game,
    city: CityId,
    kind: &DistrictKind,
    plot: crate::ids::PlotId,
) -> Option<DistrictId> {
    let id = game.board.get(plot)?.district?;
    let district = game.districts.get(id)?;
    (district.city == city && &district.kind == kind && !district_completed(district)).then_some(id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionChange {
    Started { placed: Option<DistrictId> },
    Resumed,
}

pub struct SelectionPlan {
    city: CityId,
    owner: crate::ids::PlayerId,
    pub(super) item: Production,
    existing: bool,
    finite: bool,
    cost_basis: Option<i32>,
    preserve_wonder_feature: bool,
    payment: Option<ResourcePayment>,
    explicit_wonder_front: Option<Production>,
}

impl SelectionPlan {
    pub(crate) fn order(&self) -> (CityId, &Production) {
        (self.city, &self.item)
    }
}

pub fn plan_start_or_resume(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: Production,
) -> Result<SelectionPlan, String> {
    plan_selection(rules, game, city, item, None)
}

pub(super) fn plan_queue_activation(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    entry: &super::QueuedProduction,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<SelectionPlan, String> {
    if super::explicit_wonder_plot_occupied(game, city, entry) {
        return Err("explicit wonder plot already contains the placed wonder".into());
    }
    plan_from_source(
        rules,
        game,
        city,
        entry.item().clone(),
        Some(entry),
        catalog,
    )
}

pub(super) fn plan_selection(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: Production,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<SelectionPlan, String> {
    plan_from_source(rules, game, city, item, None, catalog)
}

fn plan_from_source(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    mut item: Production,
    queue_entry: Option<&super::QueuedProduction>,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<SelectionPlan, String> {
    let c = game.cities.get(city).ok_or("unknown production city")?;
    let from_queue = queue_entry.is_some();
    if c.production.as_ref() == Some(&item) {
        return Err("production already selected".into());
    }
    let payment = crate::query::construction::selection_payment(
        rules, game, city, &item, from_queue, catalog,
    )?;
    // A queued Wonder validates its requested plot but continues the city's
    // previously placed Wonder at the original site.
    let explicit_wonder_front = (matches!(item, Production::Wonder { .. })
        && queue_entry.map_or_else(
            || c.production_bank.investment(&item).is_none(),
            super::QueuedProduction::explicit_wonder,
        ))
    .then(|| item.clone());
    if from_queue && let Some(prior) = super::placed_wonder_order(c, &item) {
        item = prior.clone();
    }
    let owner = c.owner;
    let existing = c.production_bank.investment(&item).is_some();
    let finite = !continuous(rules, &item);
    let (cost_basis, preserve_wonder_feature) = if !existing && finite {
        let (cost, preserve) = if let Production::Wonder { kind, plot, .. } = &item {
            let definition = crate::query::construction::wonder_definition(rules, catalog, kind);
            let feature = game.board.get(*plot).and_then(|tile| tile.feature);
            (
                definition.map(|def| def.cost),
                super::sites::preserves_feature(definition, feature),
            )
        } else {
            (
                crate::query::production_cost_basis(rules, game, city, &item),
                false,
            )
        };
        (
            Some(
                cost.filter(|cost| *cost >= 0)
                    .ok_or("production cost unavailable")?,
            ),
            preserve,
        )
    } else {
        (None, false)
    };
    Ok(SelectionPlan {
        city,
        owner,
        item,
        existing,
        finite,
        cost_basis,
        preserve_wonder_feature,
        payment,
        explicit_wonder_front,
    })
}

/// Consume the selection prepared against this same authoritative state.
pub(crate) fn apply_selection(
    rules: &Ruleset,
    game: &mut Game,
    plan: SelectionPlan,
) -> SelectionChange {
    retire_active(rules, game, plan.city);
    if let Some(payment) = plan.payment.as_ref().filter(|payment| payment.amount > 0) {
        let player = game
            .players
            .get_mut(plan.owner)
            .expect("validated production owner");
        let reserved = player.reserved_resources.amount_mut(payment.resource);
        *reserved = reserved.saturating_add(payment.amount);
    }
    let change = if plan.finite {
        apply_investment(rules, game, &plan)
    } else {
        SelectionChange::Started { placed: None }
    };
    let c = game
        .cities
        .get_mut(plan.city)
        .expect("validated production city");
    c.production = Some(plan.item);
    c.production_bank.explicit_wonder_front = plan.explicit_wonder_front;
    change
}

/// Install a previously validated investment. Authored queued sites can use
/// this before selection, without drawing overflow.
pub(super) fn apply_investment(
    rules: &Ruleset,
    game: &mut Game,
    plan: &SelectionPlan,
) -> SelectionChange {
    let SelectionPlan {
        city,
        owner,
        ref item,
        existing,
        cost_basis,
        ..
    } = *plan;
    if existing {
        SelectionChange::Resumed
    } else {
        let placed = if let Production::District { kind, plot, layout } = item {
            let id = game.insert_district(District {
                layout: layout.clone(),
                construction: ConstructionStatus::Placed,
                construction_cost: cost_basis.expect("finite district quote"),
                construction_cost_is_fixed: true,
                city,
                kind: kind.clone(),
                plot: *plot,
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(id);
            crate::district_pricing::refresh_type(rules, game, owner, kind);
            crate::fortifications::initialize_district(rules, game, id);
            let preserve_feature = crate::civilization::traits::has(
                rules,
                game.players.get(owner).unwrap(),
                crate::civilization::traits::Trait::NineDragonRiverDelta,
            );
            if !preserve_feature
                && game.board.get(*plot).unwrap().feature
                    != Some(crate::model::Feature::Floodplains)
            {
                crate::vegetation::set_feature(game, *plot, None);
            }
            game.remove_improvement(*plot);
            let tile = game.board.get_mut(*plot).unwrap();
            tile.district = Some(id);
            // Resource removal is restricted to bonus resources; the placement
            // validator remains responsible for strategic/luxury restrictions.
            if tile.resource.is_some_and(|key| {
                rules
                    .resources
                    .get(key)
                    .is_some_and(|d| d.class == crate::rules::ResourceClass::Bonus)
            }) {
                tile.resource = None;
            }
            crate::resources::note_luxury_plot_change(game, *plot);
            crate::resources::reconcile_luxury_amenities(rules, game);
            crate::environment::refresh_city_free_power(rules, game, city);
            crate::city_economy::assign_citizens(rules, game, city);
            Some(id)
        } else {
            None
        };
        if let Production::Wonder { kind, plot, layout } = item {
            super::place_wonder(
                rules,
                game,
                city,
                kind,
                *plot,
                layout,
                plan.preserve_wonder_feature,
            );
            if let crate::model::WonderLayout::Canal(plan) = layout {
                crate::canals::place_sides(rules, game, city, plan);
            }
        }
        game.cities
            .get_mut(city)
            .unwrap()
            .production_bank
            .investments
            .push(ProductionInvestment {
                item: item.clone(),
                invested: ProductionWork::ZERO,
                completion_overflow: None,
                upfront_resources: Default::default(),
                pending_unit_carbon_payer: None,
                started_turn: game.turn,
            });
        SelectionChange::Started { placed }
    }
}

fn live_payment(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Option<(ResourcePayment, CarbonUsage)> {
    let speed = crate::environment::speed_percent(game);
    match item {
        Production::Unit(order) => {
            use crate::formation_production::{
                CityResourceTerms, has_formation_discount_building, has_ikanda_formation_discount,
            };
            use crate::rules::Domain;
            let def = rules.units.get(order.kind)?;
            let has_facility = order.formation != UnitFormation::Single
                && has_formation_discount_building(rules, game, city, def.domain);
            let terms = CityResourceTerms {
                retained_percent: crate::unit_economy::adapter::acquisition_retained_percent(
                    game, city,
                ),
                has_military_academy: has_facility && def.domain == Domain::Land,
                has_seaport: has_facility && def.domain == Domain::Sea,
                has_ikanda: order.formation != UnitFormation::Single
                    && def.domain == Domain::Land
                    && has_ikanda_formation_discount(rules, game, city),
            };
            terms
                .cost(def, order, speed)
                .map(|payment| (payment, CarbonUsage::Unit))
        }
        Production::Project(kind) => {
            crate::query::construction::project_resource_quote(rules.projects.get(*kind)?, speed)
                .map(|payment| (payment, CarbonUsage::Project))
        }
        _ => None,
    }
}

fn debit_front_work(rules: &Ruleset, game: &mut Game, city: CityId, item: &Production) {
    if let Some((payment, usage)) = live_payment(rules, game, city, item) {
        let owner = game.cities.get(city).unwrap().owner;
        let player = game.players.get_mut(owner).unwrap();
        player
            .reserved_resources
            .deduct_clamped(payment.resource, payment.amount);
        player
            .resources
            .deduct_clamped(payment.resource, payment.amount);
        crate::resources::note_resource_owner_change(game, owner);
        record_carbon_payment(game, owner, Some(&payment), usage);
    }
}

pub(super) fn release_unstarted(rules: &Ruleset, game: &mut Game, city: CityId, item: &Production) {
    let c = game.cities.get(city).unwrap();
    if c.production_bank.exact_investment(item) <= ProductionWork::ZERO
        && !c.production_bank.has_historical_payment(item)
        && let Some((payment, _)) = live_payment(rules, game, city, item)
    {
        let owner = c.owner;
        let player = game.players.get_mut(owner).unwrap();
        player
            .reserved_resources
            .deduct_clamped(payment.resource, payment.amount);
    }
}

/// Retire the selected order, releasing its live quote before any owner or city change.
pub(crate) fn retire_active(rules: &Ruleset, game: &mut Game, city: CityId) -> Option<Production> {
    let c = game.cities.get_mut(city)?;
    c.production_bank.explicit_wonder_front = None;
    let item = c.production.take()?;
    crate::npc::city_state_improvements::retire_order(game, city);
    release_unstarted(rules, game, city, &item);
    Some(item)
}

pub(crate) fn plan_direct_selection(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: Production,
    catalog: Option<&ConstructionCatalog<'_, '_>>,
) -> Result<SelectionPlan, String> {
    let c = game.cities.get(city).ok_or("unknown production city")?;
    super::check_direct_selection(rules, c, &item)?;
    plan_selection(rules, game, city, item, catalog)
}

pub(crate) fn apply_direct_selection(
    rules: &Ruleset,
    game: &mut Game,
    plan: SelectionPlan,
) -> SelectionChange {
    if !super::keeps_waiting_copy(rules, &plan.item) {
        game.cities
            .get_mut(plan.city)
            .unwrap()
            .production_bank
            .queue
            .retain(|queued| queued != &plan.item);
    }
    apply_selection(rules, game, plan)
}

/// Start or resume an order using the shared construction preflight.
pub fn select(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    item: Production,
) -> Result<SelectionChange, String> {
    let plan = plan_direct_selection(rules, game, city, item, None)?;
    Ok(apply_direct_selection(rules, game, plan))
}

fn blocked_project_order(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    owner: crate::ids::PlayerId,
    item: &Production,
) -> bool {
    let Production::Project(key) = item else {
        return false;
    };
    !crate::congress::competition_project_allowed(game, owner, *key)
        || rules.projects.get(*key).is_some_and(|project| {
            project.district_economy.is_some()
                && !district_projects::can_continue(rules, game, city, project)
        })
        || ((crate::space_race::SpaceProject::from_kind(*key).is_some()
            || crate::congress::decommissioned_plant(*key).is_some())
            && crate::query::can_continue_production(rules, game, city, item).is_err())
}

pub(crate) fn unavailable_building_repair(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> bool {
    use crate::tactics::RepairTarget;

    {
        return matches!(
            item,
            Production::Repair(RepairTarget::Building { .. } | RepairTarget::Wonder(_))
        ) && crate::query::can_continue_production(rules, game, city, item).is_err();
    }
}

/// Credit fixed work already expressed in the selected item's progress units.
pub fn add(rules: &Ruleset, game: &mut Game, city: CityId, amount: i32) -> Result<(), String> {
    add_credit(
        rules,
        game,
        city,
        amount.into(),
        None,
        &RecurringEligibility::default(),
    )
    .map(|_| ())
}

#[derive(Clone, Copy)]
struct ModifiedCredit {
    overflow_eligible: ProductionWork,
    quoted_percent: Option<i64>,
}

impl ModifiedCredit {
    fn live(overflow_eligible: ProductionWork) -> Self {
        Self {
            overflow_eligible,
            quoted_percent: None,
        }
    }

    fn percent(self, rules: &Ruleset, game: &Game, city: CityId) -> i64 {
        self.quoted_percent
            .unwrap_or_else(|| crate::query::production_percent(rules, game, city))
    }
}

/// The active order was checked immediately before city settlement. Work and
/// conversion banks may be updated before credit; a newly selected front needs
/// its own admission check.
#[derive(Default)]
pub(crate) struct RecurringEligibility {
    checked_order: Option<(CityId, Production)>,
}

impl RecurringEligibility {
    pub(crate) fn check(rules: &Ruleset, game: &Game, city: CityId) -> Option<Self> {
        let c = game.cities.get(city)?;
        let order = c.production.as_ref();
        if order.is_some_and(|item| {
            unavailable_building_repair(rules, game, city, item)
                || blocked_project_order(rules, game, city, c.owner, item)
        }) {
            return None;
        }
        Some(Self {
            checked_order: order
                .filter(|item| matches!(item, Production::Project(_) | Production::Repair(_)))
                .map(|item| (city, item.clone())),
        })
    }

    fn checked(&self, city: CityId, order: &Production) -> bool {
        self.checked_order
            .as_ref()
            .is_some_and(|(checked_city, checked_order)| {
                *checked_city == city && checked_order == order
            })
    }
}

/// Recurring Production can carry over up to the city's generic Production.
pub(crate) fn add_recurring(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    production: BuildProduction,
    eligibility: RecurringEligibility,
) -> Result<i32, String> {
    add_credit(
        rules,
        game,
        city,
        production.category.max(ProductionWork::ZERO),
        Some(ModifiedCredit::live(
            production.generic.max(ProductionWork::ZERO),
        )),
        &eligibility,
    )
}

/// Direct work makes its full unmodified Production eligible to carry.
pub(crate) struct DirectCredit {
    work: ModifiedCredit,
}

impl DirectCredit {
    fn live(rules: &Ruleset, amount: i32) -> Self {
        Self {
            work: ModifiedCredit::live(direct_input(rules, amount)),
        }
    }

    /// Preserve rates read before the worker changes the plot or spends a charge.
    pub(crate) fn quote(rules: &Ruleset, game: &Game, city: CityId, amount: i32) -> Self {
        let mut credit = Self::live(rules, amount);
        if game
            .cities
            .get(city)
            .and_then(|c| c.production.as_ref())
            .is_some_and(|item| crate::fortifications::recovery(rules, item))
        {
            credit.work.quoted_percent = Some(crate::query::production_percent(rules, game, city));
        }
        credit
    }

    pub(crate) fn apply(
        self,
        rules: &Ruleset,
        game: &mut Game,
        city: CityId,
    ) -> Result<i32, String> {
        add_credit(
            rules,
            game,
            city,
            self.work.overflow_eligible,
            Some(self.work),
            &RecurringEligibility::default(),
        )
    }
}

/// Great Person production can finish the order, but earns no overflow.
pub(crate) fn add_great_person(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    amount: i32,
) -> Result<(), String> {
    if let Some(c) = game.cities.get(city)
        && c.production
            .as_ref()
            .is_some_and(|item| blocked_project_order(rules, game, city, c.owner, item))
    {
        return Ok(());
    }
    add_credit(
        rules,
        game,
        city,
        direct_input(rules, amount),
        Some(ModifiedCredit::live(ProductionWork::ZERO)),
        &RecurringEligibility::default(),
    )
    .map(|_| ())
}

fn add_credit(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    base: ProductionWork,
    mut work: Option<ModifiedCredit>,
    eligibility: &RecurringEligibility,
) -> Result<i32, String> {
    if base < ProductionWork::ZERO {
        return Err("negative production credit".into());
    }

    let mut c = game.cities.get(city).ok_or("unknown production city")?;
    if c.production.as_ref().is_some_and(|item| {
        if matches!(item, Production::Building(_)) {
            crate::query::can_continue_production(rules, game, city, item).is_err()
        } else {
            !eligibility.checked(city, item) && unavailable_building_repair(rules, game, city, item)
        }
    }) {
        // Preserve the supplied work, then apply the new front's production rate.
        retire_active(rules, game, city);
        super::advance_queue(rules, game, city);
        work = work.map(|work| ModifiedCredit::live(work.overflow_eligible));
        c = game.cities.get(city).unwrap();
    }
    if let Some(item) = c
        .production
        .as_ref()
        .filter(|item| crate::fortifications::recovery(rules, item))
        .cloned()
    {
        return credit_outer_repair(rules, game, city, item, base, work);
    }
    if let Some(credited) = update_unit_progress(rules, game, city, base)? {
        return Ok(credited);
    }
    let c = game.cities.get(city).unwrap();
    let selected = c.production.as_ref().filter(|item| {
        !continuous(rules, item)
            && (eligibility.checked(city, item)
                || !blocked_project_order(rules, game, city, c.owner, item))
    });
    let priced_work = work.and_then(|work| {
        let cost = crate::query::production_cost_in_city(rules, game, city, selected?)?;
        Some((work, cost))
    });
    let has_selected = selected.is_some();
    if let Some(item) = selected {
        let account = c
            .production_bank
            .investment(item)
            .ok_or("selected production has no investment")?;
        if account.invested <= ProductionWork::ZERO && account.upfront_resources.is_empty() {
            let item = item.clone();
            debit_front_work(rules, game, city, &item);
        }
    }
    let rated_work = priced_work.map(|(work, cost)| {
        let rate = crate::query::stock_production_work_rate(rules, game, city);
        (work, cost, rate)
    });
    let c = game.cities.get_mut(city).unwrap();
    let credited = if let (Some(item), Some((work, cost, rate))) = (&c.production, rated_work) {
        let (credited, raw) = c.production_bank.credit_work(
            item,
            cost.into(),
            base,
            work.overflow_eligible,
            rate,
            true,
        )?;
        if let Production::Project(key) = item {
            district_projects::accrue(
                &mut c.production_bank,
                &rules.projects[*key],
                raw,
                cost.into(),
            );
        }
        credited
    } else {
        let selected = c.production.as_ref().filter(|_| has_selected);
        let credited = if selected.is_none() {
            work.map_or(base, |work| work.overflow_eligible)
        } else {
            base
        };
        c.production_bank.credit_exact(selected, credited)?;
        credited
    };
    if credited > ProductionWork::ZERO
        && let Some(item @ Production::Unit(_)) = c.production.clone()
    {
        record_historical_unit_carbon(game, city, &item);
    }
    Ok(credited.hundredths())
}

fn direct_input(_rules: &Ruleset, amount: i32) -> ProductionWork {
    ProductionWork::from_stock_source(amount)
}

/// Explicit receipts from authored games have already spent their resources.
fn record_historical_unit_carbon(game: &mut Game, city: CityId, item: &Production) {
    if let Some(receipt) = game
        .cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .investment_mut(item)
        && receipt.invested > ProductionWork::ZERO
        && let Some(payer) = receipt.pending_unit_carbon_payer.take()
    {
        let payments = receipt.upfront_resources.clone();
        for (resource, amount) in payments {
            record_carbon_use(game, payer, resource, amount, CarbonUsage::Unit);
        }
    }
}

fn credit_outer_repair(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    item: Production,
    base: ProductionWork,
    work: Option<ModifiedCredit>,
) -> Result<i32, String> {
    use crate::fortifications;

    if fortifications::recovery_gate(rules, game, city).is_err() {
        retire_active(rules, game, city);
        let bank = &mut game.cities.get_mut(city).unwrap().production_bank;
        bank.remove(&item);
        bank.overflow = ProductionWork::ZERO;
        return Ok(0);
    }
    let cost = fortifications::remaining_work(rules, game, city);
    let invested = game
        .cities
        .get(city)
        .unwrap()
        .production_bank
        .investment(&item)
        .ok_or("selected Outer Defenses repair has no investment")?
        .invested;
    let (healed, credited, overflow_eligible) = if let Some(work) = work {
        let percent = work.percent(rules, game, city);
        let bank = &mut game.cities.get_mut(city).unwrap().production_bank;
        let total = base.saturating_add(std::mem::take(&mut bank.overflow));
        let effective =
            fortifications::modified_repair_work_exact(rules, game, city, total, percent);
        let healed = (effective.saturating_mul(10) / 256).min(i128::from(u32::MAX)) as u32;
        (
            healed,
            fortifications::repair_work_hundredths(effective),
            work.overflow_eligible,
        )
    } else {
        // Authored grants are already effective work in hundredths.
        ((base.hundredths() / 10) as u32, base.hundredths(), base)
    };
    if fortifications::repair_outer(rules, game, city, healed) {
        retire_active(rules, game, city);
        let c = game.cities.get_mut(city).unwrap();
        c.production_bank.remove(&item);
        let remaining = ProductionWork::from_hundredths(cost)
            .saturating_sub(invested)
            .max(ProductionWork::ZERO);
        let carry = base
            .min(overflow_eligible)
            .saturating_sub(remaining)
            .max(ProductionWork::ZERO);
        c.production_bank.overflow = c.production_bank.overflow.saturating_add(carry);
        if let Production::Project(key) = &item {
            *c.completed_projects.entry(*key).or_default() += 1;
        }
        let actor = c.owner;
        crate::engine::emit_game_event(
            game,
            crate::engine::GameEvent::ProductionCompleted {
                actor,
                city,
                item,
                source: crate::engine::ProductionSource::Production,
                plaza_legacy_resolved: false,
            },
        );
    } else if invested != ProductionWork::ZERO {
        game.cities
            .get_mut(city)
            .unwrap()
            .production_bank
            .investment_mut(&item)
            .unwrap()
            .invested = ProductionWork::ZERO;
    }
    Ok(credited)
}

/// Move deferred Wonder salvage into ordinary city overflow.
pub(crate) fn release_wonder_salvage(game: &mut Game, city: CityId) {
    if let Some(c) = game.cities.get_mut(city)
        && c.owner == game.active_player
    {
        c.production_bank.release_wonder_salvage();
    }
}

/// Consume accounting before the engine's single construction callback.
/// Callers preflight requirements and deployment before this mutation.
pub fn finish(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    item: &Production,
    cost: i32,
) -> Result<(), String> {
    let overflow = take_completed_order(rules, game, city, item, cost)?;
    bank_overflow(game, city, overflow);
    Ok(())
}

pub(crate) fn take_completed_order(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    item: &Production,
    cost: i32,
) -> Result<ProductionWork, String> {
    let c = game.cities.get(city).ok_or("unknown production city")?;
    if c.production.as_ref() != Some(item) {
        return Err("completion target is not selected".into());
    }
    if cost < 0 {
        return Err("negative production cost".into());
    }
    let entry = c
        .production_bank
        .investment(item)
        .ok_or("production investment missing")?;
    if entry.invested < cost.into() {
        return Err("production investment insufficient".into());
    }
    // Units retire with the old work still present. Projects clear it before retiring.
    if matches!(item, Production::Unit(_)) {
        retire_active(rules, game, city);
    }
    let entry = game
        .cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .take_completed(item, cost.into())?;
    if !matches!(item, Production::Unit(_)) {
        retire_active(rules, game, city);
    }
    Ok(entry.earned_overflow(cost.into()))
}

pub(crate) fn bank_overflow(game: &mut Game, city: CityId, overflow: ProductionWork) {
    if let Some(c) = game.cities.get_mut(city) {
        c.production_bank
            .credit_exact(None, overflow)
            .expect("nonnegative overflow");
    }
}

/// A grant/purchase of a unique structure supersedes that same city's commitment.
/// Units and repeatable projects represent separate copies and remain invested.
pub fn acquisition_completed(game: &mut Game, city: CityId, item: &Production) {
    clear_acquired_order(game, city, item, true);
    if let Production::Wonder { kind, .. } = item {
        let releases: Vec<_> = game
            .cities
            .iter()
            .flat_map(|(city, c)| {
                c.production_bank
                    .investments
                    .iter()
                    .filter_map(move |entry| match &entry.item {
                        Production::Wonder {
                            kind: k,
                            layout: crate::model::WonderLayout::Canal(plan),
                            ..
                        } if k == kind => Some((city, plan.clone())),
                        _ => None,
                    })
            })
            .collect();
        for (city, plan) in releases {
            crate::canals::release_plan(game, city, &plan);
        }
        let active_player = game.active_player;
        for (_, c) in game.cities.iter_mut() {
            c.production_bank.queue.retain(
                |queued| !matches!(queued, Production::Wonder { kind: k, .. } if k == kind),
            );
            let lost: Vec<_> = c
                .production_bank
                .investments
                .iter()
                .filter(
                    |entry| matches!(&entry.item, Production::Wonder {kind: k, ..} if k == kind),
                )
                .map(|entry| entry.item.clone())
                .collect();
            for target in lost {
                if let Some(entry) = c.production_bank.remove(&target) {
                    c.production_bank
                        .record_wonder_salvage(entry.invested, c.owner == active_player);
                }
                if c.production.as_ref() == Some(&target) {
                    c.production = None;
                    c.production_bank.explicit_wonder_front = None;
                }
            }
        }
        let lost_sites: Vec<_> = game
            .world
            .wonder_sites
            .iter()
            .filter(|(_, site)| site.kind == *kind && site.status == ConstructionStatus::Placed)
            .map(|(plot, _)| *plot)
            .collect();
        for plot in lost_sites {
            super::placed_wonder_site_removed(game, plot);
        }
    }
}

pub(crate) fn stock_district_acquisition_completed(
    game: &mut Game,
    city: CityId,
    item: &Production,
) {
    clear_acquired_order(game, city, item, false);
}

fn clear_acquired_order(game: &mut Game, city: CityId, item: &Production, clear_waiting: bool) {
    if !matches!(item, Production::Unit(_) | Production::Project(_))
        && let Some(c) = game.cities.get_mut(city)
    {
        c.production_bank.remove(item);
        if clear_waiting {
            c.production_bank.queue.retain(|queued| queued != item);
        }
        if c.production.as_ref() == Some(item) {
            c.production = None;
            c.production_bank.explicit_wonder_front = None;
            crate::npc::city_state_improvements::retire_order(game, city);
        }
    }
}

/// Stock World Wonder completion settles every city before the winner banks overflow.
pub(crate) fn settle_wonder_race(
    rules: &Ruleset,
    game: &mut Game,
    winner: CityId,
    item: &Production,
    trace: &mut Vec<String>,
) {
    let Production::Wonder { kind, .. } = item else {
        unreachable!("Wonder race requires a completed World Wonder");
    };
    clear_acquired_order(game, winner, item, false);
    if let Some(c) = game.cities.get_mut(winner) {
        c.production_bank.queue.retain(
            |queued| !matches!(queued, Production::Wonder { kind: queued_kind, .. } if queued_kind == kind),
        );
    }
    let cities: Vec<_> = game
        .players
        .iter()
        .filter(|(_, player)| player.alive)
        .flat_map(|(owner, player)| {
            crate::lifecycle::occupied_city_slots(player).map(move |(_, city)| (owner, city))
        })
        .collect();
    for (owner, city) in cities {
        if city != winner && game.cities.get(city).is_some_and(|c| c.owner == owner) {
            settle_wonder_loss(rules, game, owner, city, kind, trace);
        }
    }
}

fn settle_wonder_loss(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    city: CityId,
    kind: &WonderKind,
    trace: &mut Vec<String>,
) {
    let matching =
        |item: &Production| matches!(item, Production::Wonder { kind: k, .. } if k == kind);
    let c = game.cities.get(city).unwrap();
    let sites: Vec<_> = c
        .territory
        .iter()
        .copied()
        .filter(|plot| {
            game.world.wonder_sites.get(plot).is_some_and(|site| {
                site.city == city && site.kind == *kind && site.status == ConstructionStatus::Placed
            })
        })
        .collect();
    let had_active = c.production.is_some();
    let lost_active = c.production.as_ref().is_some_and(matching);
    if sites.is_empty()
        && !lost_active
        && !c.production_bank.queue.iter().any(matching)
        && !c
            .production_bank
            .investments
            .iter()
            .any(|entry| matching(&entry.item))
    {
        return;
    }
    let invested = sites.first().map_or(0, |plot| {
        let target = Production::Wonder {
            kind: kind.clone(),
            plot: *plot,
            layout: game.world.wonder_sites[plot].layout.clone(),
        };
        c.production_bank.invested(&target)
    });
    let previous_head = c.production_bank.queue.first().cloned();
    if lost_active {
        retire_active(rules, game, city);
    }
    let bank = &mut game.cities.get_mut(city).unwrap().production_bank;
    bank.queue.retain(|item| !matching(item));
    bank.investments.retain(|entry| !matching(&entry.item));
    for plot in sites {
        if *kind == WonderKind::PanamaCanal {
            super::remove_placed_wonder_marker(game, plot);
            remove_adjacent_canals(rules, game, owner, city, plot);
        } else {
            super::wonder_site_removed(rules, game, plot);
        }
    }
    let c = game.cities.get(city).unwrap();
    if c.production.is_none()
        && (had_active || previous_head.as_ref() != c.production_bank.queue.first())
    {
        super::advance_queue(rules, game, city);
    }
    let amount = wonder_salvage(invested);
    if amount == 0 {
        return;
    }
    if owner == game.active_player {
        DirectCredit::live(rules, amount)
            .apply(rules, game, city)
            .expect("valid production bank");
        crate::engine::complete_city_production(rules, game, city, trace);
    } else {
        let bank = &mut game.cities.get_mut(city).unwrap().production_bank;
        bank.pending_wonder_salvage = bank.pending_wonder_salvage.saturating_add(amount.into());
    }
}

fn remove_adjacent_canals(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    city: CityId,
    plot: PlotId,
) {
    for neighbor in game.board.neighbors(plot) {
        let tile = game.board.get(neighbor).unwrap();
        if tile.owner == Some(owner)
            && let Some(id) = tile.district
            && game.cities.get(city).unwrap().districts.contains(&id)
            && game.districts.get(id).is_some_and(|d| {
                d.city == city
                    && d.plot == neighbor
                    && !district_completed(d)
                    && crate::canals::is_canal(rules, d.kind)
            })
        {
            crate::lifecycle::remove_district(rules, game, id);
        }
    }
}

/// Release the outgoing front before ownership changes.
pub(crate) fn owner_changed(rules: &Ruleset, game: &mut Game, city: CityId) {
    clear_orders(rules, game, city);
    {
        let c = game.cities.get_mut(city).unwrap();
        c.production_bank = ProductionBank::default();
        let unfinished: Vec<_> = c
            .territory
            .iter()
            .copied()
            .filter(|plot| {
                game.world.wonder_sites.get(plot).is_some_and(|site| {
                    site.city == city && site.status == ConstructionStatus::Placed
                })
            })
            .collect();
        for plot in unfinished {
            super::remove_placed_wonder_marker(game, plot);
        }
    }
}

pub(crate) fn clear_orders(rules: &Ruleset, game: &mut Game, city: CityId) {
    retire_active(rules, game, city);
    if let Some(c) = game.cities.get_mut(city) {
        c.production_bank.queue.clear();
    }
}

pub(crate) fn cancel_damaged_orders(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    matches: impl Fn(&Production) -> bool,
) {
    let Some(c) = game.cities.get_mut(city) else {
        return;
    };
    c.production_bank.queue.retain(|item| !matches(item));
    if c.production.as_ref().is_some_and(&matches) {
        retire_active(rules, game, city);
    }
    game.cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .investments
        .retain(|entry| {
            matches!(
                entry.item,
                Production::Repair(crate::tactics::RepairTarget::District(_))
            ) || !matches(&entry.item)
        });
}

/// A removed or independently restored building no longer owns repair work.
pub(crate) fn discard_building_repair(
    game: &mut Game,
    district: DistrictId,
    building: crate::model::BuildingKind,
) {
    let Some(site) = game.districts.get(district) else {
        return;
    };
    let Some(city) = game.cities.get_mut(site.city) else {
        return;
    };
    let repair = Production::Repair(crate::tactics::RepairTarget::Building { district, building });
    city.production_bank.remove(&repair);
    city.production_bank.queue.retain(|item| item != &repair);
    if city.production.as_ref() == Some(&repair) {
        city.production = None;
    }
}

/// Shared direct-site removal semantics for mutation and ownership preflight.
/// Linked canal reservation callbacks are handled separately by their owner.
pub(crate) fn district_order_removed(
    rules: &Ruleset,
    id: DistrictId,
    district: &District,
    item: &Production,
) -> bool {
    match item {
        Production::District { kind, plot, .. } => district.kind == *kind && *plot == district.plot,
        Production::Repair(target) => target.district() == Some(id),
        Production::Building(key) => rules.buildings.get(*key).is_some_and(|d| {
            crate::civilization::infrastructure::same_district_family(
                rules,
                district.kind,
                d.district,
            )
        }),
        _ => false,
    }
}

/// Remove construction and repair orders whose physical site was destroyed.
pub fn district_removed(rules: &Ruleset, game: &mut Game, id: DistrictId, district: &District) {
    let affected: Vec<_> = game
        .cities
        .get(district.city)
        .into_iter()
        .flat_map(|c| c.production_bank.investments.iter())
        .filter_map(|entry| match &entry.item {
            Production::Wonder {
                layout: crate::model::WonderLayout::Canal(plan),
                ..
            } if plan.districts.iter().any(|d| d.plot == district.plot) => {
                Some((entry.item.clone(), plan.clone()))
            }
            _ => None,
        })
        .collect();
    for (item, plan) in &affected {
        crate::canals::release_plan(game, district.city, plan);
        if let Production::Wonder { plot, .. } = item {
            crate::production::wonder_site_removed(rules, game, *plot);
        }
    }
    let another_dam = district.kind == DistrictKind::Dam
        && game
            .districts
            .iter()
            .any(|(_, d)| d.city == district.city && d.kind == DistrictKind::Dam);
    let Some(c) = game.cities.get_mut(district.city) else {
        return;
    };
    let matches_site = |item: &Production| {
        affected.iter().any(|(target, _)| target == item)
            || (!(another_dam && matches!(item, Production::Building(_)))
                && district_order_removed(rules, id, district, item))
    };
    c.production_bank
        .investments
        .retain(|entry| !matches_site(&entry.item));
    c.production_bank.queue.retain(|item| !matches_site(item));
    if c.production.as_ref().is_some_and(matches_site) {
        c.production = None;
    }
}

/// Sabotage affects only the selected commitment, not banked alternatives.
pub fn sabotage(game: &mut Game, city: CityId) {
    if let Some(c) = game.cities.get_mut(city)
        && let Some(item) = c.production.as_ref()
        && let Some(entry) = c.production_bank.investment_mut(item)
    {
        entry.invested = ProductionWork::ZERO;
        entry.completion_overflow = None;
    }
}

/// Production checks the active unit at the point when work arrives.
fn update_unit_progress(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    base: ProductionWork,
) -> Result<Option<i32>, String> {
    let c = game.cities.get(city).ok_or("unknown production city")?;
    let Some(previous @ Production::Unit(order)) = c.production.as_ref() else {
        return Ok(None);
    };
    if crate::query::construction::check_active_unit_training(rules, game, city, previous).is_ok() {
        return Ok(None);
    }
    let player = game
        .players
        .get(c.owner)
        .ok_or("unknown production owner")?;
    let account = c
        .production_bank
        .investment(previous)
        .ok_or("selected production has no investment")?;
    let old_work = account.invested;
    let Some(next) = migration_target(rules, player, order.kind) else {
        retire_active(rules, game, city);
        game.cities.get_mut(city).unwrap().production_bank.overflow = ProductionWork::ZERO;
        super::advance_queue(rules, game, city);
        return Ok(Some(0));
    };
    let kind = next;
    let next_order = UnitOrder::new(kind.clone(), order.formation);
    let single = Production::Unit(UnitOrder::new(kind, UnitFormation::Single));
    if crate::query::construction::selection_payment(rules, game, city, &single, true, None)
        .is_err()
    {
        game.cities.get_mut(city).unwrap().production_bank.overflow = ProductionWork::ZERO;
        return Ok(Some(0));
    }

    let previous = previous.clone();
    let total_base = base.saturating_add(c.production_bank.overflow);
    let target = Production::Unit(next_order.clone());
    retire_active(rules, game, city);
    super::advance_queue(rules, game, city);
    // Push the replacement ahead of the newly active front without releasing its reservation.
    let c = game.cities.get_mut(city).unwrap();
    if let Some(intervening) = super::take_active_entry(c) {
        c.production_bank.queue.insert(0, intervening);
    }
    c.production_bank
        .queue
        .insert(0, super::QueuedProduction::Order(target.clone()));
    super::advance_queue(rules, game, city);

    let credited = successor_work(rules, game, city, &next_order, total_base);
    let transferred = old_work.saturating_add(credited);
    let bank = &mut game.cities.get_mut(city).unwrap().production_bank;
    bank.overflow = ProductionWork::ZERO;
    let entry = bank
        .investment_mut(&previous)
        .expect("checked source production investment");
    entry.invested = old_work.saturating_sub(transferred);
    entry.completion_overflow = None;
    if let Some(entry) = bank.investment_mut(&target) {
        entry.invested = transferred;
        entry.completion_overflow = None;
    } else {
        bank.investments.push(ProductionInvestment {
            item: target.clone(),
            invested: transferred,
            completion_overflow: None,
            upfront_resources: Default::default(),
            pending_unit_carbon_payer: None,
            started_turn: game.turn,
        });
    }
    if transferred > ProductionWork::ZERO {
        record_historical_unit_carbon(game, city, &target);
        debit_front_work(rules, game, city, &target);
    }
    Ok(Some(credited.hundredths()))
}

fn successor_work(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    order: &UnitOrder,
    base: ProductionWork,
) -> ProductionWork {
    {
        return WorkRate(
            crate::production_rules::adapter::unit_order_stock_factor(rules, game, city, order)
                .unwrap_or(0),
        )
        .apply(base);
    }
}

/// Try the deepest consecutively researched owner-resolved successor. Trainability
/// and full rank admission are checked only after selecting the destination.
fn migration_target(rules: &Ruleset, player: &Player, source: UnitKind) -> Option<UnitKind> {
    let mut current = rules.units.get(source)?;
    let mut visited = BTreeSet::new();
    let mut candidate = None;
    while let Some(base) = current.upgrades_to {
        let next = replacement_for(rules, player, ContentKind::Unit, base);
        if next == source || !visited.insert(next) {
            return None;
        }
        let available = crate::unit_economy::availability(rules, player, next)?;
        if !available.unlocked {
            break;
        }
        candidate = Some(next);
        current = &rules.units[next];
    }
    candidate
}

pub fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    super::validate_wonder_sites(rules, game)?;
    let speed = crate::environment::speed_percent(game);
    for (city, c) in game.cities.iter() {
        c.production_bank.validate()?;
        super::validate_queue(rules, game, city, c)?;
        if c.production.as_ref().is_some_and(|item| {
            !continuous(rules, item) && c.production_bank.investment(item).is_none()
        }) {
            return Err("selected production has no canonical investment".into());
        }
        for entry in &c.production_bank.investments {
            if crate::fortifications::recovery(rules, &entry.item)
                && (entry.invested != ProductionWork::ZERO
                    || entry.completion_overflow.is_some()
                    || !entry.upfront_resources.is_empty())
            {
                return Err(
                    "repair outer defenses does not store production progress or payments".into(),
                );
            }
            if entry.started_turn > game.turn {
                return Err("production investment starts in the future".into());
            }
            if entry.pending_unit_carbon_payer.is_some_and(|payer| {
                !game
                    .players
                    .get(payer)
                    .is_some_and(|p| p.kind == crate::model::PlayerKind::Major)
            }) {
                return Err("invalid production fuel receipt payer".into());
            }
            let known = match &entry.item {
                Production::Unit(k) => rules.units.get(k.kind).is_some_and(|d| {
                    k.formation == crate::model::UnitFormation::Single
                        || crate::formation_production::eligible(d)
                }),
                Production::Building(k) => rules.buildings.contains_key(*k),
                Production::Wonder { kind, plot, layout } => {
                    game.world.wonder_sites.get(plot).is_some_and(|site| {
                        site.city == city
                            && site.kind == *kind
                            && site.layout == *layout
                            && site.status == ConstructionStatus::Placed
                    })
                }
                Production::Project(k) => rules.projects.contains_key(*k),
                Production::Repair(crate::tactics::RepairTarget::Wonder(plot)) => {
                    crate::production::pillaged_wonder_at(game, city, *plot).is_some()
                }
                Production::Repair(target) => target
                    .district()
                    .and_then(|id| game.districts.get(id))
                    .is_some_and(|d| d.city == city),
                Production::District { kind, plot, .. } => placed_district(game, city, kind, *plot)
                    .is_some_and(|id| {
                        c.districts.contains(&id)
                            && game.districts.get(id).unwrap().construction_cost >= 0
                    }),
            };
            if !known
                || entry
                    .upfront_resources
                    .keys()
                    .any(|key| !rules.resources.contains_key(*key))
            {
                return Err(
                    "production investment references unknown content or construction".into(),
                );
            }
            if let Production::Project(key) = &entry.item {
                let receipt = &entry.upfront_resources;
                let valid_receipt = receipt.is_empty()
                    || rules.projects[*key]
                        .start_resource
                        .as_ref()
                        .is_some_and(|payment| {
                            let amount =
                                crate::unit_economy::scale_resource_cost(payment.amount, speed);
                            // Historical commitments made before scaling paid the Standard cost.
                            receipt.len() == 1
                                && receipt
                                    .get(&payment.resource)
                                    .is_some_and(|paid| *paid == amount || *paid == payment.amount)
                        });
                if !valid_receipt {
                    return Err("invalid project strategic acquisition receipt".into());
                }
            }
            if continuous(rules, &entry.item) {
                return Err("continuous process cannot bank completion progress".into());
            }
        }
        for id in &c.districts {
            let Some(d) = game.districts.get(*id) else {
                continue;
            };
            if !district_completed(d) {
                let target = Production::District {
                    kind: d.kind.clone(),
                    plot: d.plot,
                    layout: d.layout.clone(),
                };
                if c.production_bank.investment(&target).is_none()
                    && !c.production_bank.investments.iter().any(|entry| matches!(&entry.item, Production::Wonder{layout:crate::model::WonderLayout::Canal(plan),..} if plan.districts.iter().any(|side| side.plot==d.plot)))
                    || d.pillaged
                    || !d.buildings.is_empty()
                {
                    return Err("unfinished district has inconsistent production state".into());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PolicyKind, ProjectKind};
    use crate::{
        ids::{PlayerId, PlotId},
        model::City,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn recurring_preflight_is_limited_to_the_checked_city_and_order() {
        let mut rules = Ruleset::stock();
        let project = rules
            .projects
            .get_mut(ProjectKind::CampusResearchGrants)
            .unwrap();
        project.district = None;
        project.requirements = Default::default();
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                ..Default::default()
            },
        )
        .unwrap();
        let city = game.cities.insert(City {
            owner: PlayerId(0),
            ..Default::default()
        });
        let original = Production::Project(ProjectKind::CampusResearchGrants);
        select(&rules, &mut game, city, original.clone()).unwrap();
        let eligibility = RecurringEligibility::check(&rules, &game, city).unwrap();
        assert!(eligibility.checked(city, &original));
        assert!(!eligibility.checked(CityId(city.0 + 1), &original));
        let work = BuildProduction::from_hundredths(300);
        let mut live = game.clone();
        let unsettled = add_recurring(
            &rules,
            &mut live,
            city,
            work,
            RecurringEligibility::default(),
        );
        let checked = add_recurring(&rules, &mut game, city, work, eligibility);
        assert_eq!(checked, unsettled);
        assert!(progress(&game, city) > 0);
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&live).unwrap()
        );

        let eligibility = RecurringEligibility::check(&rules, &game, city).unwrap();
        let new_order = Production::Project(ProjectKind::TheaterSquareFestival);
        let c = game.cities.get_mut(city).unwrap();
        c.production = Some(new_order);
        // An order which loses its Theater Square remains blocked at credit.
        add_recurring(&rules, &mut game, city, work, eligibility).unwrap();
        assert_eq!(progress(&game, city), 0);
        assert!(game.cities.get(city).unwrap().production_bank.overflow > ProductionWork::ZERO);
    }

    #[test]
    fn ilkum_credit_is_short_of_twenty_six_and_keeps_native_work_across_saves() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                ..Default::default()
            },
        )
        .unwrap();
        let actor = PlayerId(0);
        let player = game.players.get_mut(actor).unwrap();
        player.civics.insert(CivicId::Craftsmanship);
        player.policies.insert(PolicyKind::Ilkum);
        let city = game.cities.insert(City {
            owner: actor,
            ..Default::default()
        });
        let item = Production::Unit(UnitKind::Builder.into());
        let cost = crate::query::production_cost_in_city(&rules, &game, city, &item).unwrap();
        let c = game.cities.get_mut(city).unwrap();
        c.production = Some(item.clone());
        c.production_bank.investments.push(ProductionInvestment {
            item: item.clone(),
            invested: (cost - 2_600).into(),
            completion_overflow: None,
            upfront_resources: Default::default(),
            pending_unit_carbon_payer: None,
            started_turn: 0,
        });

        for direct in [true, false] {
            let mut game = game.clone();
            if direct {
                assert_eq!(
                    DirectCredit::quote(&rules, &game, city, 2_000).apply(&rules, &mut game, city),
                    Ok(2_593)
                );
            } else {
                assert_eq!(
                    add_recurring(
                        &rules,
                        &mut game,
                        city,
                        BuildProduction::from_hundredths(2_000),
                        RecurringEligibility::default(),
                    ),
                    Ok(2_593)
                );
            }
            let bank = &game.cities.get(city).unwrap().production_bank;
            let saved = serde_json::to_string(bank).unwrap();
            let mut restored: ProductionBank = serde_json::from_str(&saved).unwrap();
            let invested = restored.exact_investment(&item);
            assert_eq!(
                invested.raw_q8(),
                i64::from(cost - 2_600) * 256 / 100 + 6_640
            );
            assert!(restored.complete(&item, cost).is_err());
            let mut trace = Vec::new();
            crate::engine::complete_city_production(&rules, &mut game, city, &mut trace);
            assert_eq!(
                game.cities.get(city).unwrap().production.as_ref(),
                Some(&item)
            );
        }
    }

    #[test]
    fn direct_project_credit_converts_carry_and_caps_the_converted_work_at_price() {
        let mut rules = Ruleset::stock();
        let project = rules
            .projects
            .get_mut(ProjectKind::CampusResearchGrants)
            .unwrap();
        project.district = None;
        project.requirements = Default::default();
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                ..Default::default()
            },
        )
        .unwrap();
        let actor = PlayerId(0);
        let city = game.cities.insert(City {
            owner: actor,
            ..Default::default()
        });
        let item = Production::Project(ProjectKind::CampusResearchGrants);
        let c = game.cities.get_mut(city).unwrap();
        c.production = Some(item.clone());
        c.production_bank.overflow = 1_000.into();
        c.production_bank.investments.push(ProductionInvestment {
            item: item.clone(),
            invested: ProductionWork::ZERO,
            completion_overflow: None,
            upfront_resources: Default::default(),
            pending_unit_carbon_payer: None,
            started_turn: 0,
        });
        let cost = crate::query::production_cost_in_city(&rules, &game, city, &item).unwrap();
        DirectCredit::live(&rules, cost - 200)
            .apply(&rules, &mut game, city)
            .unwrap();
        let c = game.cities.get(city).unwrap();
        let cost_q8 = i64::from(cost) * 256 / 100;
        let converted = ProductionWork::from_raw_q8(cost_q8 * 38 / 256).hundredths();
        assert_eq!(
            district_projects::stored_yields(&c.production_bank).science,
            converted
        );
        assert_eq!(c.production_bank.exact_investment(&item), cost + 800);

        finish(&rules, &mut game, city, &item, cost).unwrap();
        let c = game.cities.get(city).unwrap();
        assert!(c.production.is_none());
        assert_eq!(c.production_bank.overflow, 0);
        assert_eq!(
            district_projects::stored_yields(&c.production_bank).science,
            converted
        );
        district_projects::reset_conversion(&mut game, city);
        assert_eq!(
            district_projects::stored_yields(&game.cities.get(city).unwrap().production_bank)
                .science,
            0,
        );
    }

    #[test]
    fn outer_repair_uses_separate_q8_layers_and_awards_carry_from_unmodified_production() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                ..Default::default()
            },
        )
        .unwrap();
        let actor = PlayerId(0);
        let player = game.players.get_mut(actor).unwrap();
        player.government = Some(crate::model::GovernmentKind::SyntheticTechnocracy);
        player.technologies.insert(TechnologyId::Steel);
        player.technologies.insert(TechnologyId::FutureTech);
        let plot = PlotId(0);
        let city = game.cities.insert(City {
            owner: actor,
            plot,
            outer_defense: crate::fortifications::OuterDefense {
                damage: 35,
                ..Default::default()
            },
            ..Default::default()
        });
        let center = game.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..Default::default()
        });
        let c = game.cities.get_mut(city).unwrap();
        c.districts.push(center);
        c.territory.insert(plot);
        game.players.get_mut(actor).unwrap().cities.push(city);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.city = Some(city);
        tile.district = Some(center);

        let item = Production::Project(ProjectKind::RepairOuterDefenses);
        select(&rules, &mut game, city, item.clone()).unwrap();
        game.cities.get_mut(city).unwrap().production_bank.overflow = 100.into();

        assert_eq!(
            crate::query::production_yield(&rules, &game, city, 225),
            305
        );
        assert_eq!(
            add_recurring(
                &rules,
                &mut game,
                city,
                BuildProduction {
                    category: ProductionWork::from_stock_source(125),
                    generic: ProductionWork::from_stock_source(100),
                },
                RecurringEligibility::default(),
            ),
            Ok(305)
        );
        let c = game.cities.get(city).unwrap();
        assert_eq!(c.outer_defense.damage, 5);
        assert_eq!(c.production.as_ref(), Some(&item));
        assert_eq!(c.production_bank.overflow.hundredths(), 0);
        assert_eq!(c.production_bank.invested(&item), 0);

        // A pre-update cost of 2 and raw Production of 2.25 leave only
        // 0.10 to carry when generic Production is 2.10.
        let c = game.cities.get_mut(city).unwrap();
        c.outer_defense.damage = 29;
        c.production_bank.overflow = 100.into();
        assert_eq!(
            add_recurring(
                &rules,
                &mut game,
                city,
                BuildProduction {
                    category: ProductionWork::from_stock_source(225),
                    generic: ProductionWork::from_raw_q8(538),
                },
                RecurringEligibility::default(),
            ),
            Ok(441)
        );
        let c = game.cities.get(city).unwrap();
        assert_eq!(c.outer_defense.damage, 0);
        assert_eq!(c.production, None);
        assert_eq!(c.completed_projects[&ProjectKind::RepairOuterDefenses], 1);
        assert_eq!(c.production_bank.overflow.raw_q8(), 26);
    }
}
