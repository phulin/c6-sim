use super::*;
use reactors::NUCLEAR_PLANT;
use std::cell::RefCell;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerBreakdown {
    pub demand: u32,
    pub renewable: u32,
    pub fuel_power: u32,
    #[serde(default)]
    pub project_power: u32,
    pub supplied: u32,
    pub powered_buildings: BTreeSet<String>,
    pub unpowered_buildings: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reactor_age: Option<u32>,
}

/// Fuel-burning plants ordered by technological advancement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PowerPlant {
    Coal,
    Oil,
    Nuclear,
}

impl PowerPlant {
    const ALL: [Self; 3] = [Self::Coal, Self::Oil, Self::Nuclear];

    fn building(self) -> &'static str {
        match self {
            Self::Coal => "coal_power_plant",
            Self::Oil => "oil_power_plant",
            Self::Nuclear => NUCLEAR_PLANT,
        }
    }

    fn resource(self) -> &'static str {
        match self {
            Self::Coal => "coal",
            Self::Oil => "oil",
            Self::Nuclear => "uranium",
        }
    }

    fn conversion(self) -> u32 {
        match self {
            Self::Coal | Self::Oil => 4,
            Self::Nuclear => 16,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PowerSource {
    pub district: DistrictId,
    pub city: CityId,
    pub plot: PlotId,
    pub plant: PowerPlant,
}

impl PowerSource {
    fn operational(self, game: &Game, actor: PlayerId) -> bool {
        game.cities.get(self.city).is_some_and(|c| c.owner == actor)
            && game.districts.get(self.district).is_some_and(|d| {
                d.city == self.city
                    && d.plot == self.plot
                    && crate::production::district_operational(d)
                    && d.building_operational(self.plant.building())
            })
    }

    fn reaches(self, game: &Game, plot: PlotId, radius: u32) -> bool {
        game.board
            .distance(self.plot, plot)
            .is_some_and(|distance| distance <= radius)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaidGeneration {
    pub source: PowerSource,
    pub fuel_spent: u32,
    pub generated: u32,
    /// Original deliveries retain priority as long as the demand and route still exist.
    pub deliveries: BTreeMap<CityId, u32>,
    /// Capture or conversion ends this source's claim even if the original identity returns.
    pub disconnected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerDispatch {
    pub turn: u32,
    pub generation: Vec<PaidGeneration>,
}

struct PlannedSource {
    paid: PaidGeneration,
    conversion: u32,
    spare: u32,
}

/// Estimate a fresh dispatch from current stocks. Settlement also accounts for
/// any income and other resource spending that precede it.
pub fn preview_power(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> (BTreeMap<CityId, Power>, BTreeMap<String, i32>) {
    let (power, dispatch) = plan_dispatch(rules, game, actor);
    (power, fuel_spent(&dispatch))
}

fn plan_dispatch(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> (BTreeMap<CityId, Power>, PowerDispatch) {
    let mut power = local_network(rules, game, actor);
    let mut dispatch = PowerDispatch {
        turn: game.turn,
        generation: Vec::new(),
    };
    let Some(player) = game.players.get(actor) else {
        return (power, dispatch);
    };
    if power.values().all(|p| p.supplied == p.demand) {
        return (power, dispatch);
    }

    let mut stock = player.resources.clone();
    let mut sources = Vec::new();
    for (district, d) in game.districts.iter().filter(|(_, d)| {
        crate::production::district_operational(d)
            && game.cities.get(d.city).is_some_and(|c| c.owner == actor)
    }) {
        for plant in PowerPlant::ALL {
            if d.building_operational(plant.building())
                && stock.get(plant.resource()).is_some_and(|&n| n > 0)
            {
                sources.push(PlannedSource {
                    paid: PaidGeneration {
                        source: PowerSource {
                            district,
                            city: d.city,
                            plot: d.plot,
                            plant,
                        },
                        fuel_spent: 0,
                        generated: 0,
                        deliveries: BTreeMap::new(),
                        disconnected: false,
                    },
                    conversion: plant.conversion()
                        + crate::diplomacy::industrialist_power_per_resource(game, d.city),
                    spare: 0,
                });
            }
        }
    }

    let radius = power_radius(game, actor);
    let income =
        std::cell::LazyCell::new(|| crate::unit_economy::resource_income(rules, game, actor));
    for (&city, load) in &mut power {
        if load.supplied == load.demand {
            continue;
        }
        let plot = game.cities.get(city).unwrap().plot;
        let mut eligible: Vec<_> = sources
            .iter_mut()
            .filter(|p| p.paid.source.reaches(game, plot, radius))
            .collect();
        for plant in &mut eligible {
            let delivered = supply(load, plant.spare);
            plant.spare -= delivered;
            if delivered > 0 {
                plant.paid.deliveries.insert(city, delivered);
            }
        }
        while load.supplied < load.demand {
            let Some(plant) = eligible
                .iter_mut()
                .filter(|p| stock[p.paid.source.plant.resource()] > 0)
                .max_by(|a, b| {
                    let x = a.paid.source;
                    let y = b.paid.source;
                    let fuel_x = x.plant.resource();
                    let fuel_y = y.plant.resource();
                    (a.conversion, stock[fuel_x])
                        .cmp(&(b.conversion, stock[fuel_y]))
                        .then_with(|| {
                            if x.plant == y.plant {
                                std::cmp::Ordering::Equal
                            } else {
                                income
                                    .get(fuel_x)
                                    .unwrap_or(&0)
                                    .cmp(income.get(fuel_y).unwrap_or(&0))
                            }
                        })
                        .then_with(|| x.plant.cmp(&y.plant))
                        .then_with(|| y.district.cmp(&x.district))
                })
            else {
                break;
            };
            let resource = plant.paid.source.plant.resource();
            *stock.get_mut(resource).unwrap() -= 1;
            plant.paid.fuel_spent += 1;
            plant.paid.generated += plant.conversion;
            let delivered = supply(load, plant.conversion);
            plant.spare += plant.conversion - delivered;
            *plant.paid.deliveries.entry(city).or_default() += delivered;
        }
    }
    dispatch.generation = sources
        .into_iter()
        .map(|p| p.paid)
        .filter(|p| p.fuel_spent > 0)
        .collect();
    (power, dispatch)
}

fn fuel_spent(dispatch: &PowerDispatch) -> BTreeMap<String, i32> {
    let mut used = BTreeMap::new();
    for p in &dispatch.generation {
        *used.entry(p.source.plant.resource().into()).or_default() += p.fuel_spent as i32;
    }
    used
}

pub(super) fn settle_power(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Option<CityId> {
    let (_, dispatch) = plan_dispatch(rules, game, actor);
    for (resource, amount) in fuel_spent(&dispatch) {
        let player = game.players.get_mut(actor).expect("dispatch owner exists");
        *player
            .resources
            .get_mut(&resource)
            .expect("fuel was available") -= amount;
        record_resource_burn(game, actor, &resource, amount);
    }
    let first_recipient = dispatch
        .generation
        .iter()
        .flat_map(|p| p.deliveries.keys().copied())
        .min();
    game.systems
        .environment
        .power_dispatch
        .insert(actor, dispatch);
    first_recipient
}

pub(super) fn validate_dispatches(game: &Game) -> Result<(), String> {
    for (&actor, dispatch) in &game.systems.environment.power_dispatch {
        if !game.players.contains(actor) || dispatch.turn > game.turn {
            return Err("invalid power dispatch owner or turn".into());
        }
        let mut sources = BTreeSet::new();
        for p in &dispatch.generation {
            let base = p.source.plant.conversion();
            let deliveries = p.deliveries.values().map(|n| u64::from(*n)).sum::<u64>();
            if !sources.insert((p.source.district, p.source.plant))
                || p.fuel_spent == 0
                || (p.fuel_spent.checked_mul(base) != Some(p.generated)
                    && p.fuel_spent.checked_mul(base + 1) != Some(p.generated))
                || p.deliveries.is_empty()
                || p.deliveries.values().any(|&n| n == 0)
                || deliveries > u64::from(p.generated)
            {
                return Err("invalid paid power generation".into());
            }
        }
    }
    Ok(())
}

pub(crate) fn disconnect_city_power(game: &mut Game, actor: PlayerId, city: CityId) {
    if let Some(dispatch) = game.systems.environment.power_dispatch.get_mut(&actor) {
        for p in &mut dispatch.generation {
            if p.source.city == city {
                p.disconnected = true;
            }
        }
    }
}

fn power_radius(game: &Game, actor: PlayerId) -> u32 {
    6 + crate::diplomacy::citystate_regional_range(game, actor)
}

fn supply(load: &mut Power, available: u32) -> u32 {
    let supplied = available.min(load.demand - load.supplied);
    load.supplied += supplied;
    supplied
}

fn local_building_loads<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: &'a City,
) -> impl Iterator<Item = (&'a str, u32)> {
    // Snapshot validation guarantees reciprocal, duplicate-free district membership.
    city.districts
        .iter()
        .filter_map(|&id| game.districts.get(id))
        .flat_map(District::operating_buildings)
        .map(move |key| (key.as_str(), building_power_load(rules, key)))
}

fn local_power(rules: &Ruleset, game: &Game, city: CityId, c: &City) -> Power {
    let demand = local_building_loads(rules, game, c)
        .map(|(_, load)| load)
        .fold(0u32, u32::saturating_add)
        .saturating_add(crate::space_race::terrestrial_power_demand(game, city));
    if demand == 0 {
        return Power::default();
    }
    Power {
        demand,
        supplied: industrial_logistics_power(game, city, demand)
            .max(renewable_power(rules, game, city).min(demand)),
    }
}

fn industrial_logistics_power(game: &Game, city: CityId, demand: u32) -> u32 {
    let Some(city) = game.cities.get(city) else {
        return 0;
    };
    if matches!(&city.production, Some(Production::Project(key)) if key == "industrial_zone_logistics")
        && city.districts.iter().any(|&id| {
            game.districts.get(id).is_some_and(|district| {
                matches!(
                    district.kind.as_str(),
                    "industrial_zone" | "hansa" | "oppidum"
                ) && crate::production::district_operational(district)
            })
        })
    {
        demand
    } else {
        0
    }
}

fn local_network(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<CityId, Power> {
    game.cities
        .iter()
        .filter(|(_, c)| c.owner == actor)
        .map(|(id, c)| (id, local_power(rules, game, id, c)))
        .collect()
}

fn apply_paid_generation(
    game: &Game,
    actor: PlayerId,
    dispatch: &PowerDispatch,
    power: &mut BTreeMap<CityId, Power>,
) {
    let radius = power_radius(game, actor);
    let mut eligible: Vec<_> = dispatch
        .generation
        .iter()
        .filter(|p| !p.disconnected && p.source.operational(game, actor))
        .map(|p| (p, p.generated))
        .collect();
    for (plant, spare) in &mut eligible {
        for (city, original) in &plant.deliveries {
            if let Some(load) = power.get_mut(city)
                && plant
                    .source
                    .reaches(game, game.cities.get(*city).unwrap().plot, radius)
            {
                *spare -= supply(load, (*original).min(*spare));
            }
        }
    }
    for (city, load) in power {
        if load.demand == load.supplied {
            continue;
        }
        let plot = game.cities.get(*city).unwrap().plot;
        for (plant, spare) in &mut eligible {
            if *spare > 0 && plant.source.reaches(game, plot, radius) {
                *spare -= supply(load, *spare);
            }
        }
    }
}

fn direct_power(rules: &Ruleset, game: &Game, city: CityId, c: &City) -> Option<Power> {
    let mut local = local_power(rules, game, city, c);
    if local.supplied == local.demand {
        return Some(local);
    }
    let Some(dispatch) = game.systems.environment.power_dispatch.get(&c.owner) else {
        return Some(local);
    };
    if dispatch.generation.is_empty() {
        return Some(local);
    }
    let radius = power_radius(game, c.owner);
    let mut reachable = false;
    for p in &dispatch.generation {
        if !p.disconnected
            && p.source.reaches(game, c.plot, radius)
            && p.source.operational(game, c.owner)
        {
            reachable = true;
            supply(&mut local, p.deliveries.get(&city).copied().unwrap_or(0));
            if local.supplied == local.demand {
                return Some(local);
            }
        }
    }
    (!reachable).then_some(local)
}

fn paid_network(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<CityId, Power> {
    let mut power = local_network(rules, game, actor);
    if let Some(dispatch) = game.systems.environment.power_dispatch.get(&actor)
        && !dispatch.generation.is_empty()
    {
        apply_paid_generation(game, actor, dispatch, &mut power);
    }
    power
}

pub fn effective_power(rules: &Ruleset, game: &Game, city: CityId) -> Power {
    let Some(c) = game.cities.get(city) else {
        return Power::default();
    };
    direct_power(rules, game, city, c)
        .unwrap_or_else(|| paid_network(rules, game, c.owner)[&city].clone())
}

enum PowerLookupState {
    Direct(BTreeMap<CityId, Power>),
    Replayed(BTreeMap<CityId, Power>),
}

/// Reuse direct results until a city needs the full paid allocation.
pub(crate) struct ActorPowerLookup<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    state: RefCell<PowerLookupState>,
}

impl<'a> ActorPowerLookup<'a> {
    pub(crate) fn new(rules: &'a Ruleset, game: &'a Game, actor: PlayerId) -> Self {
        Self {
            rules,
            game,
            actor,
            state: RefCell::new(PowerLookupState::Direct(BTreeMap::new())),
        }
    }

    fn power(&self, city: CityId) -> Power {
        let mut state = self.state.borrow_mut();
        let direct = match &mut *state {
            PowerLookupState::Direct(direct) => direct,
            PowerLookupState::Replayed(allocation) => {
                return allocation.get(&city).cloned().unwrap_or_default();
            }
        };
        if let Some(power) = direct.get(&city) {
            return power.clone();
        }
        let Some(c) = self.game.cities.get(city).filter(|c| c.owner == self.actor) else {
            return Power::default();
        };
        if let Some(power) = direct_power(self.rules, self.game, city, c) {
            direct.insert(city, power.clone());
            return power;
        }
        let allocation = paid_network(self.rules, self.game, self.actor);
        let power = allocation[&city].clone();
        *state = PowerLookupState::Replayed(allocation);
        power
    }

    pub(crate) fn is_powered(&self, city: CityId) -> bool {
        self.power(city).is_powered()
    }
}

pub(crate) fn actor_power_lookup<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Fn(CityId) -> Power + 'a {
    let lookup = ActorPowerLookup::new(rules, game, actor);
    move |city| lookup.power(city)
}

pub(super) fn power_breakdowns(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<CityId, PowerBreakdown> {
    paid_network(rules, game, actor)
        .into_iter()
        .map(|(id, p)| (id, describe_power(rules, game, id, p)))
        .collect()
}

pub fn power_breakdown(rules: &Ruleset, game: &Game, city: CityId) -> PowerBreakdown {
    describe_power(rules, game, city, effective_power(rules, game, city))
}

fn describe_power(rules: &Ruleset, game: &Game, city: CityId, power: Power) -> PowerBreakdown {
    let reactor_age = reactor_age(game, city);
    if power.demand == 0 {
        return PowerBreakdown {
            reactor_age,
            ..Default::default()
        };
    }
    let project_power = industrial_logistics_power(game, city, power.demand);
    let renewable = renewable_power(rules, game, city).min(power.supplied - project_power);
    let mut result = PowerBreakdown {
        demand: power.demand,
        supplied: power.supplied,
        renewable,
        project_power,
        fuel_power: power.supplied - renewable - project_power,
        reactor_age,
        ..Default::default()
    };
    let powered = power.is_powered();
    let city = game.cities.get(city).expect("positive demand has a city");
    for (b, load) in local_building_loads(rules, game, city) {
        if load == 0 {
            continue;
        }
        if powered {
            result.powered_buildings.insert(b.into());
        } else {
            result.unpowered_buildings.insert(b.into());
        }
    }
    result
}
pub fn regional_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let power = ActorPowerLookup::new(rules, game, c.owner);
    let local_coal_production =
        rules
            .buildings
            .get(PowerPlant::Coal.building())
            .map_or(0, |definition| {
                city_districts(game, city, c)
                    .filter(|district| district.building_operational(PowerPlant::Coal.building()))
                    .map(|district| {
                        operating_building_adjacency_yields(
                            PowerPlant::Coal.building(),
                            &definition.modifier_rules,
                            || {
                                query::district_adjacency(
                                    rules,
                                    game,
                                    district.plot,
                                    &district.kind,
                                )
                            },
                        )
                        .production
                    })
                    .fold(0, i32::saturating_add)
            });
    regional_yields_with_power(rules, game, city, c, &power, local_coal_production)
}

pub(super) fn regional_yields_with_power(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    c: &City,
    power: &ActorPowerLookup<'_>,
    local_coal_production: i32,
) -> Yields {
    let stacks = crate::diplomacy::regional_industrial_stacks(game, city);
    let radius = 6 + crate::diplomacy::citystate_regional_range(game, c.owner);
    let england = std::cell::LazyCell::new(|| {
        game.players
            .get(c.owner)
            .is_some_and(|p| p.civilization == "england")
    });
    let mut factories = Vec::new();
    let mut plants = Vec::new();
    let mut plant_science = 0;
    for (_, d) in game.districts.iter().filter(|(_, d)| {
        crate::production::district_operational(d)
            && game
                .cities
                .get(d.city)
                .is_some_and(|source| source.owner == c.owner)
            && game
                .board
                .distance(d.plot, c.plot)
                .is_some_and(|n| n <= radius)
    }) {
        for factory in ["factory", "electronics_factory"] {
            if d.building_operational(factory) {
                let bonus = if power.is_powered(d.city) {
                    let extra = powered_building_yields(factory, rules.buildings.get(factory));
                    english_powered_yield(extra.production, *england)
                } else {
                    0
                };
                factories.push((d.city, 300i32.saturating_add(bonus)));
            }
        }
        if d.building_operational("oil_power_plant") {
            plants.push((d.city, 300));
        }
        if d.building_operational("nuclear_power_plant") {
            plants.push((d.city, 400));
            plant_science = plant_science.max(300);
        }
    }
    // The city already counts its own Factory base yield and local modifier.
    // Subtract their raw regional contribution before applying the top-up.
    let own_factory = factories
        .iter()
        .filter(|(id, _)| *id == city)
        .map(|(_, v)| *v)
        .fold(0, i32::saturating_add);
    let own_plant = city_districts(game, city, c)
        .flat_map(District::operating_buildings)
        .filter(|b| matches!(b.as_str(), "oil_power_plant" | "nuclear_power_plant"))
        .filter_map(|b| rules.buildings.get(b))
        .map(|b| b.yields)
        .fold(Yields::ZERO, |mut a, b| {
            a.production = a.production.max(b.production);
            a.science = a.science.max(b.science);
            a
        });
    let factory = if stacks {
        factories
            .iter()
            .map(|(_, v)| *v)
            .fold(0, i32::saturating_add)
    } else {
        factories.iter().map(|(_, v)| *v).max().unwrap_or(0)
    };
    let plant = if stacks {
        plants.iter().map(|(_, v)| *v).sum::<i32>()
    } else {
        plants.iter().map(|(_, v)| *v).max().unwrap_or(0)
    };
    let regional_plant = plant
        .saturating_sub(own_plant.production)
        .saturating_sub(local_coal_production)
        .max(0);
    Yields {
        production: factory
            .saturating_sub(own_factory)
            .max(0)
            .saturating_add(regional_plant),
        science: (plant_science - own_plant.science).max(0),
        ..Yields::ZERO
    }
}
pub fn reactor_age(game: &Game, city: CityId) -> Option<u32> {
    game.cities
        .get(city)?
        .districts
        .iter()
        .filter(|&&id| {
            game.districts
                .get(id)
                .is_some_and(|d| d.buildings.is_installed(NUCLEAR_PLANT))
        })
        .map(|id| {
            game.systems
                .environment
                .reactor_age
                .get(id)
                .copied()
                .unwrap_or(0)
        })
        .max()
}

fn can_recommission(game: &Game, district: &District) -> bool {
    crate::production::district_operational(district)
        && district.buildings.is_installed(NUCLEAR_PLANT)
        && !crate::air::fallout_at(game, district.plot)
}

/// Completion hook for an externally selected, production-funded project.
pub fn project_completed(game: &mut Game, actor: PlayerId, city: CityId, project: &str) {
    if !game.cities.get(city).is_some_and(|c| c.owner == actor) {
        return;
    }
    if project == "recommission_nuclear_reactor" {
        let reactors: Vec<_> = game
            .districts
            .iter()
            .filter(|(_, d)| d.city == city && can_recommission(game, d))
            .map(|(id, _)| id)
            .collect();
        for id in reactors {
            game.districts
                .get_mut(id)
                .unwrap()
                .buildings
                .set_pillaged(NUCLEAR_PLANT, false);
            game.systems.environment.reactor_age.insert(id, 0);
        }
    }
    if project == "carbon_recapture" {
        let amount = 50_000;
        let personal = game.systems.environment.emissions.entry(actor).or_default();
        *personal = personal.saturating_sub(amount);
        game.world.co2 = game.world.co2.saturating_sub(amount);
        crate::congress::add_favor(game, actor, 30);
    }
    if let Some(plant) = crate::congress::decommissioned_plant(project) {
        let mut removed = false;
        for (id, district) in game.districts.iter_mut().filter(|(_, d)| d.city == city) {
            if district.buildings.is_installed(plant) {
                district.buildings.remove(plant);
                game.systems.environment.reactor_age.remove(&id);
                removed = true;
            }
        }
        if removed {
            if let Some(dispatch) = game.systems.environment.power_dispatch.get_mut(&actor) {
                for generation in &mut dispatch.generation {
                    if generation.source.city == city && generation.source.plant.building() == plant
                    {
                        generation.disconnected = true;
                    }
                }
            }
            crate::congress::on_competition_project(game, actor, project);
        }
        return;
    }
    let target = match project {
        "convert_to_coal_power" => Some("coal_power_plant"),
        "convert_to_oil_power" => Some("oil_power_plant"),
        "convert_to_nuclear_power" => Some(NUCLEAR_PLANT),
        _ => None,
    };
    if let Some(target) = target {
        for (id, d) in game.districts.iter_mut().filter(|(_, d)| {
            d.city == city
                && PowerPlant::ALL
                    .iter()
                    .any(|plant| d.building_operational(plant.building()))
        }) {
            for plant in PowerPlant::ALL {
                d.buildings.remove(plant.building());
            }
            d.buildings.install(target.into());
            if target == NUCLEAR_PLANT {
                game.systems.environment.reactor_age.insert(id, 0);
            } else {
                game.systems.environment.reactor_age.remove(&id);
            }
        }
        if let Some(dispatch) = game.systems.environment.power_dispatch.get_mut(&actor) {
            for p in &mut dispatch.generation {
                if p.source.city == city && p.source.plant.building() != target {
                    p.disconnected = true;
                }
            }
        }
    }
}
pub fn project_allowed(game: &Game, city: CityId, key: &str) -> bool {
    match key {
        key if let Some(plant) = crate::congress::decommissioned_plant(key) => game
            .districts
            .iter()
            .any(|(_, district)| district.city == city && district.buildings.is_installed(plant)),
        "recommission_nuclear_reactor" => game
            .districts
            .iter()
            .any(|(_, district)| district.city == city && can_recommission(game, district)),
        "convert_to_coal_power" | "convert_to_oil_power" | "convert_to_nuclear_power" => {
            let target = match key {
                "convert_to_coal_power" => "coal_power_plant",
                "convert_to_oil_power" => "oil_power_plant",
                _ => NUCLEAR_PLANT,
            };
            !game
                .districts
                .iter()
                .any(|(_, d)| d.city == city && d.buildings.is_installed(target))
                && buildings(game, city).any(|building| {
                    PowerPlant::ALL
                        .iter()
                        .any(|plant| building == plant.building())
                })
        }

        _ => true,
    }
}
/// Consumption emissions shared with rail construction and resource upkeep hooks.
/// Public raw carbon units per resource for a power plant (unit upkeep uses half).
pub fn record_resource_burn(game: &mut Game, actor: PlayerId, resource: &str, amount: i32) {
    if amount <= 0 {
        return;
    }
    let weight = match resource {
        "coal" => 3280,
        "oil" => 1960,
        "uranium" => 768,
        _ => 0,
    };
    let emissions = amount.saturating_mul(weight);
    let personal = game.systems.environment.emissions.entry(actor).or_default();
    *personal = personal.saturating_add(emissions);
    game.world.co2 = game.world.co2.saturating_add(emissions);
}

/// Unit resource upkeep emits half the carbon of generating power from that fuel.
pub fn record_unit_resource_burn(game: &mut Game, actor: PlayerId, resource: &str, amount: i32) {
    if amount <= 0 {
        return;
    }
    let weight = match resource {
        "coal" => 1640,
        "oil" => 980,
        "uranium" => 384,
        _ => 0,
    };
    let weight = if game
        .players
        .get(actor)
        .is_some_and(|p| p.technologies.contains("advanced_power_cells"))
    {
        weight / 2
    } else {
        weight
    };
    let emissions = amount.saturating_mul(weight);
    let personal = game.systems.environment.emissions.entry(actor).or_default();
    *personal = personal.saturating_add(emissions);
    game.world.co2 = game.world.co2.saturating_add(emissions);
}

pub fn coastal_lowland_count(game: &Game, city: CityId) -> u32 {
    game.cities.get(city).map_or(0, |c| {
        c.territory
            .iter()
            .filter(|id| {
                game.systems
                    .environment
                    .hazards
                    .get(id)
                    .is_some_and(|h| h.lowland.is_some() && !h.submerged)
            })
            .count() as u32
    })
}
/// Raw production cents, before ordinary production cost modifiers.
pub fn flood_barrier_cost(game: &Game, city: CityId) -> i32 {
    let phase = game.systems.environment.climate_phase;
    let half_meters = if phase == 0 { 0 } else { i32::from(phase) };
    8000i32
        .saturating_mul(coastal_lowland_count(game, city) as i32)
        .saturating_mul(2 + half_meters)
        / 2
}
pub fn flood_barrier_maintenance_adjustment(game: &Game, city: CityId) -> i32 {
    if !buildings(game, city).any(|b| b == "flood_barrier") {
        return 0;
    }
    flood_barrier_maintenance(game, city, 100).saturating_sub(100)
}

/// Upkeep for an operational Flood Barrier, in hundredths of Gold.
pub(crate) fn flood_barrier_maintenance(game: &Game, city: CityId, base: i32) -> i32 {
    let lowlands = i64::from(coastal_lowland_count(game, city));
    let half_meters = i64::from(game.systems.environment.climate_phase);
    let scaled = i64::from(base).saturating_mul(lowlands * (2 + half_meters)) / 2;
    scaled.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Operational named installations and whether their tile can produce Tourism.
/// Power is independent of citizens and working radius; tile Tourism is radius-limited.
pub(crate) fn renewable_installations(
    game: &Game,
    city: CityId,
) -> impl Iterator<Item = (u32, bool)> + '_ {
    let c = game.cities.get(city);
    let improvements = c.into_iter().flat_map(move |c| {
        c.territory.iter().filter_map(move |id| {
            let p = game.board.get(*id)?;
            if p.owner != Some(c.owner)
                || crate::air::fallout_at(game, *id)
                || crate::environment::flood_at(game, *id)
            {
                return None;
            }
            let i = p.improvement.as_ref().filter(|i| !i.pillaged)?;
            let power = improvement_power(&i.kind)?;
            Some((
                power,
                game.board.distance(c.plot, *id).is_some_and(|d| d <= 3),
            ))
        })
    });
    let hydro = c.into_iter().flat_map(move |c| {
        c.districts.iter().filter_map(move |id| {
            let d = game.districts.get(*id)?;
            (d.city == city && d.building_operational("hydroelectric_dam")).then_some((6, true))
        })
    });
    improvements.chain(hydro)
}

pub(crate) fn improvement_power(kind: &str) -> Option<u32> {
    match kind {
        "solar_farm" | "wind_farm" | "offshore_wind_farm" => Some(2),
        "geothermal_plant" => Some(4),
        _ => None,
    }
}

/// Current renewable generation with wonder bonuses, before demand/delivery clipping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenewableGeneration {
    pub installations: u32,
    /// Subset of installations whose location can generate Tourism.
    pub tourism_installations: u32,
    pub cardiff: u32,
    pub government: u32,
    pub aerospace_contractors: u32,
}
impl RenewableGeneration {
    pub fn total(self) -> u32 {
        self.installations
            .saturating_add(self.cardiff)
            .saturating_add(self.government)
            .saturating_add(self.aerospace_contractors)
    }
    pub fn tourism(self) -> u32 {
        self.tourism_installations
            .saturating_add(self.cardiff)
            .saturating_add(self.government)
            .saturating_add(self.aerospace_contractors)
    }
}
struct RenewableWonderEffects {
    percent: u64,
    converts_to_tourism: bool,
}

fn renewable_wonder_effects(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
) -> RenewableWonderEffects {
    use crate::{
        modifier::Rule,
        ordinary_content::{WonderEffect, owned_wonder_definitions},
    };

    let mut percent = 100i64;
    let mut converts_to_tourism = false;
    for (_, _, wonder) in owned_wonder_definitions(rules, game, owner) {
        for effect in &wonder.effects {
            match *effect {
                WonderEffect::PowerYieldPercent(amount) => {
                    percent = percent.saturating_add(i64::from(amount));
                }
                WonderEffect::RenewablePowerTourism => converts_to_tourism = true,
                _ => {}
            }
        }
        for amount in wonder
            .modifier_rules
            .iter()
            .flat_map(Rule::owner_renewable_power_percent)
        {
            percent = percent.saturating_add(i64::from(amount));
        }
    }
    RenewableWonderEffects {
        percent: percent.max(0) as u64,
        converts_to_tourism,
    }
}

fn renewable_generation_with_percent(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    owner: PlayerId,
    percent: u64,
) -> RenewableGeneration {
    let extra = if crate::diplomacy::governor_has(
        game,
        city,
        crate::diplomacy::GovernorKind::Reyna,
        Some(crate::diplomacy::Promotion::RenewableSubsidizer),
    ) {
        2
    } else {
        0
    };
    let mut out = RenewableGeneration::default();
    for (base, tourism) in renewable_installations(game, city) {
        out.installations = out.installations.saturating_add(base + extra);
        if tourism {
            out.tourism_installations = out.tourism_installations.saturating_add(base + extra);
        }
    }
    out.cardiff = crate::diplomacy::citystate_power(game, city);
    out.aerospace_contractors =
        crate::ordinary_content::spaceport_resource_and_power(rules, game, city);
    out.government =
        crate::government::abilities(rules, game, owner).map_or(0, |a| a.power_per_city);
    let scale =
        |n: u32| (u64::from(n).saturating_mul(percent) / 100).min(u64::from(u32::MAX)) as u32;
    out.installations = scale(out.installations);
    out.tourism_installations = scale(out.tourism_installations);
    out.cardiff = scale(out.cardiff);
    out.government = scale(out.government);
    out.aerospace_contractors = scale(out.aerospace_contractors);
    out
}

pub fn renewable_generation(rules: &Ruleset, game: &Game, city: CityId) -> RenewableGeneration {
    let Some(c) = game.cities.get(city) else {
        return RenewableGeneration::default();
    };
    let effects = renewable_wonder_effects(rules, game, c.owner);
    renewable_generation_with_percent(rules, game, city, c.owner, effects.percent)
}

/// City-local Tourism points, before global and rival modifiers.
pub fn renewable_power_tourism(rules: &Ruleset, game: &Game, city: CityId) -> u32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let effects = renewable_wonder_effects(rules, game, c.owner);
    if effects.converts_to_tourism {
        renewable_generation_with_percent(rules, game, city, c.owner, effects.percent).tourism()
    } else {
        0
    }
}

pub fn renewable_power(rules: &Ruleset, game: &Game, city: CityId) -> u32 {
    renewable_generation(rules, game, city).total()
}
