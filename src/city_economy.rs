//! Approximate city economy with explicit citizen policy and deterministic borders.
//! See `docs/city-economy.md` for city rules and approximations.
pub(crate) mod specialists;

use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub cities: BTreeMap<CityId, CityState>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CityState {
    /// Hundredths of culture, independent of empire civic progress.
    pub border_culture: i32,
    pub culture_tiles: u32,
    pub purchased_tiles: u32,
    pub locked_tiles: BTreeSet<PlotId>,
    pub specialists: BTreeMap<DistrictId, u32>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    BuyTile {
        city: CityId,
        plot: PlotId,
    },
    SwapTile {
        from_city: CityId,
        city: CityId,
        plot: PlotId,
    },
    LockTile {
        city: CityId,
        plot: PlotId,
        locked: bool,
    },
    AssignSpecialists {
        city: CityId,
        district: DistrictId,
        count: u32,
    },
}
fn city_state(game: &Game, city: CityId) -> Option<&CityState> {
    game.systems.city_economy.cities.get(&city)
}
fn owned_city(game: &Game, actor: PlayerId, id: CityId) -> Result<&City, String> {
    game.cities
        .get(id)
        .filter(|c| c.owner == actor)
        .ok_or_else(|| "city is not owned by actor".into())
}
pub fn eligible_border_tile(game: &Game, city: CityId, plot: PlotId, radius: u32) -> bool {
    let Some(c) = game.cities.get(city) else {
        return false;
    };
    unclaimed_border_lot(game, c.plot, plot, radius).is_some()
        && game.board.neighbors(plot).iter().any(|n| {
            c.territory.contains(n) && game.board.get(*n).is_some_and(|p| p.owner == Some(c.owner))
        })
}

fn unclaimed_border_lot(
    game: &Game,
    center: PlotId,
    plot: PlotId,
    radius: u32,
) -> Option<(&Plot, u32)> {
    let tile = unclaimed_border_plot(game, plot)?;
    let distance = game.board.distance(center, plot)?;
    (1..=radius).contains(&distance).then_some((tile, distance))
}

fn unclaimed_border_plot(game: &Game, plot: PlotId) -> Option<&Plot> {
    game.board.get(plot).filter(|tile| {
        tile.owner.is_none()
            && tile.city.is_none()
            && tile.district.is_none()
            && tile.wonder.is_none()
    })
}

/// Approximate tile purchase quote at the saved Game Speed, in hundredths of Gold.
pub fn tile_purchase_cost(rules: &Ruleset, game: &Game, city: CityId, plot: PlotId) -> Option<i32> {
    let c = game.cities.get(city)?;
    if !eligible_border_tile(game, city, plot, 3) {
        return None;
    }
    let p = game.players.get(c.owner)?;
    if p.kind == PlayerKind::CityState {
        return None;
    }
    Some(tile_cost_at_speed(
        tile_purchase_research_percent(rules, p, game.world.start_era),
        game.board.distance(c.plot, plot)?,
        city_state(game, city).map_or(0, |s| s.purchased_tiles),
        crate::ordinary_content::plot_purchase_discount(rules, game, c.owner),
        crate::environment::speed_percent(game),
    ))
}

/// Standard-speed quote, including the five-Gold rounding before the discount.
pub fn tile_cost_for_facts(progress: i32, distance: u32, bought: u32, discount: i32) -> i32 {
    tile_cost_at_speed(progress, distance, bought, discount, 100)
}

fn tile_cost_at_speed(progress: i32, distance: u32, bought: u32, discount: i32, speed: u32) -> i32 {
    let distance = i128::from(distance);
    let bought = i128::from(bought);
    let progress = i128::from(progress);
    let gold = ((50 + 15 * (distance - 1) + 5 * bought) * (100 + progress) / 100 / 5) * 5;
    let discounted_hundredths = gold * (100 - i128::from(discount)).max(0);
    (discounted_hundredths * i128::from(speed) / 100).min(i128::from(i32::MAX)) as i32
}
/// Current Purchase button permission for one actor-known local city lot.
/// A blocked lot discloses no owner, development, identity or obstruction detail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurchaseAssessment {
    pub cost: Option<i32>,
}

fn prepare_purchase(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    plot: PlotId,
) -> Result<i32, String> {
    owned_city(game, actor, city)?;
    let cost = tile_purchase_cost(rules, game, city, plot)
        .ok_or("tile must be unowned, connected to this city and within three tiles")?;
    if game.players.get(actor).is_none_or(|p| p.gold < cost) {
        return Err("insufficient gold".into());
    }
    Ok(cost)
}

/// Bounded permissions for known lots adjacent to an owned city's territory.
/// Unknown and remote plots cannot be probed through this observation surface.
pub(crate) fn purchase_permissions(
    rules: &Ruleset,
    game: &Game,
    observation: &crate::visibility::Observation,
) -> BTreeMap<CityId, BTreeMap<PlotId, PurchaseAssessment>> {
    observation
        .cities
        .iter()
        .filter_map(|(city, view)| {
            let c = view
                .owned
                .as_ref()
                .filter(|c| c.owner == observation.player_id)?;
            let lots: BTreeSet<_> = c
                .territory
                .iter()
                .flat_map(|p| game.board.neighbors(*p))
                .filter(|p| {
                    observation.known_tiles.contains_key(p)
                        && !c.territory.contains(p)
                        && game
                            .board
                            .distance(c.plot, *p)
                            .is_some_and(|d| d > 0 && d <= 3)
                })
                .collect();
            Some((
                *city,
                lots.into_iter()
                    .map(|plot| {
                        let cost =
                            prepare_purchase(rules, game, observation.player_id, *city, plot).ok();
                        (plot, PurchaseAssessment { cost })
                    })
                    .collect(),
            ))
        })
        .collect()
}

const TILE_SWAP_RADIUS: u32 = 3;

/// Only a single city can give up a tile. Older territory can contain overlaps.
fn tile_swap_donor(game: &Game, actor: PlayerId, plot: PlotId) -> Option<CityId> {
    let mut owners = game
        .players
        .get(actor)?
        .cities
        .iter()
        .copied()
        .filter(|id| {
            game.cities
                .get(*id)
                .is_some_and(|city| city.owner == actor && city.territory.contains(&plot))
        });
    let donor = owners.next()?;
    owners.next().is_none().then_some(donor)
}

fn validate_tile_swap(
    game: &Game,
    actor: PlayerId,
    from_city: CityId,
    city: CityId,
    plot: PlotId,
) -> Result<(), String> {
    let donor = owned_city(game, actor, from_city)?;
    let receiver = owned_city(game, actor, city)?;
    if from_city == city || !donor.territory.contains(&plot) || receiver.territory.contains(&plot) {
        return Err("tile must belong to the other city".into());
    }
    if donor.occupied {
        return Err("cannot swap a tile from an occupied city".into());
    }
    let tile = game
        .board
        .get(plot)
        .filter(|tile| tile.owner == Some(actor))
        .ok_or("tile is not owned by actor")?;
    if game.board.distance(donor.plot, plot).is_none_or(|d| d <= 1) {
        return Err("cannot swap a City Center or its first-ring tiles".into());
    }
    if game
        .board
        .distance(receiver.plot, plot)
        .is_none_or(|d| d > TILE_SWAP_RADIUS)
        || !game.board.neighbors(plot).iter().any(|neighbor| {
            receiver.territory.contains(neighbor)
                && game
                    .board
                    .get(*neighbor)
                    .is_some_and(|t| t.owner == Some(actor))
        })
    {
        return Err("tile must border the receiving city's territory and be within three tiles of its City Center".into());
    }
    if crate::lifecycle::plot_anchors_city(game, plot, tile) {
        return Err("cannot swap a protected tile or construction site".into());
    }
    Ok(())
}

/// Legal donor city for each available tile around an owned receiving city.
pub(crate) fn swap_permissions(
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<CityId, BTreeMap<PlotId, CityId>> {
    let Some(player) = game.players.get(actor) else {
        return BTreeMap::new();
    };
    if player.cities.len() < 2 {
        return BTreeMap::new();
    }
    let geometry = game.board.geometry();
    let radius = TILE_SWAP_RADIUS as i32;
    let mut donors = BTreeMap::new();
    let mut permissions = BTreeMap::new();
    for &city in &player.cities {
        let Ok(receiver) = owned_city(game, actor, city) else {
            continue;
        };
        let Some(center) = geometry.hex(receiver.plot) else {
            continue;
        };
        for dq in -radius..=radius {
            for dr in (-radius).max(-dq - radius)..=radius.min(-dq + radius) {
                let Some(plot) = geometry.id_at(crate::hex::Hex {
                    q: center.q + dq,
                    r: center.r + dr,
                }) else {
                    continue;
                };
                if receiver.territory.contains(&plot)
                    || game
                        .board
                        .get(plot)
                        .is_none_or(|tile| tile.owner != Some(actor))
                {
                    continue;
                }
                // Each contested local tile needs at most one membership search.
                let donor = donors
                    .entry(plot)
                    .or_insert_with(|| tile_swap_donor(game, actor, plot));
                if let Some(from_city) = *donor
                    && validate_tile_swap(game, actor, from_city, city, plot).is_ok()
                {
                    permissions
                        .entry(city)
                        .or_insert_with(BTreeMap::new)
                        .insert(plot, from_city);
                }
            }
        }
    }
    permissions
}

pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    command: &Command,
) -> Result<(), String> {
    prepare(rules, game, actor, command).map(|_| ())
}

pub(crate) struct Plan {
    city: CityId,
    operation: Operation,
}

enum Operation {
    BuyTile {
        actor: PlayerId,
        plot: PlotId,
        cost: i32,
    },
    SwapTile {
        from_city: CityId,
        plot: PlotId,
    },
    LockTile {
        plot: PlotId,
        locked: bool,
    },
    AssignSpecialists {
        district: DistrictId,
        count: u32,
    },
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    command: &Command,
) -> Result<Plan, String> {
    let (city, operation) = match *command {
        Command::BuyTile { city, plot } => {
            let cost = prepare_purchase(rules, game, actor, city, plot)?;
            (city, Operation::BuyTile { actor, plot, cost })
        }
        Command::SwapTile {
            from_city,
            city,
            plot,
        } => {
            if tile_swap_donor(game, actor, plot) != Some(from_city) {
                return Err("tile must belong exclusively to the source city".into());
            }
            validate_tile_swap(game, actor, from_city, city, plot)?;
            (city, Operation::SwapTile { from_city, plot })
        }
        Command::LockTile { city, plot, locked } => {
            let c = owned_city(game, actor, city)?;
            if plot == c.plot || !crate::query::is_workable_plot_with_rules(rules, game, c, plot) {
                return Err("tile is not a workable citizen tile".into());
            }
            let s = city_state(game, city);
            if s.is_some_and(|s| s.locked_tiles.contains(&plot)) == locked {
                return Err("tile lock unchanged".into());
            }
            if locked
                && s.map_or(0, |s| {
                    s.locked_tiles.len() as u64
                        + s.specialists.values().map(|n| u64::from(*n)).sum::<u64>()
                }) >= u64::from(c.population)
            {
                return Err("all citizens already assigned".into());
            }
            (city, Operation::LockTile { plot, locked })
        }
        Command::AssignSpecialists {
            city,
            district,
            count,
        } => {
            let c = owned_city(game, actor, city)?;
            if !c.districts.contains(&district) || count > specialist_slots(rules, game, district) {
                return Err("invalid district specialist assignment".into());
            }
            let s = city_state(game, city);
            let old = s
                .and_then(|s| s.specialists.get(&district))
                .copied()
                .unwrap_or(0);
            if old == count {
                return Err("specialist assignment unchanged".into());
            }
            let others = s.map_or(0, |s| {
                s.locked_tiles.len() as u64
                    + s.specialists
                        .iter()
                        .filter(|(d, _)| **d != district)
                        .map(|(_, n)| u64::from(*n))
                        .sum::<u64>()
            });
            if others + u64::from(count) > u64::from(c.population) {
                return Err("not enough citizens".into());
            }
            (city, Operation::AssignSpecialists { district, count })
        }
    };
    Ok(Plan { city, operation })
}

/// Apply a checked city economy command or report its rejection without changing the game.
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, command: Command) -> Vec<String> {
    match prepare(rules, game, actor, &command) {
        Ok(plan) => plan.apply(rules, game),
        Err(error) => vec![format!("rejected city economy command: {error}")],
    }
}

impl Plan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self { city, operation } = self;
        let mut events = vec!["City economy decision applied".into()];
        match operation {
            Operation::BuyTile { actor, plot, cost } => {
                game.players.get_mut(actor).unwrap().gold -= cost;
                events.extend(claim(rules, game, city, plot));
                let s = game.systems.city_economy.cities.entry(city).or_default();
                s.purchased_tiles = s.purchased_tiles.saturating_add(1);
            }
            Operation::SwapTile { from_city, plot } => {
                game.cities
                    .get_mut(from_city)
                    .unwrap()
                    .territory
                    .remove(&plot);
                game.cities.get_mut(city).unwrap().territory.insert(plot);
                assign_citizens(rules, game, from_city);
            }
            Operation::LockTile { plot, locked } => {
                let s = game.systems.city_economy.cities.entry(city).or_default();
                if locked {
                    s.locked_tiles.insert(plot);
                } else {
                    s.locked_tiles.remove(&plot);
                }
            }
            Operation::AssignSpecialists { district, count } => {
                let s = game.systems.city_economy.cities.entry(city).or_default();
                if count == 0 {
                    s.specialists.remove(&district);
                } else {
                    s.specialists.insert(district, count);
                }
            }
        }
        assign_citizens(rules, game, city);
        events
    }
}
fn claim(rules: &Ruleset, game: &mut Game, city: CityId, plot: PlotId) -> Option<String> {
    let c = game.cities.get_mut(city).unwrap();
    c.territory.insert(plot);
    let owner = c.owner;
    crate::lifecycle::set_plot_owner(game, plot, Some(owner));
    crate::npc::remove_camp(game, plot);
    collect_claim_reward(rules, game, owner, plot)
}

/// Resolve sites after a neutral plot joins the city's territory.
pub(crate) fn collect_claim_reward(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    plot: PlotId,
) -> Option<String> {
    crate::environment::collect_meteor_site(rules, game, owner, plot).or_else(|| {
        crate::npc::collect_claimed_village(rules, game, owner, plot)
            .map(|reward| format!("Tribal village reward: {reward:?}"))
    })
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let mut out = vec![];
    let mut swaps = swap_permissions(game, actor);
    for (city, c) in game.cities.iter().filter(|(_, c)| c.owner == actor) {
        for plot in game.board.ids() {
            let command = Command::BuyTile { city, plot };
            if validate(rules, game, actor, &command).is_ok() {
                out.push(command);
            }
        }
        if let Some(plots) = swaps.remove(&city) {
            out.extend(
                plots
                    .into_iter()
                    .map(|(plot, from_city)| Command::SwapTile {
                        from_city,
                        city,
                        plot,
                    }),
            );
        }
        for plot in crate::query::workable_plots_with_rules(rules, game, city)
            .into_iter()
            .filter(|p| *p != c.plot)
        {
            let command = Command::LockTile {
                city,
                plot,
                locked: !city_state(game, city).is_some_and(|s| s.locked_tiles.contains(&plot)),
            };
            if validate(rules, game, actor, &command).is_ok() {
                out.push(command);
            }
        }
        for district in &c.districts {
            for count in 0..=specialist_slots(rules, game, *district).min(c.population) {
                let command = Command::AssignSpecialists {
                    city,
                    district: *district,
                    count,
                };
                if validate(rules, game, actor, &command).is_ok() {
                    out.push(command);
                }
            }
        }
    }
    out
}
/// Capacity declared by the operating district and its installed buildings.
pub fn specialist_slots(rules: &Ruleset, game: &Game, district: DistrictId) -> u32 {
    game.districts
        .get(district)
        .map_or(0, |d| specialist_slots_for_district(rules, d))
}

pub fn specialist_slots_for_district(rules: &Ruleset, district: &District) -> u32 {
    if !crate::production::district_operational(district)
        || rules
            .districts
            .get(&district.kind)
            .and_then(|d| d.specialist_yields)
            .is_none()
    {
        return 0;
    }
    district
        .operating_buildings()
        .filter_map(|key| rules.buildings.get(key))
        .fold(0_u32, |slots, building| {
            slots.saturating_add(building.specialist_slots)
        })
}
fn specialist_yield_per_citizen(rules: &Ruleset, district: &District) -> Yields {
    if !crate::production::district_operational(district) {
        return Yields::ZERO;
    }
    let Some(baseline) = rules
        .districts
        .get(&district.kind)
        .and_then(|d| d.specialist_yields)
    else {
        return Yields::ZERO;
    };
    district
        .operating_buildings()
        .filter_map(|key| rules.buildings.get(key))
        .fold(baseline, |yields, building| {
            yields + building.specialist_yield_bonus
        })
}
fn multiply_specialist_yields(yields: Yields, count: u32) -> Yields {
    let scale = |value: i32| {
        (i64::from(value) * i64::from(count)).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    };
    Yields {
        food: scale(yields.food),
        production: scale(yields.production),
        gold: scale(yields.gold),
        science: scale(yields.science),
        culture: scale(yields.culture),
        faith: scale(yields.faith),
    }
}
pub fn specialist_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let mut y = Yields::ZERO;
    if let Some(s) = city_state(game, city) {
        for (id, n) in &s.specialists {
            if let Some(d) = game.districts.get(*id) {
                y += multiply_specialist_yields(
                    specialist_yield_per_citizen(rules, d),
                    (*n).min(specialist_slots(rules, game, *id)),
                );
            }
        }
    }
    y
}

pub(crate) fn population_yields(population: u32) -> Yields {
    // The first citizen in each group of five contributes 20 Culture, the
    // fifth contributes 40, and the others contribute 30, all in hundredths.
    let culture_adjustment = if population.is_multiple_of(5) { 0 } else { 10 };
    let population = i64::from(population);
    Yields {
        science: (population * 50).min(i64::from(i32::MAX)) as i32,
        culture: (population * 30 - culture_adjustment).min(i64::from(i32::MAX)) as i32,
        ..Yields::ZERO
    }
}

fn focus_score(focus: CitizenFocus, y: Yields) -> i64 {
    let food = i64::from(y.food);
    let production = i64::from(y.production);
    match focus {
        CitizenFocus::Balanced => {
            food * 3
                + production * 3
                + i64::from(y.gold)
                + i64::from(y.science) * 2
                + i64::from(y.culture) * 2
                + i64::from(y.faith)
        }
        CitizenFocus::Food => food * 10 + production,
        CitizenFocus::Production => production * 10 + food,
        CitizenFocus::Gold => i64::from(y.gold) * 10 + food,
        CitizenFocus::Science => i64::from(y.science) * 10 + food,
        CitizenFocus::Culture => i64::from(y.culture) * 10 + food,
        CitizenFocus::Faith => i64::from(y.faith) * 10 + food,
    }
}
pub fn citizen_tiles(rules: &Ruleset, game: &Game, city: CityId) -> Vec<PlotId> {
    let workable = crate::query::workable_plots_with_rules(rules, game, city);
    citizen_tiles_from_workable(rules, game, city, workable)
}
fn citizen_tiles_from_workable(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    workable: Vec<PlotId>,
) -> Vec<PlotId> {
    let (mut chosen, ranked) = select_citizen_tiles(rules, game, city, workable, |_| ());
    chosen.extend(ranked.into_iter().map(|tile| tile.plot));
    chosen
}

pub(crate) fn add_citizen_tile_yields(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    total: &mut Yields,
) {
    let workable = crate::query::workable_plots_with_rules(rules, game, city);
    let (locked, ranked) = select_citizen_tiles(rules, game, city, workable, |yields| yields);
    // Yields saturate, so keep the order in which citizens work their tiles.
    for plot in locked {
        *total += crate::query::worked_plot_yields(rules, game, city, plot);
    }
    for tile in ranked {
        *total += tile.yields;
    }
}

struct RankedCitizenTile<T> {
    score: i64,
    plot: PlotId,
    yields: T,
}

fn select_citizen_tiles<T>(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    workable: Vec<PlotId>,
    retain_yields: impl Fn(Yields) -> T,
) -> (Vec<PlotId>, Vec<RankedCitizenTile<T>>) {
    let Some(c) = game.cities.get(city) else {
        return (Vec::new(), Vec::new());
    };
    let s = city_state(game, city);
    let specialists = s
        .map_or(0, |s| {
            s.specialists
                .iter()
                .map(|(d, n)| (*n).min(specialist_slots(rules, game, *d)))
                .sum::<u32>()
        })
        .min(c.population);
    let capacity = c.population.saturating_sub(specialists) as usize;
    let locked: Vec<_> = s
        .into_iter()
        .flat_map(|s| s.locked_tiles.iter())
        .copied()
        .filter(|p| *p != c.plot && workable.contains(p))
        .take(capacity)
        .collect();
    let open_slots = capacity - locked.len();
    if open_slots == 0 {
        return (locked, Vec::new());
    }
    let mut remaining: Vec<_> = workable
        .into_iter()
        .filter(|p| *p != c.plot && !locked.contains(p))
        .map(|plot| {
            let yields = crate::query::worked_plot_yields(rules, game, city, plot);
            RankedCitizenTile {
                score: focus_score(c.focus, yields),
                plot,
                yields: retain_yields(yields),
            }
        })
        .collect();
    remaining.sort_unstable_by_key(|tile| (std::cmp::Reverse(tile.score), tile.plot));
    remaining.truncate(open_slots);
    (locked, remaining)
}
pub fn assign_citizens(rules: &Ruleset, game: &mut Game, city: CityId) {
    let workable = crate::query::workable_plots_with_rules(rules, game, city);
    normalize_assignments(rules, game, city, &workable);
    let tiles = citizen_tiles_from_workable(rules, game, city, workable)
        .into_iter()
        .collect();
    if let Some(c) = game.cities.get_mut(city) {
        c.worked_plots = tiles;
    }
}
fn normalize_assignments(rules: &Ruleset, game: &mut Game, city: CityId, workable: &[PlotId]) {
    let Some(c) = game.cities.get(city) else {
        return;
    };
    let population = c.population;
    let center = c.plot;
    let slots: BTreeMap<_, _> = c
        .districts
        .iter()
        .map(|d| (*d, specialist_slots(rules, game, *d)))
        .collect();
    if let Some(s) = game.systems.city_economy.cities.get_mut(&city) {
        s.locked_tiles
            .retain(|p| *p != center && workable.contains(p));
        while s.locked_tiles.len() > population as usize {
            s.locked_tiles.pop_last();
        }
        let mut free = population - s.locked_tiles.len() as u32;
        s.specialists.retain(|d, n| {
            *n = (*n).min(slots.get(d).copied().unwrap_or(0)).min(free);
            free -= *n;
            *n > 0
        });
    }
}
/// Happiness is derived from the city's Amenity balance under Gathering Storm rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HappinessLevel {
    Ecstatic,
    Happy,
    Content,
    Displeased,
    Unhappy,
    Unrest,
    Revolt,
}

impl HappinessLevel {
    pub fn from_amenities(balance: i32) -> Self {
        match balance {
            5.. => Self::Ecstatic,
            3..=4 => Self::Happy,
            0..=2 => Self::Content,
            -2..=-1 => Self::Displeased,
            -4..=-3 => Self::Unhappy,
            -6..=-5 => Self::Unrest,
            ..=-7 => Self::Revolt,
        }
    }

    pub(crate) fn non_food_yield_percent(self) -> i32 {
        match self {
            Self::Ecstatic => 20,
            Self::Happy => 10,
            Self::Content => 0,
            Self::Displeased => -10,
            Self::Unhappy => -20,
            Self::Unrest => -30,
            Self::Revolt => -40,
        }
    }

    fn growth_percent(self) -> i32 {
        match self {
            Self::Ecstatic => 120,
            Self::Happy => 110,
            Self::Content => 100,
            Self::Displeased => 85,
            Self::Unhappy => 70,
            Self::Unrest | Self::Revolt => 0,
        }
    }
}

pub(crate) fn amenity_demand(population: u32) -> i32 {
    i32::try_from(population.div_ceil(2)).unwrap_or(i32::MAX)
}

/// Publicly documented standard-speed threshold 15+8*(pop-1)+(pop-1)^1.5 food.
pub fn growth_threshold(population: u32) -> i32 {
    standard_growth_threshold(population).min(i32::MAX as u128) as i32
}
fn standard_growth_threshold(population: u32) -> u128 {
    let n = u128::from(population.saturating_sub(1));
    let nonlinear = (n * n * n * 10_000).isqrt();
    1500 + 800 * n + nonlinear
}
/// Food required for the next citizen, in hundredths, at the saved Game Speed.
/// Scale the Standard fixed-point threshold, floor to hundredths, then clamp.
pub fn growth_threshold_for_game(game: &Game, population: u32) -> i32 {
    (standard_growth_threshold(population) * u128::from(crate::environment::speed_percent(game))
        / 100)
        .min(i32::MAX as u128) as i32
}
/// Half-housing improvements are counted together before rounding.
pub fn improvement_housing_hundredths(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    crate::query::housing::improvement_hundredths(rules, game, city)
}
pub fn housing_hundredths(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    crate::query::housing::hundredths(rules, game, city)
}
pub fn growth_percent(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let gap = i64::from(housing_hundredths(rules, game, city)) - i64::from(c.population) * 100;
    let housing = if gap <= -500 {
        0
    } else if gap < 100 {
        25
    } else if gap < 200 {
        50
    } else {
        100
    };
    let amenity = crate::query::happiness(rules, game, city).growth_percent();
    let bonus = crate::ordinary_content::growth_percent(rules, game, city)
        + crate::religion::population_growth_percent(game, city)
        + crate::diplomacy::growth_percent(game, city)
        + crate::diplomacy::citystate_growth_percent(game, city)
        + crate::congress::growth_percent(game, c.owner)
        + crate::culture::corporation_city_bonus(game, city, crate::culture::IndustryBonus::Growth);
    (i64::from(housing)
        * i64::from(amenity)
        * i64::from((100 + bonus).max(0))
        * i64::from((100 + crate::diplomacy::loyalty_growth_percent(game, city)).max(0))
        / 1_000_000)
        .min(i64::from(i32::MAX)) as i32
}

/// Food earned this turn minus consumption, in hundredths.
pub(crate) struct FoodBalance(i32);

impl FoodBalance {
    pub(crate) fn new(population: u32, food_yield: i32) -> Self {
        let surplus = i64::from(food_yield) - i64::from(population) * 200;
        Self(surplus.max(i64::from(i32::MIN)) as i32)
    }

    pub(crate) fn is_starving(&self) -> bool {
        self.0 < 0
    }
}

pub fn advance_growth(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    food_yield: i32,
) -> Vec<String> {
    let Some(c) = game.cities.get(city) else {
        return vec![];
    };
    let FoodBalance(surplus) = FoodBalance::new(c.population, food_yield);
    let amount = if surplus > 0 {
        (i64::from(surplus) * i64::from(growth_percent(rules, game, city)) / 100)
            .min(i32::MAX as i64) as i32
    } else {
        surplus
    };
    credit_food(rules, game, city, amount)
}

/// Apply net food directly, using the same food bank and growth as turn yields.
pub(crate) fn credit_food(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    amount: i32,
) -> Vec<String> {
    let threshold = growth_threshold_for_game(game, game.cities.get(city).unwrap().population);
    let c = game.cities.get_mut(city).unwrap();
    c.food = c.food.saturating_add(amount);
    let mut events = vec![];
    // One citizen per credit; retain overflow for subsequent growth.
    if amount > 0 && c.food >= threshold && c.population < i32::MAX as u32 {
        c.food -= threshold;
        c.population = c.population.saturating_add(1);
        events.push(format!("{} grew to {}", c.name, c.population));
    } else if c.food < 0 {
        if c.population > 1 {
            c.population -= 1;
            events.push(format!("{} starved", c.name));
        }
        c.food = 0;
    }
    assign_citizens(rules, game, city);
    events
}
/// Approximate Standard-speed Culture required for the next cultural claim.
pub fn border_culture_threshold(culture_tiles: u32) -> i32 {
    standard_border_culture_threshold(culture_tiles).min(i64::from(i32::MAX)) as i32
}

fn standard_border_culture_threshold(culture_tiles: u32) -> i64 {
    ((10.0 + (6.0 * f64::from(culture_tiles)).powf(1.3)) * 100.0).floor() as i64
}

/// Culture required for the next cultural claim, in hundredths, at the saved Game Speed.
pub fn border_culture_threshold_for_game(game: &Game, culture_tiles: u32) -> i32 {
    let standard = i128::from(standard_border_culture_threshold(culture_tiles));
    (standard * i128::from(crate::environment::speed_percent(game)) / 100).min(i128::from(i32::MAX))
        as i32
}

/// Shared deterministic approximation of the next culture-border tile.
pub fn next_border_tile(rules: &Ruleset, game: &Game, city: CityId) -> Option<PlotId> {
    let c = game.cities.get(city)?;
    let mut neighbors = [PlotId(0); 6];
    let mut frontier = BTreeSet::new();
    let mut best = None;
    for &source in &c.territory {
        if !game
            .board
            .get(source)
            .is_some_and(|tile| tile.owner == Some(c.owner))
        {
            continue;
        }
        for &plot in game.board.neighbors_into(source, &mut neighbors) {
            let Some(tile) = unclaimed_border_plot(game, plot) else {
                continue;
            };
            if !frontier.insert(plot) {
                continue;
            }
            let Some(distance) = game
                .board
                .distance(c.plot, plot)
                .filter(|distance| (1..=5).contains(distance))
            else {
                continue;
            };
            let resource = std::cmp::Reverse(tile.resource.is_some());
            // Yields only break ties on distance and resource presence.
            if best.is_some_and(|(d, r, _, _)| (d, r) < (distance, resource)) {
                continue;
            }
            let score = (
                distance,
                resource,
                std::cmp::Reverse(focus_score(
                    CitizenFocus::Balanced,
                    crate::query::tile_yields(rules, game, plot),
                )),
                plot,
            );
            best = Some(best.map_or(score, |previous| score.min(previous)));
        }
    }
    best.map(|(_, _, _, plot)| plot)
}
/// Free expansion shares ordinary culture-border placement and ownership hooks.
/// It consumes no culture or purchase investment and does not advance their costs.
pub fn grant_border_tiles(rules: &Ruleset, game: &mut Game, city: CityId, count: u32) {
    for _ in 0..count {
        let Some(plot) = next_border_tile(rules, game, city) else {
            break;
        };
        claim(rules, game, city, plot);
    }
    assign_citizens(rules, game, city);
}
/// Public progression formula; tile desirability is a documented simulator policy.
pub fn advance_borders(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    culture_yield: i32,
) -> Vec<String> {
    let Some(c) = game.cities.get(city) else {
        return vec![];
    };
    let owner = c.owner;
    if game
        .players
        .get(owner)
        .is_some_and(|p| p.kind == PlayerKind::CityState)
        || !crate::congress::border_growth_allowed(game, owner)
    {
        return vec![];
    }
    let percent = 100
        + crate::religion::border_growth_percent(game, owner)
        + crate::diplomacy::border_growth_percent(game, city);
    let increment = (i64::from(culture_yield.max(0)) * i64::from(percent.max(0)) / 100)
        .min(i32::MAX as i64) as i32;
    let s = game.systems.city_economy.cities.entry(city).or_default();
    s.border_culture = s.border_culture.saturating_add(increment);
    let mut events = vec![];
    loop {
        let s = city_state(game, city).unwrap();
        let needed = border_culture_threshold_for_game(game, s.culture_tiles);
        if s.border_culture < needed {
            break;
        }
        let next = next_border_tile(rules, game, city);
        let Some(plot) = next else {
            break;
        };
        let reward = claim(rules, game, city, plot);
        let s = game.systems.city_economy.cities.get_mut(&city).unwrap();
        s.border_culture -= needed;
        s.culture_tiles = s.culture_tiles.saturating_add(1);
        events.push(format!("City {} expanded to plot {}", city.0, plot.0));
        events.extend(reward);
    }
    assign_citizens(rules, game, city);
    events
}
pub fn research_progress_percent(rules: &Ruleset, player: &Player) -> i32 {
    let tech = player.technologies.len() as u64 * 100 / rules.technologies.len().max(1) as u64;
    let civic = player.civics.len() as u64 * 100 / rules.civics.len().max(1) as u64;
    tech.max(civic).min(100) as i32
}

fn tile_purchase_research_percent(
    rules: &Ruleset,
    p: &Player,
    start: crate::setup::StartEra,
) -> i32 {
    if start.is_ancient() || p.kind != crate::model::PlayerKind::Major {
        return research_progress_percent(rules, p);
    }
    use crate::research::ResearchKind;
    ResearchKind::ALL
        .into_iter()
        .map(|kind| {
            let defs = kind.definitions(rules);
            let completed = defs
                .iter()
                .filter(|(key, def)| def.era >= start.era() && kind.completed(p, key))
                .count();
            (completed as u64 * 100 / defs.len().max(1) as u64) as i32
        })
        .max()
        .unwrap_or(0)
}
/// Shared fresh production quote; physical district sites retain their placement cost.
pub fn district_cost(rules: &Ruleset, game: &Game, city: CityId, kind: &str) -> Option<i32> {
    crate::district_pricing::cost(rules, game, city, kind, false)
}
pub fn specialty_district_cap(population: u32) -> usize {
    (1 + population.saturating_sub(1) / 3) as usize
}
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let cities: Vec<_> = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == actor)
        .map(|(id, _)| id)
        .collect();
    for city in cities {
        assign_citizens(rules, game, city);
    }
    vec![]
}
pub fn on_round(_rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let live: BTreeSet<_> = game.cities.ids().collect();
    game.systems
        .city_economy
        .cities
        .retain(|id, _| live.contains(id));
    vec![]
}
pub fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (id, s) in &game.systems.city_economy.cities {
        let c = game
            .cities
            .get(*id)
            .ok_or("city economy references missing city")?;
        if s.border_culture < 0 {
            return Err("negative city border culture".into());
        }
        let workable = crate::query::workable_plots_with_rules(rules, game, *id);
        if s.locked_tiles
            .iter()
            .any(|p| *p == c.plot || !workable.contains(p))
        {
            return Err("invalid city tile lock".into());
        }
        if s.specialists
            .iter()
            .any(|(d, n)| !c.districts.contains(d) || *n > specialist_slots(rules, game, *d))
        {
            return Err("invalid city specialists".into());
        }
        if s.locked_tiles.len() as u64 + s.specialists.values().map(|n| u64::from(*n)).sum::<u64>()
            > u64::from(c.population)
        {
            return Err("city assigns more citizens than population".into());
        }
    }
    Ok(())
}

/// Reconcile citizen assignments after actions that change population or tile availability.
pub fn reconcile(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let live: BTreeSet<_> = game.cities.ids().collect();
    game.systems
        .city_economy
        .cities
        .retain(|id, _| live.contains(id));
    for id in live {
        assign_citizens(rules, game, id);
    }
    vec![]
}
