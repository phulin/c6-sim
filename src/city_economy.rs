//! Approximate city economy with explicit citizen policy and deterministic borders.
//! See `docs/city-economy.md` for city rules and approximations.
mod assignments;
pub(crate) mod policy;
mod reconciliation;
pub(crate) mod specialists;

use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) use assignments::{CityJobs, add_citizen_yields};
pub use assignments::{assign_citizens, citizen_tiles, specialist_yields};
pub use reconciliation::reconcile;
pub(crate) use reconciliation::{CitizenChanges, reconcile_changes};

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
    /// Exact district counts, including zero. Districts absent here use the city focus.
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
    ClearSpecialistAssignment {
        city: CityId,
        district: DistrictId,
    },
}
impl Command {
    pub(crate) fn city(&self) -> CityId {
        match *self {
            Self::BuyTile { city, .. }
            | Self::SwapTile { city, .. }
            | Self::LockTile { city, .. }
            | Self::AssignSpecialists { city, .. }
            | Self::ClearSpecialistAssignment { city, .. } => city,
        }
    }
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

const TILE_PURCHASE_RADIUS: u32 = 3;

pub fn eligible_border_tile(game: &Game, city: CityId, plot: PlotId, radius: u32) -> bool {
    game.cities
        .get(city)
        .and_then(|c| eligible_border_distance(game, c, plot, radius))
        .is_some()
}

fn eligible_border_distance(game: &Game, city: &City, plot: PlotId, radius: u32) -> Option<u32> {
    unclaimed_border_plot(game, plot)?;
    let distance = game.board.distance(city.plot, plot)?;
    ((1..=radius).contains(&distance)
        && game.board.neighbors(plot).iter().any(|n| {
            city.territory.contains(n)
                && game
                    .board
                    .get(*n)
                    .is_some_and(|p| p.owner == Some(city.owner))
        }))
    .then_some(distance)
}

fn unclaimed_border_plot(game: &Game, plot: PlotId) -> Option<&Plot> {
    game.board.get(plot).filter(|tile| {
        tile.owner.is_none()
            && tile.city.is_none()
            && tile.district.is_none()
            && tile.wonder.is_none()
    })
}

/// Tile purchase quote at the saved Game Speed, in hundredths of Gold.
pub fn tile_purchase_cost(rules: &Ruleset, game: &Game, city: CityId, plot: PlotId) -> Option<i32> {
    let c = game.cities.get(city)?;
    Some(tile_purchase_quote(rules, game, c, plot)?.cost)
}

#[derive(Clone, Copy)]
struct TilePurchaseOwnerFacts {
    progress_percent: i32,
    discount: i32,
    last_best_west: bool,
    speed: u32,
    gold: i32,
}

impl TilePurchaseOwnerFacts {
    fn read(rules: &Ruleset, game: &Game, owner: PlayerId) -> Option<Self> {
        let player = game.players.get(owner)?;
        if player.kind == PlayerKind::CityState {
            return None;
        }
        Some(Self {
            progress_percent: research_progress_percent(rules, player),
            discount: crate::ordinary_content::plot_purchase_discount(rules, game, owner),
            last_best_west: crate::civilization::traits::has(
                rules,
                player,
                crate::civilization::traits::Trait::LastBestWest,
            ),
            speed: crate::environment::speed_percent(game),
            gold: player.gold,
        })
    }

    fn quote(&self, distance: u32, terrain: Terrain) -> TilePurchaseQuote {
        let cost = tile_cost_at_speed(self.progress_percent, distance, self.discount, self.speed);
        TilePurchaseQuote {
            cost: if self.last_best_west && matches!(terrain, Terrain::Snow | Terrain::Tundra) {
                cost / 2
            } else {
                cost
            },
            gold: self.gold,
        }
    }
}

struct TilePurchaseQuote {
    cost: i32,
    gold: i32,
}

impl TilePurchaseQuote {
    fn affordable_cost(self) -> Option<i32> {
        (self.gold >= self.cost).then_some(self.cost)
    }
}

fn tile_purchase_quote(
    rules: &Ruleset,
    game: &Game,
    c: &City,
    plot: PlotId,
) -> Option<TilePurchaseQuote> {
    quote_border_lot(game, c, plot, || {
        TilePurchaseOwnerFacts::read(rules, game, c.owner)
    })
}

fn quote_border_lot(
    game: &Game,
    c: &City,
    plot: PlotId,
    owner: impl FnOnce() -> Option<TilePurchaseOwnerFacts>,
) -> Option<TilePurchaseQuote> {
    let distance = eligible_border_distance(game, c, plot, TILE_PURCHASE_RADIUS)?;
    Some(owner()?.quote(distance, game.board.get(plot)?.terrain))
}

fn tile_cost_at_speed(progress_percent: i32, distance: u32, discount: i32, speed: u32) -> i32 {
    let progress_factor = 100 + 4 * i128::from(progress_percent);
    let scaled_gold = 25 * i128::from(distance) * progress_factor * i128::from(speed) / 10_000;
    let gold = scaled_gold / 5 * 5;
    let discounted_hundredths = gold * (100 - i128::from(discount)).max(0);
    discounted_hundredths.min(i128::from(i32::MAX)) as i32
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
    let c = owned_city(game, actor, city)?;
    tile_purchase_quote(rules, game, c, plot)
        .ok_or("tile must be unowned, connected to this city and within three tiles")?
        .affordable_cost()
        .ok_or_else(|| "insufficient gold".into())
}

/// Bounded permissions for known lots adjacent to an owned city's territory.
/// Unknown and remote plots cannot be probed through this observation surface.
pub(crate) fn purchase_permissions(
    rules: &Ruleset,
    game: &Game,
    observation: &crate::visibility::Observation,
) -> BTreeMap<CityId, BTreeMap<PlotId, PurchaseAssessment>> {
    let actor = observation.player_id;
    let owner = std::cell::LazyCell::new(|| TilePurchaseOwnerFacts::read(rules, game, actor));
    observation
        .cities
        .iter()
        .filter_map(|(city, view)| {
            let c = view.owned.as_ref().filter(|c| c.owner == actor)?;
            let geometry = game.board.geometry();
            let authoritative_city = game.cities.get(*city).filter(|c| c.owner == actor);
            Some((
                *city,
                local_plots(geometry, c.plot, TILE_PURCHASE_RADIUS)
                    .into_iter()
                    .filter(|&plot| {
                        is_known_purchase_lot(geometry, c, plot, &observation.known_tiles)
                    })
                    .map(|plot| {
                        let cost = authoritative_city
                            .and_then(|c| quote_border_lot(game, c, plot, || *owner))
                            .and_then(TilePurchaseQuote::affordable_cost);
                        (plot, PurchaseAssessment { cost })
                    })
                    .collect(),
            ))
        })
        .collect()
}

fn is_known_purchase_lot(
    geometry: crate::hex::HexGeometry,
    city: &City,
    plot: PlotId,
    known: &BTreeMap<PlotId, Plot>,
) -> bool {
    let mut neighbors = [PlotId(0); 6];
    known.contains_key(&plot)
        && !city.territory.contains(&plot)
        && geometry
            .distance(city.plot, plot)
            .is_some_and(|d| (1..=TILE_PURCHASE_RADIUS).contains(&d))
        && geometry
            .neighbors_into(plot, &mut neighbors)
            .iter()
            .any(|p| city.territory.contains(p))
}

fn local_plots(geometry: crate::hex::HexGeometry, center: PlotId, radius: u32) -> BTreeSet<PlotId> {
    let Some(center) = geometry.hex(center) else {
        return BTreeSet::new();
    };
    let radius = radius as i32;
    (-radius..=radius)
        .flat_map(|dq| {
            ((-radius).max(-dq - radius)..=radius.min(-dq + radius)).filter_map(move |dr| {
                geometry.id_at(crate::hex::Hex {
                    q: center.q + dq,
                    r: center.r + dr,
                })
            })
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
    let mut donors = BTreeMap::new();
    let mut permissions = BTreeMap::new();
    for &city in &player.cities {
        let Ok(receiver) = owned_city(game, actor, city) else {
            continue;
        };
        for plot in local_plots(game.board.geometry(), receiver.plot, TILE_SWAP_RADIUS) {
            if let Some(donor) = swap_donor_if_permitted(game, city, receiver, plot, || {
                // Each contested local tile needs at most one membership search.
                *donors
                    .entry(plot)
                    .or_insert_with(|| tile_swap_donor(game, actor, plot))
            }) {
                permissions
                    .entry(city)
                    .or_insert_with(BTreeMap::new)
                    .insert(plot, donor);
            }
        }
    }
    permissions
}

fn swap_donor_if_permitted(
    game: &Game,
    city: CityId,
    receiver: &City,
    plot: PlotId,
    donor: impl FnOnce() -> Option<CityId>,
) -> Option<CityId> {
    let actor = receiver.owner;
    if receiver.territory.contains(&plot)
        || game
            .board
            .get(plot)
            .is_none_or(|tile| tile.owner != Some(actor))
    {
        return None;
    }
    let from_city = donor()?;
    validate_tile_swap(game, actor, from_city, city, plot)
        .is_ok()
        .then_some(from_city)
}

fn is_locked(state: Option<&CityState>, plot: PlotId) -> bool {
    state.is_some_and(|s| s.locked_tiles.contains(&plot))
}

fn committed_citizens(state: Option<&CityState>, except: Option<DistrictId>) -> u64 {
    state.map_or(0, |s| {
        s.locked_tiles.len() as u64
            + s.specialists
                .iter()
                .filter(|(district, _)| Some(**district) != except)
                .map(|(_, &count)| u64::from(count))
                .sum::<u64>()
    })
}

fn validate_lock_change(
    city: &City,
    state: Option<&CityState>,
    plot: PlotId,
    locked: bool,
) -> Result<(), &'static str> {
    if is_locked(state, plot) == locked {
        return Err("tile lock unchanged");
    }
    if locked && committed_citizens(state, None) >= u64::from(city.population) {
        return Err("all citizens already assigned");
    }
    Ok(())
}

fn validate_tile_lock(
    rules: &Ruleset,
    game: &Game,
    city: &City,
    state: Option<&CityState>,
    plot: PlotId,
    locked: bool,
) -> Result<(), &'static str> {
    if plot == city.plot || !crate::query::is_workable_plot_with_rules(rules, game, city, plot) {
        return Err("tile is not a workable citizen tile");
    }
    validate_lock_change(city, state, plot, locked)
}

fn specialist_assignment(state: Option<&CityState>, district: DistrictId) -> Option<u32> {
    state.and_then(|s| s.specialists.get(&district)).copied()
}

fn specialist_limit(
    city: &City,
    state: Option<&CityState>,
    district: DistrictId,
    slots: u32,
) -> Option<u32> {
    let other_citizens = committed_citizens(state, Some(district));
    u64::from(city.population)
        .checked_sub(other_citizens)
        .map(|available| (available as u32).min(slots))
}

pub(crate) fn validate_focus_change(city: &City, focus: CitizenFocus) -> Result<(), &'static str> {
    if city.focus == focus {
        return Err("focus unchanged");
    }
    Ok(())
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
    SpecialistAssignment {
        district: DistrictId,
        count: Option<u32>,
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
            validate_tile_lock(rules, game, c, city_state(game, city), plot, locked)?;
            (city, Operation::LockTile { plot, locked })
        }
        Command::AssignSpecialists {
            city,
            district,
            count,
        } => {
            let c = owned_city(game, actor, city)?;
            let slots = specialist_slots(rules, game, district);
            if !c.districts.contains(&district) || slots == 0 || count > slots {
                return Err("invalid district specialist assignment".into());
            }
            let s = city_state(game, city);
            if specialist_assignment(s, district) == Some(count) {
                return Err("specialist assignment unchanged".into());
            }
            if specialist_limit(c, s, district, slots).is_none_or(|limit| count > limit) {
                return Err("not enough citizens".into());
            }
            (
                city,
                Operation::SpecialistAssignment {
                    district,
                    count: Some(count),
                },
            )
        }
        Command::ClearSpecialistAssignment { city, district } => {
            let c = owned_city(game, actor, city)?;
            if !c.districts.contains(&district)
                || game.districts.get(district).is_none_or(|d| d.city != city)
            {
                return Err("invalid district specialist assignment".into());
            }
            if specialist_assignment(city_state(game, city), district).is_none() {
                return Err("specialists already assigned by city focus".into());
            }
            (
                city,
                Operation::SpecialistAssignment {
                    district,
                    count: None,
                },
            )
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
                if crate::environment::plot_has_renewable_improvement(game, plot) {
                    crate::environment::refresh_city_free_power(rules, game, from_city);
                    crate::environment::refresh_city_free_power(rules, game, city);
                }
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
            Operation::SpecialistAssignment { district, count } => {
                let s = game.systems.city_economy.cities.entry(city).or_default();
                if let Some(count) = count {
                    s.specialists.insert(district, count);
                } else {
                    s.specialists.remove(&district);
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
    if crate::environment::plot_has_renewable_improvement(game, plot) {
        crate::environment::refresh_city_free_power(rules, game, city);
    }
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
        for &district in &c.districts {
            let clear = Command::ClearSpecialistAssignment { city, district };
            if validate(rules, game, actor, &clear).is_ok() {
                out.push(clear);
            }
            let slots = specialist_slots(rules, game, district);
            if slots == 0 {
                continue;
            }
            for count in 0..=slots.min(c.population) {
                let command = Command::AssignSpecialists {
                    city,
                    district,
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
    specialists::jobs(rules, district).0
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
    growth_threshold_at_speed(population, 100)
}

fn growth_threshold_at_speed(population: u32, speed: u32) -> i32 {
    let n = u128::from(population.saturating_sub(1));
    let speed = u128::from(speed);
    let linear = (15 + 8 * n) * speed;
    let max_food = (i32::MAX / 100) as u128;
    if linear / 100 >= max_food {
        return (max_food * 100) as i32;
    }
    let nonlinear = (n * (n * speed).pow(2)).isqrt();
    let whole_food = ((linear + nonlinear) / 100).min(max_food);
    (whole_food * 100) as i32
}
/// Food required for the next citizen, in hundredths, at the saved Game Speed.
/// Apply Game Speed before rounding the threshold down to whole Food.
pub fn growth_threshold_for_game(game: &Game, population: u32) -> i32 {
    growth_threshold_at_speed(population, crate::environment::speed_percent(game))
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
    if amenity == 0 {
        return 0;
    }
    let bonus = crate::ordinary_content::growth_percent(rules, game, city)
        + crate::religion::population_growth_percent(game, city)
        + crate::diplomacy::growth_percent(game, city)
        + crate::diplomacy::citystate_growth_percent(game, city)
        + crate::congress::growth_percent(game, c.owner)
        + crate::culture::corporation_city_bonus(game, city, crate::culture::IndustryBonus::Growth);
    // Citizen Growth adds the Amenities and Other growth bonuses before applying Housing.
    let modified = (i64::from(amenity) + i64::from(bonus)).max(0);
    let loyalty = 100 + crate::diplomacy::loyalty_growth_percent(game, city);
    (modified * i64::from(housing) * i64::from(loyalty) / 10_000).min(i64::from(i32::MAX)) as i32
}

/// Food earned this turn minus consumption, in hundredths.
#[derive(Clone, Copy)]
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
    let events = settle_growth(
        rules,
        game,
        city,
        FoodBalance::new(c.population, food_yield),
    );
    assign_citizens(rules, game, city);
    events
}

pub(crate) fn settle_growth(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    FoodBalance(surplus): FoodBalance,
) -> Vec<String> {
    let amount = if surplus > 0 {
        (i64::from(surplus) * i64::from(growth_percent(rules, game, city)) / 100)
            .min(i32::MAX as i64) as i32
    } else {
        surplus
    };
    credit_food(game, city, amount)
}

pub(crate) fn credit_harvest_food(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    amount: i32,
) -> Vec<String> {
    let population = game.cities.get(city).unwrap().population;
    let events = credit_food(game, city, amount);
    assign_citizens(rules, game, city);
    let new_population = game.cities.get(city).unwrap().population;
    if new_population > population {
        // Harvest overflow stops one whole Food short of another citizen.
        let cap = (growth_threshold_for_game(game, new_population) - 100).max(0);
        let c = game.cities.get_mut(city).unwrap();
        c.food = c.food.min(cap);
    }
    events
}

fn credit_food(game: &mut Game, city: CityId, amount: i32) -> Vec<String> {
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

/// Preview the next culture-border tile without advancing the gameplay RNG.
pub fn next_border_tile(rules: &Ruleset, game: &Game, city: CityId) -> Option<PlotId> {
    select_border_tile(
        &border_tile_choices(rules, game, city),
        &mut game.rng.gameplay.clone(),
    )
}

fn select_border_tile(choices: &[PlotId], rng: &mut crate::rng::Rng) -> Option<PlotId> {
    match choices {
        [] => None,
        [plot] => Some(*plot),
        _ => Some(choices[rng.below(choices.len() as u32).unwrap() as usize]),
    }
}

fn border_tile_choices(rules: &Ruleset, game: &Game, city: CityId) -> Vec<PlotId> {
    let Some(c) = game.cities.get(city) else {
        return Vec::new();
    };
    let mut neighbors = [PlotId(0); 6];
    let mut frontier = BTreeSet::new();
    for &source in &c.territory {
        if !game
            .board
            .get(source)
            .is_some_and(|tile| tile.owner == Some(c.owner))
        {
            continue;
        }
        frontier.extend(game.board.neighbors_into(source, &mut neighbors));
    }
    let mut best_score = i64::MAX;
    let mut choices = Vec::new();
    for plot in frontier {
        let Some(tile) = unclaimed_border_plot(game, plot) else {
            continue;
        };
        let Some(distance) = game
            .board
            .distance(c.plot, plot)
            .filter(|d| (1..=5).contains(d))
        else {
            continue;
        };
        let score = border_tile_score(rules, game, c, plot, tile, distance);
        if score < best_score {
            best_score = score;
            choices.clear();
        }
        if score == best_score {
            choices.push(plot);
        }
    }
    choices
}

fn border_tile_score(
    rules: &Ruleset,
    game: &Game,
    city: &City,
    plot: PlotId,
    tile: &Plot,
    distance: u32,
) -> i64 {
    let resource_visible =
        |tile| crate::query::revealed_tile_resource(rules, game, city.owner, tile).is_some();
    let natural_wonder = |plot| crate::geography::natural_wonder_at(game, plot).is_some();
    let mut score = 200 * i64::from(distance);
    if resource_visible(tile) {
        score -= 105 * i64::from(distance <= 3);
    } else {
        score += 25 * i64::from(crate::query::is_water(tile));
        score += 100 * i64::from(distance > 3);
    }
    score -= 5 * i64::from(tile.improvement.is_some());
    score += 100 * i64::from(game.world.camps.contains_key(&plot));
    score -= 105 * i64::from(natural_wonder(plot));
    let mut neighbors = [PlotId(0); 6];
    let mut wonder_within_four = false;
    for &neighbor in game.board.neighbors_into(plot, &mut neighbors) {
        let adjacent = game.board.get(neighbor).unwrap();
        let wonder = natural_wonder(neighbor);
        if adjacent.owner.is_none() {
            score -= i64::from(resource_visible(adjacent));
            score -= i64::from(wonder);
        }
        wonder_within_four |= wonder
            && game
                .board
                .distance(city.plot, neighbor)
                .is_some_and(|d| d <= 4);
    }
    score -= i64::from(wonder_within_four);
    let yields = crate::query::tile_yields_for_actor(rules, game, city.owner, plot);
    let yield_total: i64 = [
        yields.food,
        yields.production,
        yields.gold,
        yields.science,
        yields.culture,
        yields.faith,
    ]
    .into_iter()
    .map(i64::from)
    .sum();
    score * 100 - yield_total
}
/// Free expansion shares ordinary culture-border placement and ownership hooks.
/// It consumes no culture or purchase investment and does not advance their costs.
pub fn grant_border_tiles(rules: &Ruleset, game: &mut Game, city: CityId, count: u32) {
    for _ in 0..count {
        let choices = border_tile_choices(rules, game, city);
        let Some(plot) = select_border_tile(&choices, &mut game.rng.gameplay) else {
            break;
        };
        claim(rules, game, city, plot);
    }
    assign_citizens(rules, game, city);
}
/// Accrue Culture and claim each newly earned border tile.
pub fn advance_borders(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    culture_yield: i32,
) -> Vec<String> {
    let events = settle_borders(rules, game, city, culture_yield);
    assign_citizens(rules, game, city);
    events
}

pub(crate) fn settle_borders(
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
        let choices = border_tile_choices(rules, game, city);
        let next = select_border_tile(&choices, &mut game.rng.gameplay);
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
    events
}
pub fn research_progress_percent(rules: &Ruleset, player: &Player) -> i32 {
    let tech = player.technologies.len() as u64 * 100 / rules.technologies.len().max(1) as u64;
    let civic = player.civics.len() as u64 * 100 / rules.civics.len().max(1) as u64;
    tech.max(civic).min(100) as i32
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
