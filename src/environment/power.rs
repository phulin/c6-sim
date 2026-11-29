use super::*;
use crate::model::BuildingKind;
use crate::model::CivilizationKind;
use crate::model::ImprovementKind;
use reactors::NUCLEAR_PLANT;
use std::cell::{LazyCell, OnceCell};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CityPower {
    /// Demand from the city's last Power recalculation.
    pub required: u32,
    /// Supply from eligible Free Power sources at their last update.
    pub free: u32,
    /// Power credited to this city in its owner's last fuel settlement.
    pub temporary: u32,
    /// Terrestrial Laser eligibility at the last Power recalculation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrestrial_lasers_powered: Option<bool>,
}

impl CityPower {
    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn without_temporary(self, project_override: bool) -> Power {
        Power {
            demand: self.required,
            supplied: if project_override {
                self.required
            } else {
                self.free.min(self.required)
            },
        }
    }

    fn effective(self, project_override: bool) -> Power {
        let mut power = self.without_temporary(project_override);
        supply(&mut power, self.temporary);
        power
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerBreakdown {
    pub demand: u32,
    pub renewable: u32,
    pub fuel_power: u32,
    #[serde(default)]
    pub project_power: u32,
    pub supplied: u32,
    pub powered_buildings: BTreeSet<BuildingKind>,
    pub unpowered_buildings: BTreeSet<BuildingKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reactor_age: Option<u32>,
}

/// Fuel-burning plants in stock resource definition order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PowerPlant {
    Coal,
    Oil,
    Nuclear,
}

impl PowerPlant {
    const ALL: [Self; 3] = [Self::Coal, Self::Oil, Self::Nuclear];

    fn building(self) -> BuildingKind {
        match self {
            Self::Coal => BuildingKind::CoalPowerPlant,
            Self::Oil => BuildingKind::OilPowerPlant,
            Self::Nuclear => NUCLEAR_PLANT,
        }
    }

    fn resource(self) -> ResourceKind {
        match self {
            Self::Coal => ResourceKind::Coal,
            Self::Oil => ResourceKind::Oil,
            Self::Nuclear => ResourceKind::Uranium,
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
    /// Total output, including any spare Power discarded after the last recipient.
    pub generated: u64,
    /// Power credited to each recipient in this settlement.
    pub deliveries: BTreeMap<CityId, u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerDispatch {
    pub turn: u32,
    /// Historical source and delivery details for the owner's last settlement.
    pub generation: Vec<PaidGeneration>,
}

fn owner_cities(game: &Game, actor: PlayerId) -> impl Iterator<Item = (CityId, &City)> {
    game.players
        .get(actor)
        .into_iter()
        .flat_map(|player| &player.cities)
        .filter_map(move |&id| {
            let city = game.cities.get(id)?;
            (city.owner == actor).then_some((id, city))
        })
}

/// Estimate a fresh dispatch after recalculating local loads and Free Power
/// from current infrastructure, using current stocks. Settlement also accounts
/// for any income and other resource spending that precede it.
pub fn preview_power(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> (BTreeMap<CityId, Power>, BTreeMap<ResourceKind, i32>) {
    let power = owner_cities(game, actor)
        .map(|(id, c)| {
            let power = local_power(rules, game, id, c);
            (id, power.without_temporary(fully_powered_by_project(c)))
        })
        .collect();
    let (power, dispatch) = plan_dispatch(rules, game, actor, power);
    (power, fuel_spent(&dispatch))
}

fn plan_dispatch(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    mut power: BTreeMap<CityId, Power>,
) -> (BTreeMap<CityId, Power>, PowerDispatch) {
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

    // On activation, resource income, unit upkeep, and production payments
    // have already been applied to the stockpile.
    let mut fuels: Vec<_> = PowerPlant::ALL
        .into_iter()
        .filter_map(|plant| {
            let stock = player.available_resource(plant.resource());
            (stock > 0).then_some((plant, stock as u32))
        })
        .collect();
    let income = LazyCell::new(|| crate::unit_economy::resource_income(rules, game, actor));
    fuels.sort_by(|&(a, stock_a), &(b, stock_b)| {
        (b.conversion(), stock_b)
            .cmp(&(a.conversion(), stock_a))
            .then_with(|| {
                income
                    .get(&b.resource())
                    .unwrap_or(&0)
                    .cmp(income.get(&a.resource()).unwrap_or(&0))
            })
            .then_with(|| b.cmp(&a))
    });

    let Some((&(first_plant, mut first_stock), other_fuels)) = fuels.split_first() else {
        return (power, dispatch);
    };
    let radius = LazyCell::new(|| power_radius(game, actor));
    let mut dispatch_plant = |source, stock: &mut u32| {
        let paid = dispatch_source(game, &player.cities, source, *radius, stock, &mut power);
        if paid.fuel_spent > 0 {
            dispatch.generation.push(paid);
        }
    };

    let first_building = first_plant.building().membership_bit();
    let other_buildings = other_fuels.iter().fold(0, |mask, (plant, _)| {
        mask | plant.building().membership_bit()
    });
    let mut active_buildings = first_building | other_buildings;
    let mut pending = [const { Vec::new() }; PowerPlant::ALL.len()];
    // Dispatch the first fuel as its plants are found. Save later fuels' sources
    // in the same city and district order, then dispatch them by fuel priority.
    'discovery: for (city, c) in owner_cities(game, actor) {
        for &district in &c.districts {
            let Some(d) = game.districts.get(district) else {
                continue;
            };
            let plants = d.buildings.membership_mask(false) & active_buildings;
            if plants == 0 || d.city != city || !power_building_district_eligible(d) {
                continue;
            }
            let source = |plant| PowerSource {
                district,
                city,
                plot: d.plot,
                plant,
            };
            if plants & first_building != 0 {
                dispatch_plant(source(first_plant), &mut first_stock);
                if first_stock == 0 {
                    active_buildings = other_buildings;
                    if active_buildings == 0 {
                        break 'discovery;
                    }
                }
            }
            if plants & other_buildings != 0 {
                for &(plant, _) in other_fuels {
                    if plants & plant.building().membership_bit() != 0 {
                        pending[plant as usize].push(source(plant));
                    }
                }
            }
        }
    }
    for &(plant, mut stock) in other_fuels {
        for &source in &pending[plant as usize] {
            dispatch_plant(source, &mut stock);
            if stock == 0 {
                break;
            }
        }
    }
    (power, dispatch)
}

fn dispatch_source(
    game: &Game,
    cities: &[CityId],
    source: PowerSource,
    radius: u32,
    stock: &mut u32,
    power: &mut BTreeMap<CityId, Power>,
) -> PaidGeneration {
    const Q8_SCALE: u64 = 1 << 8;

    let mut paid = PaidGeneration {
        source,
        fuel_spent: 0,
        generated: 0,
        deliveries: BTreeMap::new(),
    };
    let mut spare = 0;
    let recipients = std::iter::once(source.city)
        .chain(cities.iter().copied().filter(|&city| city != source.city));
    for city in recipients {
        if *stock == 0 && spare == 0 {
            break;
        }
        let Some(load) = power.get_mut(&city) else {
            continue;
        };
        if load.supplied == load.demand
            || (city != source.city
                && !source.reaches(game, game.cities.get(city).unwrap().plot, radius))
        {
            continue;
        }

        let mut delivered = supply(load, spare);
        spare -= delivered;
        if *stock > 0 && load.supplied < load.demand {
            let rate = source.plant.conversion()
                + crate::diplomacy::industrialist_power_per_resource(game, city);
            let need = load.demand - load.supplied;
            let quantity_q8 = u64::from(need) * Q8_SCALE / u64::from(rate);
            let spent = quantity_q8.div_ceil(Q8_SCALE).min(u64::from(*stock)) as u32;
            let generated = u64::from(spent) * u64::from(rate);
            let used = generated.min(u64::from(need)) as u32;
            *stock -= spent;
            paid.fuel_spent += spent;
            paid.generated += generated;
            load.supplied += used;
            delivered += used;
            // The previous spare is exhausted. Unused fresh Power is less than one unit's output.
            spare = (generated - u64::from(used)) as u32;
        }
        if delivered > 0 {
            paid.deliveries.insert(city, delivered);
        }
    }
    paid
}

fn fuel_spent(dispatch: &PowerDispatch) -> BTreeMap<ResourceKind, i32> {
    let mut used = BTreeMap::new();
    for p in &dispatch.generation {
        *used.entry(p.source.plant.resource()).or_default() += p.fuel_spent as i32;
    }
    used
}

pub(super) fn settle_power(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Option<CityId> {
    let power = owner_cities(game, actor)
        .map(|(id, c)| (id, c.power.without_temporary(fully_powered_by_project(c))))
        .collect();
    let (supplied, dispatch) = plan_dispatch(rules, game, actor, power);
    let updates: Vec<_> = game
        .cities
        .iter()
        .filter(|(_, city)| city.owner == actor)
        .filter_map(|(id, city)| {
            let mut power = city.power;
            power.temporary = supplied.get(&id).map_or(0, |load| {
                load.supplied
                    - power
                        .without_temporary(fully_powered_by_project(city))
                        .supplied
            });
            // Clearing old fuel credit leaves Power eligibility at its last update.
            // A positive delivery recalculates it.
            if power.temporary > 0 {
                power.terrestrial_lasers_powered = terrestrial_laser_power(rules, city, power);
            }
            (power != city.power).then_some((id, power))
        })
        .collect();
    for (id, power) in updates {
        game.cities.get_mut(id).unwrap().power = power;
    }
    for (resource, amount) in fuel_spent(&dispatch) {
        let player = game.players.get_mut(actor).expect("dispatch owner exists");
        crate::unit_economy::spend_available(player, resource, amount).expect("fuel was available");
        crate::resources::note_resource_owner_change(game, actor);
        record_carbon_use(game, actor, resource, amount, CarbonUsage::Building);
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
            let base = u64::from(p.source.plant.conversion());
            let spent = u64::from(p.fuel_spent);
            let deliveries = p.deliveries.values().map(|n| u64::from(*n)).sum::<u64>();
            if !sources.insert((p.source.district, p.source.plant))
                || p.fuel_spent == 0
                || !(spent * base..=spent * (base + 1)).contains(&p.generated)
                || p.deliveries.is_empty()
                || p.deliveries.values().any(|&n| n == 0)
                || deliveries > p.generated
            {
                return Err("invalid paid power generation".into());
            }
        }
    }
    Ok(())
}

fn power_radius(game: &Game, actor: PlayerId) -> u32 {
    6 + crate::diplomacy::citystate_regional_range(game, actor)
}

fn supply(load: &mut Power, available: u32) -> u32 {
    let supplied = available.min(load.demand - load.supplied);
    load.supplied += supplied;
    supplied
}

fn power_building_district_eligible(district: &District) -> bool {
    crate::production::district_completed(district)
}

pub(super) fn power_buildings(district: &District) -> impl Iterator<Item = BuildingKind> + '_ {
    district.intact_buildings().filter(move |_| true)
}

fn local_building_loads<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: &'a City,
) -> impl Iterator<Item = (BuildingKind, u32)> {
    // Snapshot validation guarantees reciprocal, duplicate-free district membership.
    city.districts
        .iter()
        .filter_map(|&id| game.districts.get(id))
        .flat_map(move |district| power_buildings(district))
        .map(move |key| (key, building_power_load(rules, key)))
}

fn local_power(rules: &Ruleset, game: &Game, city: CityId, c: &City) -> CityPower {
    CityPower {
        required: required_power(rules, game, c),
        free: renewable_power(rules, game, city),
        ..CityPower::default()
    }
}

fn required_power(rules: &Ruleset, game: &Game, c: &City) -> u32 {
    local_building_loads(rules, game, c)
        .map(|(_, load)| load)
        .fold(0u32, u32::saturating_add)
        .saturating_add(crate::space_race::terrestrial_power_demand(c))
}

fn terrestrial_laser_power(_rules: &Ruleset, city: &City, power: CityPower) -> Option<bool> {
    (crate::space_race::terrestrial_power_demand(city) > 0)
        .then(|| power.effective(fully_powered_by_project(city)).is_powered())
}

/// Refresh a city's ordinary demand and Free Power, retaining its fuel credit.
/// Scenario authors can call this after directly placing Power sources and loads.
pub fn refresh_city_power(rules: &Ruleset, game: &mut Game, city: CityId) -> bool {
    let Some(c) = game.cities.get(city) else {
        return false;
    };
    let mut power = local_power(rules, game, city, c);
    power.temporary = c.power.temporary;
    power.terrestrial_lasers_powered = terrestrial_laser_power(rules, c, power);
    if power == c.power {
        return false;
    }
    game.cities.get_mut(city).unwrap().power = power;
    true
}

pub(crate) fn refresh_city_free_power(rules: &Ruleset, game: &mut Game, city: CityId) {
    let Some(c) = game.cities.get(city) else {
        return;
    };
    let free = renewable_power(rules, game, city);
    if free != c.power.free {
        let mut power = c.power;
        power.free = free;
        power.required = required_power(rules, game, c);
        power.terrestrial_lasers_powered = terrestrial_laser_power(rules, c, power);
        game.cities.get_mut(city).unwrap().power = power;
    }
}

/// Cardiff can power its suzerain and players sharing that suzerain bonus.
pub(crate) fn refresh_cardiff_power(rules: &Ruleset, game: &mut Game, city_state: PlayerId) {
    if game
        .systems
        .diplomacy
        .city_states
        .get(&city_state)
        .is_none_or(|state| state.identity != crate::diplomacy::CityStateIdentity::Cardiff)
    {
        return;
    }
    let actors: Vec<_> = game
        .players
        .iter()
        .filter_map(|(actor, player)| {
            (player.alive && player.kind == PlayerKind::Major).then_some(actor)
        })
        .collect();
    for actor in actors {
        refresh_owner_free_power(rules, game, actor);
    }
}

pub(crate) fn refresh_city_required_power(rules: &Ruleset, game: &mut Game, city: CityId) {
    if let Some(c) = game.cities.get(city) {
        let mut power = c.power;
        power.required = required_power(rules, game, c);
        power.terrestrial_lasers_powered = terrestrial_laser_power(rules, c, power);
        game.cities.get_mut(city).unwrap().power = power;
    }
}

pub(crate) fn refresh_plot_free_power(rules: &Ruleset, game: &mut Game, plot: PlotId) {
    let city = game
        .board
        .get(plot)
        .and_then(|tile| game.players.get(tile.owner?))
        .and_then(|player| {
            player
                .cities
                .iter()
                .copied()
                .find(|&city| game.cities.get(city).unwrap().territory.contains(&plot))
        });
    if let Some(city) = city {
        refresh_city_free_power(rules, game, city);
    }
}

pub(crate) fn plot_has_renewable_improvement(game: &Game, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .and_then(|tile| tile.improvement.as_ref())
        .is_some_and(|improvement| improvement_power(improvement.kind).is_some())
}

pub(crate) fn refresh_owner_free_power(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let Some(player) = game.players.get(actor) else {
        return;
    };
    for city in player.cities.clone() {
        refresh_city_free_power(rules, game, city);
    }
}

pub(crate) fn wonder_changes_free_power(rules: &Ruleset, key: WonderKind) -> bool {
    use crate::ordinary_content::WonderEffect;
    rules.wonders.get(key).is_some_and(|wonder| {
        wonder
            .effects
            .iter()
            .any(|effect| matches!(effect, WonderEffect::PowerYieldPercent(_)))
            || wonder
                .modifier_rules
                .iter()
                .any(|rule| rule.owner_renewable_power_percent().next().is_some())
    })
}

pub(crate) fn city_has_free_power_wonder(rules: &Ruleset, game: &Game, city: CityId) -> bool {
    game.world
        .operational_wonders()
        .any(|(key, &owner)| owner == city && wonder_changes_free_power(rules, *key))
}

fn fully_powered_by_project(city: &City) -> bool {
    matches!(
        city.production,
        Some(Production::Project(ProjectKind::IndustrialZoneLogistics))
    )
}

pub fn effective_power(_rules: &Ruleset, game: &Game, city: CityId) -> Power {
    game.cities.get(city).map_or_else(Power::default, |c| {
        c.power.effective(fully_powered_by_project(c))
    })
}

pub(crate) struct ActorPowerLookup<'a> {
    game: &'a Game,
    actor: PlayerId,
    regional_sources: OnceCell<Option<Shared<Vec<RegionalYieldSource>>>>,
    regional_radius: OnceCell<u32>,
}

impl<'a> ActorPowerLookup<'a> {
    pub(crate) fn new(_rules: &Ruleset, game: &'a Game, actor: PlayerId) -> Self {
        Self {
            game,
            actor,
            regional_sources: OnceCell::new(),
            regional_radius: OnceCell::new(),
        }
    }

    fn power(&self, city: CityId) -> Power {
        self.game
            .cities
            .get(city)
            .filter(|c| c.owner == self.actor)
            .map_or_else(Power::default, |c| {
                c.power.effective(fully_powered_by_project(c))
            })
    }

    pub(crate) fn is_powered(&self, city: CityId) -> bool {
        self.power(city).is_powered()
    }

    fn regional_sources_reaching(
        &self,
        plot: PlotId,
    ) -> impl Iterator<Item = &RegionalYieldSource> {
        self.regional_sources
            .get_or_init(|| {
                self.game
                    .bookkeeping
                    .regional_yield_sources(self.game, self.actor)
            })
            .iter()
            .flat_map(|sources| sources.iter())
            .filter(move |source| {
                let radius = *self
                    .regional_radius
                    .get_or_init(|| power_radius(self.game, self.actor));
                self.game
                    .board
                    .distance(source.plot, plot)
                    .is_some_and(|distance| distance <= radius)
            })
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

pub fn power_breakdown(rules: &Ruleset, game: &Game, city: CityId) -> PowerBreakdown {
    game.cities
        .get(city)
        .map_or_else(PowerBreakdown::default, |c| {
            describe_power(rules, game, city, c)
        })
}

fn describe_power(rules: &Ruleset, game: &Game, id: CityId, city: &City) -> PowerBreakdown {
    let project_override = fully_powered_by_project(city);
    let power = city.power.effective(project_override);
    let project_power = if project_override { power.demand } else { 0 };
    let renewable = city.power.free.min(power.demand - project_power);
    let mut result = PowerBreakdown {
        demand: power.demand,
        supplied: power.supplied,
        renewable,
        project_power,
        fuel_power: power.supplied - renewable - project_power,
        reactor_age: reactor_age(game, id),
        ..Default::default()
    };
    let powered = power.is_powered();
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

const REGIONAL_FACTORIES: [BuildingKind; 2] =
    [BuildingKind::Factory, BuildingKind::ElectronicsFactory];

#[derive(Debug)]
pub(crate) struct RegionalYieldSource {
    city: CityId,
    plot: PlotId,
    factories: [bool; 2],
    oil_plant: bool,
    nuclear_plant: bool,
}

impl RegionalYieldSource {
    pub(crate) fn from_district(district: &District) -> Option<Self> {
        if district.buildings.is_empty() || !power_building_district_eligible(district) {
            return None;
        }
        let intact = |kind| district.buildings.is_unpillaged(kind);
        let factories = REGIONAL_FACTORIES.map(intact);
        let oil_plant = intact(BuildingKind::OilPowerPlant);
        let nuclear_plant = intact(BuildingKind::NuclearPowerPlant);
        (factories.contains(&true) || oil_plant || nuclear_plant).then_some(Self {
            city: district.city,
            plot: district.plot,
            factories,
            oil_plant,
            nuclear_plant,
        })
    }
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
                            || query::district_adjacency(rules, game, district.plot, district.kind),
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
    let mut sources = power.regional_sources_reaching(c.plot).peekable();
    if sources.peek().is_none() && local_coal_production >= 0 {
        return Yields::ZERO;
    }
    let stacks = crate::diplomacy::regional_industrial_stacks(game, city);

    let england = std::cell::LazyCell::new(|| {
        game.players
            .get(c.owner)
            .is_some_and(|p| p.major_civilization() == Some(CivilizationKind::England))
    });
    let mut factory: i32 = if stacks { 0 } else { i32::MIN };
    let mut own_factory: i32 = 0;
    let mut plant: i32 = 0;
    let mut plant_science = 0;
    for source in sources {
        for (building, present) in REGIONAL_FACTORIES.into_iter().zip(source.factories) {
            if present {
                let bonus = if power.is_powered(source.city) {
                    let extra = powered_building_yields(building, rules.buildings.get(building));
                    english_powered_yield(extra.production, *england)
                } else {
                    0
                };
                let production = 300i32.saturating_add(bonus);
                factory = if stacks {
                    factory.saturating_add(production)
                } else {
                    factory.max(production)
                };
                // Local building yields already include this contribution.
                if source.city == city {
                    own_factory = own_factory.saturating_add(production);
                }
            }
        }
        if source.oil_plant {
            plant = if stacks { plant + 300 } else { plant.max(300) };
        }
        if source.nuclear_plant {
            plant = if stacks { plant + 400 } else { plant.max(400) };
            plant_science = 300;
        }
    }
    let own_plant = city_districts(game, city, c)
        .flat_map(|district| power_buildings(district))
        .filter(|b| {
            matches!(
                b,
                BuildingKind::OilPowerPlant | BuildingKind::NuclearPowerPlant
            )
        })
        .filter_map(|b| rules.buildings.get(b))
        .map(|b| b.yields)
        .fold(Yields::ZERO, |mut a, b| {
            a.production = a.production.max(b.production);
            a.science = a.science.max(b.science);
            a
        });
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
    can_recommission_with_fallout(district, |plot| crate::air::fallout_at(game, plot))
}

fn can_recommission_with_fallout(district: &District, fallout: impl Fn(PlotId) -> bool) -> bool {
    crate::production::district_operational(district)
        && district.buildings.is_installed(NUCLEAR_PLANT)
        && !fallout(district.plot)
}

/// Completion hook for an externally selected, production-funded project.
pub(crate) fn conversion_target(project: ProjectKind) -> Option<BuildingKind> {
    match project {
        ProjectKind::ConvertToCoalPower => Some(BuildingKind::CoalPowerPlant),
        ProjectKind::ConvertToOilPower => Some(BuildingKind::OilPowerPlant),
        ProjectKind::ConvertToNuclearPower => Some(NUCLEAR_PLANT),
        _ => None,
    }
}

pub fn project_completed(game: &mut Game, actor: PlayerId, city: CityId, project: ProjectKind) {
    if !game.cities.get(city).is_some_and(|c| c.owner == actor) {
        return;
    }
    if project == ProjectKind::RecommissionNuclearReactor {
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
            crate::production::discard_building_repair(game, id, NUCLEAR_PLANT);
            game.systems.environment.reactor_age.insert(id, 0);
        }
    }
    if project == ProjectKind::CarbonRecapture {
        carbon::sequester_carbon(game, actor, 50_000);
        crate::congress::add_favor(game, actor, 30);
    }
    if let Some(plant) = crate::congress::decommissioned_plant(project) {
        let districts: Vec<_> = game
            .districts
            .iter()
            .filter_map(|(id, d)| (d.city == city && d.buildings.is_installed(plant)).then_some(id))
            .collect();
        for &id in &districts {
            game.districts.get_mut(id).unwrap().buildings.remove(plant);
            crate::production::discard_building_repair(game, id, plant);
            game.systems.environment.reactor_age.remove(&id);
        }
        if !districts.is_empty() {
            crate::congress::on_competition_project(game, actor, project);
        }
        return;
    }
    if let Some(target) = conversion_target(project) {
        let districts: Vec<_> = game
            .districts
            .iter()
            .filter(|(_, d)| {
                d.city == city
                    && PowerPlant::ALL
                        .iter()
                        .any(|plant| d.building_operational(plant.building()))
            })
            .map(|(id, _)| id)
            .collect();
        for id in districts {
            for plant in PowerPlant::ALL {
                let building = plant.building();
                game.districts
                    .get_mut(id)
                    .unwrap()
                    .buildings
                    .remove(building);
                crate::production::discard_building_repair(game, id, building);
            }
            game.districts
                .get_mut(id)
                .unwrap()
                .buildings
                .install(target.into());
            if target == NUCLEAR_PLANT {
                game.systems.environment.reactor_age.insert(id, 0);
            } else {
                game.systems.environment.reactor_age.remove(&id);
            }
        }
    }
}
pub fn project_allowed(game: &Game, city: CityId, key: ProjectKind) -> bool {
    let districts = || {
        game.districts
            .iter()
            .filter(move |(_, district)| district.city == city)
            .map(|(_, district)| district)
    };
    project_allowed_in_districts(key, districts, |plot| crate::air::fallout_at(game, plot))
}

pub(crate) fn project_allowed_with_fallout(
    game: &Game,
    id: CityId,
    key: ProjectKind,
    fallout: impl Fn(PlotId) -> bool,
) -> bool {
    let districts = || {
        game.cities
            .get(id)
            .into_iter()
            .flat_map(|city| city_districts(game, id, city))
    };
    project_allowed_in_districts(key, districts, fallout)
}

fn project_allowed_in_districts<'a, I: Iterator<Item = &'a District>>(
    key: ProjectKind,
    districts: impl Fn() -> I,
    fallout: impl Fn(PlotId) -> bool,
) -> bool {
    match key {
        key if let Some(plant) = crate::congress::decommissioned_plant(key) => {
            districts().any(|district| district.buildings.is_installed(plant))
        }
        ProjectKind::RecommissionNuclearReactor => {
            districts().any(|district| can_recommission_with_fallout(district, &fallout))
        }
        key if let Some(target) = conversion_target(key) => {
            !districts().any(|d| d.buildings.is_installed(target))
                && districts()
                    .filter(|d| crate::production::district_operational(d))
                    .flat_map(District::operating_buildings)
                    .any(|building| {
                        PowerPlant::ALL
                            .iter()
                            .any(|plant| building == plant.building())
                    })
        }

        _ => true,
    }
}
/// Record fuel paid for railroad construction.
pub fn record_resource_burn(game: &mut Game, actor: PlayerId, resource: ResourceKind, amount: i32) {
    record_carbon_use(game, actor, resource, amount, CarbonUsage::Route);
}

/// Record fuel paid for unit resource upkeep.
pub fn record_unit_resource_burn(
    game: &mut Game,
    actor: PlayerId,
    resource: ResourceKind,
    amount: i32,
) {
    record_carbon_use(game, actor, resource, amount, CarbonUsage::Unit);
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

/// Whole Production for a stock Flood Barrier before Game Speed and Start Era.
pub(crate) fn stock_flood_barrier_base_price(game: &Game, city: CityId) -> u64 {
    let Some(city) = game.cities.get(city) else {
        return 0;
    };
    let lowlands = city
        .territory
        .iter()
        .filter(|&&plot| {
            game.board
                .get(plot)
                .is_some_and(|tile| tile.owner == Some(city.owner))
                && game
                    .systems
                    .environment
                    .hazards
                    .get(&plot)
                    .is_some_and(|hazard| hazard.lowland.is_some())
        })
        .count() as u64;
    80 * lowlands * (u64::from(game.systems.environment.climate_phase) + 1)
}

pub fn flood_barrier_maintenance_adjustment(game: &Game, city: CityId) -> i32 {
    if !buildings(game, city).any(|b| b == BuildingKind::FloodBarrier) {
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

/// Eligible named installations and whether their tile can produce Tourism.
/// Power is independent of citizens and working radius; tile Tourism is radius-limited.
pub(crate) fn renewable_installations(
    game: &Game,
    city: CityId,
) -> impl Iterator<Item = (u32, bool)> + '_ {
    let c = game.cities.get(city);

    let improvements = c.into_iter().flat_map(move |c| {
        c.territory.iter().filter_map(move |id| {
            let p = game.board.get(*id)?;
            let i = p.improvement.as_ref().filter(|i| !i.pillaged)?;
            let power = improvement_power(i.kind)?;
            if p.owner != Some(c.owner)
                || crate::air::fallout_at(game, *id)
                || crate::environment::flood_at(game, *id)
            {
                return None;
            }
            Some((
                power,
                game.board.distance(c.plot, *id).is_some_and(|d| d <= 3),
            ))
        })
    });
    let hydro = c.into_iter().flat_map(move |c| {
        c.districts.iter().filter_map(move |id| {
            let d = game.districts.get(*id)?;
            (d.city == city
                && power_building_district_eligible(d)
                && d.buildings.is_unpillaged(BuildingKind::HydroelectricDam))
            .then_some((6, true))
        })
    });
    improvements.chain(hydro)
}

pub(crate) fn improvement_power(kind: ImprovementKind) -> Option<u32> {
    match kind {
        ImprovementKind::SolarFarm
        | ImprovementKind::WindFarm
        | ImprovementKind::OffshoreWindFarm => Some(2),
        ImprovementKind::GeothermalPlant => Some(4),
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

/// Potential generation from the city's current Free Power sources.
pub fn renewable_power(rules: &Ruleset, game: &Game, city: CityId) -> u32 {
    renewable_generation(rules, game, city).total()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::{GameConfig, new_game};

    #[test]
    fn renewable_installations_follow_live_territory_and_hazards() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let plot = PlotId(1);
        let city = game.cities.insert(City {
            owner: actor,
            plot: PlotId(0),
            territory: [plot].into(),
            ..City::default()
        });
        let tile = &mut game.board.plots[plot.0 as usize];
        tile.owner = Some(actor);
        tile.improvement = Some(crate::model::Improvement {
            kind: ImprovementKind::SolarFarm,
            pillaged: false,
        });
        let output = |game: &Game| renewable_installations(game, city).collect::<Vec<_>>();
        assert_eq!(output(&game), [(2, true)]);

        game.systems
            .environment
            .hazards
            .entry(plot)
            .or_default()
            .flooded = true;
        assert!(output(&game).is_empty());
        game.systems.environment.hazards.remove(&plot);
        game.systems.air.fallout.insert(plot, game.turn + 1);
        assert!(output(&game).is_empty());
        game.systems.air.fallout.remove(&plot);
        assert_eq!(output(&game), [(2, true)]);

        game.cities.get_mut(city).unwrap().territory.remove(&plot);
        assert!(output(&game).is_empty());
        game.cities.get_mut(city).unwrap().territory.insert(plot);
        game.board.get_mut(plot).unwrap().owner = None;
        assert!(output(&game).is_empty());
    }

    #[test]
    fn negative_local_coal_yield_can_raise_regional_top_up_without_sources() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let owner = game.active_player;
        let city = game.cities.insert(City {
            owner,
            ..City::default()
        });
        let city_data = game.cities.get(city).unwrap();
        let power = ActorPowerLookup::new(&rules, &game, owner);
        assert_eq!(
            regional_yields_with_power(&rules, &game, city, city_data, &power, -100),
            Yields {
                production: 100,
                ..Yields::ZERO
            }
        );
    }

    #[test]
    fn dispatch_preserves_saved_source_order_with_equal_fuel_stocks() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let mut add_city = |plot| {
            game.cities.insert(City {
                owner: actor,
                plot: PlotId(plot),
                ..City::default()
            })
        };
        let coal_later = add_city(1);
        let coal_first = add_city(2);
        let oil = add_city(3);
        let player = game.players.get_mut(actor).unwrap();
        player.cities = vec![coal_first, coal_later, oil];
        player.resources.insert(ResourceKind::Coal, 1);
        player.resources.insert(ResourceKind::Oil, 1);

        let mut add_plant = |city, plot, plant| {
            let district = game.districts.insert(District {
                city,
                plot: PlotId(plot),
                kind: DistrictKind::IndustrialZone,
                buildings: [plant].into(),
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(district);
            district
        };
        add_plant(coal_later, 10, BuildingKind::CoalPowerPlant);
        add_plant(coal_first, 11, BuildingKind::CoalPowerPlant);
        let preferred_coal = add_plant(coal_first, 12, BuildingKind::CoalPowerPlant);
        let oil_plant = add_plant(oil, 13, BuildingKind::OilPowerPlant);
        game.cities.get_mut(coal_first).unwrap().districts.reverse();
        let loads = [coal_first, coal_later, oil]
            .into_iter()
            .map(|city| {
                (
                    city,
                    Power {
                        demand: 4,
                        supplied: 0,
                    },
                )
            })
            .collect();
        let (power, dispatch) = plan_dispatch(&rules, &game, actor, loads);

        let sources: Vec<_> = dispatch
            .generation
            .iter()
            .map(|g| g.source.district)
            .collect();
        assert_eq!(sources, [oil_plant, preferred_coal]);
        assert_eq!(power[&oil].supplied, 4);
        assert_eq!(power[&coal_first].supplied, 4);
        assert_eq!(power[&coal_later].supplied, 0);
    }

    #[test]
    fn fuel_settlement_records_only_changed_power() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let other = game.players.ids().find(|&p| p != actor).unwrap();
        let mut add_city = |owner, temporary| {
            let city = game.cities.insert(City {
                owner,
                power: CityPower {
                    temporary,
                    terrestrial_lasers_powered: Some(true),
                    ..CityPower::default()
                },
                ..City::default()
            });
            game.players.get_mut(owner).unwrap().cities.push(city);
            city
        };
        let expired = add_city(actor, 3);
        add_city(actor, 0);
        let foreign = add_city(other, 3);
        game.cities.take_changes();

        assert_eq!(settle_power(&rules, &mut game, actor), None);
        assert_eq!(game.cities.take_changes(), Some(vec![expired]));
        let power = game.cities.get(expired).unwrap().power;
        assert_eq!(power.temporary, 0);
        assert_eq!(power.terrestrial_lasers_powered, Some(true));
        assert_eq!(game.cities.get(foreign).unwrap().power.temporary, 3);

        assert_eq!(settle_power(&rules, &mut game, actor), None);
        assert_eq!(game.cities.take_changes(), Some(vec![]));
    }
}
