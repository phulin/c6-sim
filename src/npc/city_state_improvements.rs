//! Stock City-State Builder requests issued by a city's improvement planner.

mod economy;
mod food_curve;

use self::food_curve::{FoodCurve, FoodGrowth};
use super::opening_combat::city_state_build_combat;
use crate::{
    action_space::Availability,
    city_economy,
    content::STOCK_RULESET_ID,
    engine::{Command, workers},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, Feature, Game, ImprovementKind, PlayerKind, Production, Terrain, Unit},
    player_view::PlayerView,
    policy::npc::production::{
        opening_delay, opening_rate, opening_score, opening_unit_rating, opening_value,
    },
    production::{self, ProductionWork, WorkRate},
    query::{
        self,
        construction::player::{ConstructionCategory, ConstructionMethod},
    },
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const BUILDER: &str = "builder";
const Q8: i64 = 256;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CityImprovements {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    cities: BTreeMap<CityId, CityPlanner>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    savings: BTreeMap<PlayerId, economy::Savings>,
}

impl CityImprovements {
    pub(crate) fn is_empty(&self) -> bool {
        self.cities.is_empty() && self.savings.is_empty()
    }

    fn prune(&mut self, city: CityId) {
        if self.cities.get(&city).is_some_and(|state| {
            state.rated_order.is_none() && state.improvement.is_none() && state.food_curve.is_none()
        }) {
            self.cities.remove(&city);
        }
    }

    pub(crate) fn valid(&self, game: &Game) -> bool {
        if self.savings.iter().any(|(&owner, savings)| {
            game.ruleset_id != STOCK_RULESET_ID
                || !game
                    .players
                    .get(owner)
                    .is_some_and(|player| player.kind == PlayerKind::CityState)
                || !savings.valid()
        }) {
            return false;
        }
        self.cities.iter().all(|(&id, planner)| {
            let Some(city) = game.cities.get(id) else {
                return false;
            };
            game.ruleset_id == STOCK_RULESET_ID
                && game
                    .players
                    .get(city.owner)
                    .is_some_and(|owner| owner.kind == PlayerKind::CityState)
                && planner.rated_order.as_ref().is_none_or(|rating| {
                    rating.owner == city.owner && city.production.as_ref() == Some(&rating.item)
                })
                && planner.food_curve.as_ref().is_none_or(FoodCurve::valid)
                && planner.improvement.as_ref().is_none_or(|plan| {
                    plan.owner == city.owner
                        && game.board.get(plan.plot).is_some()
                        && match plan.builder {
                            BuilderContract::Requested(request)
                            | BuilderContract::Training(request) => {
                                request.submitted_turn <= game.turn
                                    && request.value_q8 > 0
                                    && request.unmatched_waits <= 8
                            }
                            BuilderContract::Assigned(_) => true,
                        }
                })
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct CityPlanner {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rated_order: Option<RatedOrder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    improvement: Option<ImprovementPlan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    food_curve: Option<FoodCurve>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct RatedOrder {
    owner: PlayerId,
    item: Production,
    value_q8: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ImprovementPlan {
    owner: PlayerId,
    plot: PlotId,
    improvement: ImprovementKind,
    builder: BuilderContract,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum BuilderContract {
    Requested(BuilderRequest),
    Training(BuilderRequest),
    Assigned(UnitId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct BuilderRequest {
    submitted_turn: u32,
    value_q8: i64,
    #[serde(default)]
    unmatched_waits: u8,
    #[serde(
        default,
        rename = "regular_purchase_context",
        skip_serializing_if = "std::ops::Not::not"
    )]
    legacy_peaceful_context: bool,
}

impl BuilderRequest {
    fn new(turn: u32, value_q8: i64) -> Option<Self> {
        let value_q8 = value_q8 / Q8 * Q8;
        (value_q8 > 0).then_some(Self {
            submitted_turn: turn,
            value_q8,
            unmatched_waits: 0,
            legacy_peaceful_context: false,
        })
    }

    fn can_override(self, city: &City, turn: u32, rated_order: Option<&RatedOrder>) -> bool {
        turn <= city.founded_turn.saturating_add(1)
            && rated_order.is_some_and(|rating| {
                rating.owner == city.owner
                    && city.production.as_ref() == Some(&rating.item)
                    && !is_builder(&rating.item)
                    && self.value_q8 > rating.value_q8
            })
    }

    fn prioritizes(self, turn: u32, best_unit_q8: i64, best_project_q8: i64) -> bool {
        turn > self.submitted_turn
            && self.value_q8 >= best_unit_q8.saturating_sub(Q8)
            && self.value_q8 >= best_project_q8
    }

    fn record_training(&mut self, trained_value_q8: i64) {
        self.value_q8 = self.value_q8.max(trained_value_q8);
    }

    fn tick_unmatched_wait(&mut self) -> bool {
        let old = self.unmatched_waits;
        self.unmatched_waits = old.saturating_add(1);
        old < 8
    }
}

pub(crate) fn is_builder(item: &Production) -> bool {
    matches!(item, Production::Unit(unit) if unit.as_str() == BUILDER)
}

fn stock_city_states(rules: &Ruleset, game: &Game, owner: PlayerId) -> bool {
    rules.id == STOCK_RULESET_ID
        && game.world.start_era.is_ancient()
        && game
            .world
            .difficulty
            .is_some_and(|difficulty| difficulty.level == crate::setup::GameDifficulty::Prince)
        && game
            .players
            .get(owner)
            .is_some_and(|player| player.alive && player.kind == PlayerKind::CityState)
}

/// The rating must use the same pre-selection facts as the opening chooser.
pub(crate) fn selected_order_rating(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> Option<i64> {
    if !stock_city_states(rules, game, game.active_player) {
        return None;
    }
    let forecast = PlayerView::new(rules, game)
        .ok()?
        .npc_opening_production_choices()?;
    let (_, cost) = forecast.choices.iter().find(|(command, _)| {
        matches!(command, Command::SetProduction { city: id, production }
            if *id == city && production == item)
    })?;
    let rate = opening_rate(forecast.tile_production_q8, forecast.happiness_percent);
    let delay = opening_delay(*cost, rate)?;
    opening_score(
        item,
        delay,
        forecast.speed_percent,
        opening_unit_rating(item, forecast.known_warriors),
    )
}

pub(crate) fn remember_selected_order(game: &mut Game, city: CityId, value_q8: i64) {
    let Some(state) = game.cities.get(city) else {
        return;
    };
    let Some(item) = state.production.clone() else {
        return;
    };
    game.systems
        .npc
        .city_state_improvements
        .cities
        .entry(city)
        .or_default()
        .rated_order = Some(RatedOrder {
        owner: state.owner,
        item,
        value_q8,
    });
}

pub(crate) fn retire_order(game: &mut Game, city: CityId) {
    let plans = &mut game.systems.npc.city_state_improvements;
    if let Some(state) = plans.cities.get_mut(&city) {
        state.rated_order = None;
        plans.prune(city);
    }
}

pub(crate) fn remove_city(game: &mut Game, city: CityId) {
    game.systems.npc.city_state_threats.remove(city);
    game.systems
        .npc
        .city_state_improvements
        .cities
        .remove(&city);
}

fn plot_is_available(
    rules: &Ruleset,
    game: &Game,
    city_id: CityId,
    city: &City,
    plot: PlotId,
    kind: &ImprovementKind,
) -> bool {
    city.territory.contains(&plot)
        && !game
            .systems
            .npc
            .city_state_improvements
            .cities
            .iter()
            .any(|(&id, planner)| {
                id != city_id
                    && planner
                        .improvement
                        .as_ref()
                        .is_some_and(|plan| plan.plot == plot)
            })
        && rules
            .improvements
            .get(kind.as_str())
            .is_some_and(|definition| {
                workers::assess_improvement_site(rules, game, city.owner, plot, kind, definition)
                    .is_ok()
            })
}

fn free_builder(game: &Game, owner: PlayerId, id: UnitId) -> Option<&Unit> {
    let unit = game.units.get(id)?;
    (unit.owner == owner && unit.kind.as_str() == BUILDER && unit.hp > 0 && unit.charges > 0)
        .then_some(unit)
}

fn matching_builder(rules: &Ruleset, game: &Game, owner: PlayerId, plot: PlotId) -> Option<UnitId> {
    let player = game.players.get(owner)?;
    let view = PlayerView::new(rules, game).ok()?;
    player
        .units
        .iter()
        .copied()
        .filter_map(|id| {
            let unit = free_builder(game, owner, id).filter(|unit| unit.needs_orders())?;
            if unit.charges
                < if feature_to_clear(game, plot).is_some() {
                    2
                } else {
                    1
                }
                || assigned_builder(game, id)
            {
                return None;
            }
            let distance = if unit.plot == plot {
                0
            } else {
                view.plan_move_to(id, plot)?.len()
            };
            Some((distance, id))
        })
        .min()
        .map(|(_, id)| id)
}

pub(crate) fn assigned_builder(game: &Game, unit: UnitId) -> bool {
    game.systems
        .npc
        .city_state_improvements
        .cities
        .values()
        .any(|state| {
            state.improvement.as_ref().is_some_and(|plan| {
                plan.builder == BuilderContract::Assigned(unit)
                    && free_builder(game, plan.owner, unit).is_some()
            })
        })
}

fn feature_to_clear(game: &Game, plot: PlotId) -> Option<Feature> {
    game.board
        .get(plot)?
        .feature
        .filter(|&feature| feature == Feature::Woods)
}

fn clear_plan(game: &mut Game, city: CityId) {
    let plans = &mut game.systems.npc.city_state_improvements;
    if let Some(state) = plans.cities.get_mut(&city) {
        state.improvement = None;
        plans.prune(city);
    }
}

pub(crate) fn constructed_improvement(game: &mut Game, owner: PlayerId, plot: PlotId, kind: &str) {
    let city = game
        .systems
        .npc
        .city_state_improvements
        .cities
        .iter()
        .find_map(|(&city, state)| {
            state
                .improvement
                .as_ref()
                .filter(|plan| plan.owner == owner && plan.plot == plot && plan.improvement == kind)
                .map(|_| city)
        });
    if let Some(city) = city {
        clear_plan(game, city);
    }
}

fn score_plot(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
    charge_cost_q8: i64,
    housing_value_q8: Option<i64>,
) -> Option<i64> {
    let state = game.cities.get(city)?;
    let tile = game.board.get(plot)?;
    let farm = rules.improvements.get("farm")?;
    // Later valuations cover flat, resource-free Farm sites without a feature to clear.
    if tile.hills
        || !matches!(tile.terrain, Terrain::Grassland | Terrain::Plains)
        || workers::revealed_resource(rules, game, state.owner, tile).is_some()
        || !matches!(tile.feature, None | Some(Feature::Woods))
        || housing_value_q8.is_some() && tile.feature.is_some()
    {
        return None;
    }
    let speed = crate::environment::speed_percent(game);
    let weighted = |yields: crate::yields::Yields| {
        (i64::from(yields.food) + i64::from(yields.production)) * Q8 / 100
            + i64::from(yields.gold) * Q8 / 200
    };
    let gross = opening_value(
        0,
        u32::try_from(Q8 * 3 + weighted(farm.yields)).ok()?,
        speed,
    );
    let mut value = gross + housing_value_q8.unwrap_or_default() - charge_cost_q8;
    if let Some(feature) = feature_to_clear(game, plot) {
        if !crate::congress::feature_clear_allowed(game, feature) {
            return None;
        }
        let clears_appeal = game.board.neighbors(plot).iter().any(|&neighbor| {
            game.board
                .get(neighbor)
                .and_then(|tile| tile.district)
                .and_then(|district| game.districts.get(district))
                .and_then(|district| rules.districts.get(district.kind.as_str()))
                .is_some_and(|district| district.housing > 0)
        });
        if clears_appeal {
            return None;
        }
        let mut cleared = tile.clone();
        cleared.feature = None;
        let feature_yields =
            query::terrain_feature_yields(tile) - query::terrain_feature_yields(&cleared);
        let loss = opening_value(0, u32::try_from(weighted(feature_yields)).ok()?, speed);
        let harvest = workers::forecast_feature_harvest(rules, game, state.owner, city, plot)?;
        value += weighted(harvest) - charge_cost_q8 - loss;
    }
    Some(value)
}

fn pick_improvement(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    state: &City,
    housing_value_q8: Option<i64>,
) -> Option<(PlotId, ImprovementKind, i64)> {
    let builder = Production::Unit(BUILDER.into());
    let cost = query::production_cost_in_city(rules, game, city, &builder)?;
    let mut charges = rules.units.get(BUILDER)?.charges;
    if housing_value_q8.is_some() {
        let player = game.players.get(state.owner)?;
        if player.civics.contains("feudalism") || player.technologies.contains("replaceable_parts")
        {
            return None;
        }
        charges = charges
            .saturating_add(crate::ordinary_content::builder_charges(
                rules,
                game,
                state.owner,
            ))
            .saturating_add(crate::ordinary_content::trained_builder_charges(
                rules,
                game,
                state.owner,
            ))
            .max(1);
    }
    let charge_cost_q8 = i64::from(cost / 100).checked_div(i64::from(charges))? * Q8;
    let farm = game.improvement_kind_for_key("farm");
    let mut best = None;
    for plot in city_economy::stock_city_plots(&game.board, state.plot) {
        if !plot_is_available(rules, game, city, state, plot, &farm) {
            continue;
        }
        if let Some(value) = score_plot(rules, game, city, plot, charge_cost_q8, housing_value_q8)
            && best.is_none_or(|(_, prior)| value > prior)
        {
            best = Some((plot, value));
        }
    }
    best.map(|(plot, value)| (plot, farm, value))
}

fn opening_check(turn: u32, city: &City) -> bool {
    city.founder == city.owner && turn == city.founded_turn.saturating_add(1)
}

/// The first full activation uses the empty Housing curve seeded at founding.
/// Its improvement request participates in the next activation.
pub(crate) fn finish_opening_activation(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    if !stock_city_states(rules, game, owner) {
        return;
    }
    let cities = game.players.get(owner).unwrap().cities.clone();
    for city in cities {
        if game
            .cities
            .get(city)
            .is_some_and(|state| state.owner == owner && opening_check(game.turn, state))
        {
            plan_improvement(rules, game, owner, city, None);
        }
    }
}

fn plan_improvement(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    city: CityId,
    food_growth: Option<&FoodGrowth>,
) {
    let Some(state) = game.cities.get(city).filter(|state| state.owner == owner) else {
        return;
    };
    let prev = game.systems.npc.city_state_improvements.cities.get(&city);
    if prev.is_some_and(|plan| plan.improvement.is_some()) {
        return;
    }
    let housing_value_q8 = match food_growth {
        Some(food) => {
            let Some(curve) = prev.and_then(|plan| plan.food_curve.as_ref()) else {
                return;
            };
            Some(curve.farm_housing_value(food))
        }
        None => None,
    };
    let Some((plot, improvement, value)) =
        pick_improvement(rules, game, city, state, housing_value_q8)
    else {
        return;
    };
    let Some(request) = BuilderRequest::new(game.turn, value) else {
        return;
    };
    let builder = matching_builder(rules, game, owner, plot).map_or(
        BuilderContract::Requested(request),
        BuilderContract::Assigned,
    );
    if food_growth.is_none()
        && matches!(builder, BuilderContract::Requested(_))
        && !defensive_builds_only(rules, game, city)
        && request.can_override(
            state,
            game.turn,
            prev.and_then(|plan| plan.rated_order.as_ref()),
        )
    {
        production::retire_active(rules, game, city);
        game.cities
            .get_mut(city)
            .unwrap()
            .production_bank
            .queue
            .clear();
    }
    game.systems
        .npc
        .city_state_improvements
        .cities
        .entry(city)
        .or_default()
        .improvement = Some(ImprovementPlan {
        owner,
        plot,
        improvement,
        builder,
    });
}

#[derive(Default)]
pub(crate) struct ImprovementActivation {
    pub(crate) pending_requests: Vec<CityId>,
    unplanned_cities: Vec<CityId>,
    cities: Vec<CityId>,
}

impl ImprovementActivation {
    pub(crate) fn check_for_improvements(self, rules: &Ruleset, game: &mut Game, owner: PlayerId) {
        for city in self.cities {
            let Some(state) = game.cities.get(city).filter(|state| state.owner == owner) else {
                continue;
            };
            let food = FoodGrowth::read(rules, game, city, state);
            if self.unplanned_cities.contains(&city) {
                plan_improvement(rules, game, owner, city, Some(&food));
            }
            game.systems
                .npc
                .city_state_improvements
                .cities
                .entry(city)
                .or_default()
                .food_curve = Some(food.project());
        }
    }
}

/// Visit each existing improvement plan once, before the Economic AI considers
/// its pending Builder contracts. A selected Builder is an in-progress request.
pub(crate) fn begin_activation(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
) -> ImprovementActivation {
    let mut activation = ImprovementActivation::default();
    if !stock_city_states(rules, game, owner) {
        return activation;
    }
    settle_savings(game, owner);
    activation.cities = game.players.get(owner).unwrap().cities.clone();
    let mut requests = Vec::new();
    for &city in &activation.cities {
        // The existing contract observes the last CityBuild result, with live City Center HP.
        if retire_defensive_builder(rules, game, city) {
            production::advance_queue(rules, game, city);
            continue;
        }
        let Some(state) = game.cities.get(city) else {
            continue;
        };
        let Some(plan) = game
            .systems
            .npc
            .city_state_improvements
            .cities
            .get(&city)
            .and_then(|state| state.improvement.as_ref())
        else {
            // A live plan blocks this check even if it retires later this activation.
            if !opening_check(game.turn, state) {
                activation.unplanned_cities.push(city);
            }
            continue;
        };
        let builder_is_selected = state.production.as_ref().is_some_and(is_builder);
        if !plot_is_available(rules, game, city, state, plan.plot, &plan.improvement) {
            if matches!(plan.builder, BuilderContract::Training(_)) && builder_is_selected {
                production::retire_active(rules, game, city);
                production::advance_queue(rules, game, city);
            }
            clear_plan(game, city);
            continue;
        }
        let updated = match plan.builder {
            BuilderContract::Training(request) if builder_is_selected => {
                BuilderContract::Training(request)
            }
            BuilderContract::Training(mut request) | BuilderContract::Requested(mut request) => {
                if let Some(builder) = matching_builder(rules, game, owner, plan.plot) {
                    BuilderContract::Assigned(builder)
                } else if request.tick_unmatched_wait() {
                    if matches!(plan.builder, BuilderContract::Requested(_)) {
                        requests.push((std::cmp::Reverse(request.value_q8), city));
                        BuilderContract::Requested(request)
                    } else {
                        BuilderContract::Training(request)
                    }
                } else {
                    clear_plan(game, city);
                    continue;
                }
            }
            BuilderContract::Assigned(unit) => {
                if free_builder(game, owner, unit).is_none() {
                    clear_plan(game, city);
                    continue;
                }
                BuilderContract::Assigned(unit)
            }
        };
        game.systems
            .npc
            .city_state_improvements
            .cities
            .get_mut(&city)
            .unwrap()
            .improvement
            .as_mut()
            .unwrap()
            .builder = updated;
    }
    requests.sort_by_key(|&(priority, _)| priority);
    activation.pending_requests = requests.into_iter().map(|(_, city)| city).collect();
    activation
}

pub(crate) fn purchase_order(game: &Game, city: CityId) -> Option<Command> {
    let request = pending_request(game, city)?;
    (game.turn > request.submitted_turn).then(|| Command::Purchase {
        city,
        item: Production::Unit(BUILDER.into()),
        currency: crate::engine::Currency::Gold,
    })
}

fn settle_savings(game: &mut Game, owner: PlayerId) {
    let bank_q8 = game.players.get(owner).unwrap().gold.raw_stock_q8();
    let mut savings = game
        .systems
        .npc
        .city_state_improvements
        .savings
        .get(&owner)
        .copied()
        .unwrap_or_default();
    if bank_q8 == 0 && savings == economy::Savings::default() {
        return;
    }
    let people_available = crate::culture::Class::ALL
        .into_iter()
        .any(|class| crate::culture::candidate(game, class).is_some());
    savings.refresh(bank_q8, people_available);
    game.systems
        .npc
        .city_state_improvements
        .savings
        .insert(owner, savings);
}

pub(crate) enum BuilderFunding {
    Purchase { threatened: bool },
    Insufficient,
    Unsupported,
}

pub(crate) fn builder_funding(
    game: &Game,
    owner: PlayerId,
    city: CityId,
    price_cents: i32,
) -> BuilderFunding {
    let Some(request) = pending_request(game, city) else {
        return BuilderFunding::Unsupported;
    };
    if !game.cities.get(city).is_some_and(|state| {
        state.owner == owner && state.founded_turn == 1 && game.turn > request.submitted_turn
    }) {
        return BuilderFunding::Unsupported;
    }
    let Some(threatened) = game
        .systems
        .npc
        .city_state_threats
        .published(city)
        .or_else(|| request.legacy_peaceful_context.then_some(false))
    else {
        return BuilderFunding::Unsupported;
    };
    let price_q8 = crate::model::stock_q8_from_cents(i64::from(price_cents));
    if game
        .systems
        .npc
        .city_state_improvements
        .savings
        .get(&owner)
        .is_some_and(|savings| savings.permits_builder_purchase(price_q8, threatened))
    {
        BuilderFunding::Purchase { threatened }
    } else {
        BuilderFunding::Insufficient
    }
}

pub(crate) fn debit_unit_savings(
    game: &mut Game,
    owner: PlayerId,
    price_cents: i32,
    threatened: bool,
) {
    let price_q8 = crate::model::stock_q8_from_cents(i64::from(price_cents));
    game.systems
        .npc
        .city_state_improvements
        .savings
        .get_mut(&owner)
        .expect("validated City-State unit savings")
        .spend_on_unit(price_q8, threatened);
}

pub(crate) fn refresh_city_build_targets(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    if !stock_city_states(rules, game, owner) || game.players.get(owner).unwrap().cities.is_empty()
    {
        return;
    }
    crate::visibility::refresh_visibility_for_owners(
        rules,
        game,
        None,
        &std::collections::BTreeSet::from([owner]),
        &[],
    );
    super::opening_combat::scan_for_city_build(rules, game);
}

pub(crate) fn publish_city_build_threats(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    if !stock_city_states(rules, game, owner) {
        return;
    }
    let cities = game.players.get(owner).unwrap().cities.clone();
    for city in cities {
        super::city_state_threat::publish_city_build(rules, game, city);
        if retire_defensive_builder(rules, game, city) {
            // CityBuild replaces the working nondefensive contract and its waiting queue.
            game.cities
                .get_mut(city)
                .unwrap()
                .production_bank
                .queue
                .clear();
        }
    }
}

pub(crate) fn defensive_builds_only(rules: &Ruleset, game: &Game, city: CityId) -> bool {
    game.systems
        .npc
        .city_state_threats
        .defensive_builds_only(rules, game, city)
}

fn retire_defensive_builder(rules: &Ruleset, game: &mut Game, city: CityId) -> bool {
    let Some(state) = game.cities.get(city) else {
        return false;
    };
    if !state.production.as_ref().is_some_and(is_builder)
        || !game
            .systems
            .npc
            .city_state_improvements
            .cities
            .get(&city)
            .and_then(|planner| planner.improvement.as_ref())
            .is_some_and(|plan| {
                plan.owner == state.owner && matches!(plan.builder, BuilderContract::Training(_))
            })
        || !defensive_builds_only(rules, game, city)
    {
        return false;
    }
    production::retire_active(rules, game, city);
    clear_plan(game, city);
    true
}

fn pending_request(game: &Game, city: CityId) -> Option<BuilderRequest> {
    let plan = game
        .systems
        .npc
        .city_state_improvements
        .cities
        .get(&city)?
        .improvement
        .as_ref()?;
    match plan.builder {
        BuilderContract::Requested(request) => Some(request),
        _ => None,
    }
}

fn unit_delay(
    rules: &Ruleset,
    game: &Game,
    id: CityId,
    city: &City,
    item: &Production,
    base: ProductionWork,
) -> Option<u32> {
    let Production::Unit(order) = item else {
        return None;
    };
    let factor = crate::production_rules::adapter::unit_order_stock_factor(rules, game, id, order)?;
    let rate = WorkRate::Stock(factor).apply(base).raw_q8();
    if rate <= 0 {
        return None;
    }
    let cost =
        ProductionWork::from_hundredths(query::production_cost_in_city(rules, game, id, item)?)
            .raw_q8();
    let progress = city.production_bank.exact_investment(item).raw_q8();
    let overflow = city.production_bank.overflow.raw_q8();
    let left = (cost - progress - overflow).max(0);
    u32::try_from((left + rate - 1) / rate).ok()
}

#[derive(Debug, PartialEq, Eq)]
struct CityBuildRatings {
    ordinary_unit_q8: i64,
    project_q8: i64,
    builder_q8: i64,
}

fn city_build_ratings(rules: &Ruleset, game: &Game, city: CityId) -> Option<CityBuildRatings> {
    let view = PlayerView::new(rules, game).ok()?;
    let state = game.cities.get(city)?;
    let combat = city_state_build_combat(game, state.owner)?;
    let speed = crate::environment::speed_percent(game);
    let selectable = |category| {
        view.construction_candidates(city, category, ConstructionMethod::Select)
            .ok()
            .map(|choices| {
                choices.into_iter().filter_map(|(item, choice)| {
                    (!matches!(choice.availability, Availability::Unconfirmed { .. }))
                        .then_some(item)
                })
            })
    };
    // The opening valuation is supported in the absence of selectable projects.
    if selectable(ConstructionCategory::Projects)?.next().is_some() {
        return None;
    }
    let base = query::city_yield_facts(rules, game, city)?
        .build_production
        .generic;
    let mut ordinary_unit_q8 = 0;
    for item in selectable(ConstructionCategory::Units)? {
        if is_builder(&item)
            || matches!(&item, Production::Unit(order) if rules.units.get(order.as_str())
                .is_some_and(|unit| unit.can_found || unit.charges > 0))
        {
            continue;
        }
        let delay = unit_delay(rules, game, city, state, &item, base)?;
        let Production::Unit(order) = &item else {
            return None;
        };
        let income_q8 = match order.as_str() {
            "warrior" => combat.warrior_q8,
            "slinger" => combat.slinger_q8,
            "scout" => combat.scout_q8,
            _ => return None,
        };
        let score = opening_score(&item, delay, speed, income_q8)?;
        ordinary_unit_q8 = ordinary_unit_q8.max(score);
    }
    let builder = Production::Unit(BUILDER.into());
    let delay = unit_delay(rules, game, city, state, &builder, base)?;
    // A Builder has zero attack strength. Its pair factor is 100 against
    // each qualifying target, regardless of the number of known Warriors.
    let builder_income_q8 = if combat.has_combat {
        Q8 * Q8 / (100 * Q8)
    } else {
        Q8
    };
    Some(CityBuildRatings {
        ordinary_unit_q8,
        project_q8: 0,
        builder_q8: opening_value(delay, builder_income_q8 as u32, speed),
    })
}

pub(crate) fn training_order(rules: &Ruleset, game: &Game, city: CityId) -> Option<(Command, i64)> {
    let request = pending_request(game, city)?;
    let state = game.cities.get(city)?;
    if state.production.is_some()
        || !state.production_bank.queue.is_empty()
        || defensive_builds_only(rules, game, city)
    {
        return None;
    }
    let ratings = city_build_ratings(rules, game, city)?;
    request
        .prioritizes(game.turn, ratings.ordinary_unit_q8, ratings.project_q8)
        .then(|| {
            (
                Command::SetProduction {
                    city,
                    production: Production::Unit(BUILDER.into()),
                },
                ratings.builder_q8,
            )
        })
}

pub(crate) fn training_started(game: &mut Game, city: CityId, builder_value_q8: i64) {
    let Some(plan) = game
        .systems
        .npc
        .city_state_improvements
        .cities
        .get_mut(&city)
        .and_then(|state| state.improvement.as_mut())
    else {
        return;
    };
    if let BuilderContract::Requested(mut request) = plan.builder {
        request.record_training(builder_value_q8);
        plan.builder = BuilderContract::Training(request);
    }
}

pub(crate) fn builder_created(game: &mut Game, city: CityId, owner: PlayerId, unit: UnitId) {
    if let Some(plan) = game
        .systems
        .npc
        .city_state_improvements
        .cities
        .get_mut(&city)
        .and_then(|state| state.improvement.as_mut())
        .filter(|plan| plan.owner == owner)
        && matches!(
            plan.builder,
            BuilderContract::Requested(_) | BuilderContract::Training(_)
        )
    {
        plan.builder = BuilderContract::Assigned(unit);
    }
}

pub(crate) fn worker_order(view: &PlayerView<'_>, game: &Game) -> Option<Command> {
    for plan in game
        .systems
        .npc
        .city_state_improvements
        .cities
        .values()
        .filter_map(|state| state.improvement.as_ref())
        .filter(|plan| plan.owner == view.player())
    {
        let BuilderContract::Assigned(id) = plan.builder else {
            continue;
        };
        let Some(unit) = free_builder(game, plan.owner, id)
            .filter(|unit| unit.needs_orders() && !unit.movement.is_empty())
        else {
            continue;
        };
        let command = if unit.plot != plan.plot {
            Command::MoveTo {
                unit: id,
                destination: plan.plot,
            }
        } else if feature_to_clear(game, plan.plot).is_some() {
            Command::RemoveFeature { builder: id }
        } else {
            Command::ImproveTile {
                builder: id,
                plot: plan.plot,
                improvement: plan.improvement.as_str().to_owned(),
            }
        };
        if view.allows(&command).unwrap_or(false) {
            return Some(command);
        }
    }
    None
}

#[cfg(test)]
mod tests;
