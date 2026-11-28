//! Approximate city economy with explicit citizen policy and deterministic borders.
//! See `docs/city-economy.md` for city rules and approximations.
use crate::model::DistrictKind;
mod assignments;
pub(crate) mod policy;
mod reconciliation;
pub(crate) mod specialists;

use crate::{
    diplomacy::border_expulsion::{AccessLoss, relocate},
    hex::{Hex, HexGeometry},
    ids::*,
    model::{improvement_ownership, *},
    rules::Ruleset,
    yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) use assignments::{
    CityJobs, add_citizen_yields, assigned_specialists, population_changed, stock_city_plots,
    uses_stored_workforce,
};
pub use assignments::{assign_citizens, citizen_tiles, specialist_yields};
pub use reconciliation::reconcile;
pub(crate) use reconciliation::{CitizenChanges, initialize_workforces, reconcile_changes};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub cities: BTreeMap<CityId, CityState>,
}

/// Local border progress in units of 1/256 Culture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BorderCulture {
    raw_q8: i64,
}

impl BorderCulture {
    const UNITS_PER_CULTURE: i64 = 256;

    pub const fn from_raw_q8(raw_q8: i64) -> Self {
        Self { raw_q8 }
    }

    /// Convert hundredths of Culture to Q8, truncating toward zero.
    pub fn from_hundredths(hundredths: i32) -> Self {
        Self::from_raw_q8(i64::from(hundredths) * Self::UNITS_PER_CULTURE / 100)
    }

    pub const fn raw_q8(self) -> i64 {
        self.raw_q8
    }
}

impl<'de> Deserialize<'de> for BorderCulture {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum SavedBank {
            Exact { raw_q8: i64 },
            LegacyHundredths(i32),
        }
        Ok(match SavedBank::deserialize(deserializer)? {
            SavedBank::Exact { raw_q8 } => Self::from_raw_q8(raw_q8),
            SavedBank::LegacyHundredths(hundredths) => Self::from_hundredths(hundredths),
        })
    }
}

/// Stored city Food in units of 1/256 Food.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct FoodBank {
    raw_q8: i32,
}

impl FoodBank {
    const UNITS_PER_FOOD: i32 = 256;

    pub const fn from_raw_q8(raw_q8: i32) -> Self {
        Self { raw_q8 }
    }

    /// Convert hundredths of Food to Q8, truncating toward zero and clamping extreme inputs.
    pub fn from_hundredths(hundredths: i32) -> Self {
        Self::from_raw_q8(
            (i64::from(hundredths) * i64::from(Self::UNITS_PER_FOOD) / 100)
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        )
    }

    pub const fn raw_q8(self) -> i32 {
        self.raw_q8
    }

    pub(crate) fn add_reward(&mut self, amount: i32) {
        self.raw_q8 = self
            .raw_q8
            .saturating_add(Self::from_hundredths(amount).raw_q8());
    }

    pub(crate) fn halved(self) -> Self {
        Self::from_raw_q8(self.raw_q8.max(0) / 2)
    }
}

impl<'de> Deserialize<'de> for FoodBank {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum SavedBank {
            Exact { raw_q8: i32 },
            LegacyHundredths(i32),
        }
        Ok(match SavedBank::deserialize(deserializer)? {
            SavedBank::Exact { raw_q8 } => Self::from_raw_q8(raw_q8),
            SavedBank::LegacyHundredths(hundredths) => Self::from_hundredths(hundredths),
        })
    }
}

/// Stock citizen counts that cannot be represented by the worked terrain and city locks.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Workforce {
    pub ordinary_specialists: BTreeMap<DistrictId, u32>,
    pub unassigned: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CityState {
    /// Local Culture bank, independent of empire civic progress.
    pub border_culture: BorderCulture,
    /// Completed natural Culture expansions.
    pub culture_tiles: u32,
    /// Stock Culture border nomination saved by the city's last activation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_border_tile: Option<PlotId>,
    pub purchased_tiles: u32,
    pub locked_tiles: BTreeSet<PlotId>,
    /// Forced district workers in stock rules. A zero opts out of automatic work.
    /// Authored rules treat entries as exact assignments.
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

fn clear_border_nomination(game: &mut Game, city: CityId) {
    if let Some(state) = game.systems.city_economy.cities.get_mut(&city) {
        state.next_border_tile = None;
    }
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
    let mut neighbors = [PlotId(0); 6];
    ((1..=radius).contains(&distance)
        && touches_city(game, city, game.board.neighbors_into(plot, &mut neighbors)))
    .then_some(distance)
}

fn touches_city(game: &Game, city: &City, neighbors: &[PlotId]) -> bool {
    neighbors.iter().any(|&plot| {
        city.territory.contains(&plot)
            && game
                .board
                .get(plot)
                .is_some_and(|tile| tile.owner == Some(city.owner))
    })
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
    fn allows_kind(kind: PlayerKind) -> bool {
        kind != PlayerKind::CityState
    }

    fn read(rules: &Ruleset, game: &Game, owner: PlayerId) -> Option<Self> {
        let player = game.players.get(owner)?;
        if !Self::allows_kind(player.kind) {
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
            gold: player.gold.cents(),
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

fn uses_stock_tile_swaps(rules: &Ruleset) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
}

/// Older territory can contain overlaps without identifying the owning city.
fn unique_territory_city(game: &Game, actor: PlayerId, plot: PlotId) -> Option<CityId> {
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
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    receiver: &City,
    plot: PlotId,
    requested_donor: Option<CityId>,
    observer: Option<&Player>,
) -> Result<CityId, &'static str> {
    let stock = uses_stock_tile_swaps(rules);
    let actor = receiver.owner;
    if receiver.territory.contains(&plot) {
        return Err("tile must belong to the other city");
    }
    if game
        .board
        .distance(receiver.plot, plot)
        .is_none_or(|d| d > TILE_SWAP_RADIUS)
    {
        return Err("tile must be within three tiles of the receiving City Center");
    }
    let tile = game
        .board
        .get(plot)
        .filter(|tile| tile.owner == Some(actor))
        .ok_or("tile is not owned by actor")?;
    let from_city = unique_territory_city(game, actor, plot)
        .filter(|donor| requested_donor.is_none_or(|id| id == *donor))
        .ok_or("tile must belong exclusively to the source city")?;
    let donor = game.cities.get(from_city).unwrap();
    if stock && game.systems.pending_captures.contains_key(&from_city) {
        return Err("cannot swap a tile from a city awaiting a capture decision");
    }
    if donor.occupied {
        return Err("cannot swap a tile from an occupied city");
    }
    if !stock && game.board.distance(donor.plot, plot).is_none_or(|d| d <= 1) {
        return Err("cannot swap a City Center or its first-ring tiles");
    }
    let protected = if stock {
        tile.city.is_some()
            || tile.district.is_some()
            || tile.wonder.is_some()
            || crate::production::wonder_site_reserved(game, plot)
            || tile.improvement.as_ref().is_some_and(|improvement| {
                let kind = improvement.kind.as_str();
                rules
                    .improvements
                    .get(kind)
                    .is_some_and(|def| def.one_per_city)
                    || (game.systems.culture.corporations.enabled
                        && matches!(kind, "industry" | "corporation"))
            })
    } else {
        crate::lifecycle::plot_anchors_city(game, plot, tile)
    };
    if protected {
        return Err("cannot swap a protected tile or construction site");
    }
    let mut neighbors = [PlotId(0); 6];
    let mut borders_receiver = false;
    for &neighbor in game.board.neighbors_into(plot, &mut neighbors) {
        let Some(adjacent) = game.board.get(neighbor) else {
            continue;
        };
        if stock
            && observer.is_none_or(|player| player.visible.contains(&neighbor))
            && adjacent.city.is_some_and(|center| center != city)
        {
            return Err("tile borders another City Center");
        }
        if !borders_receiver
            && receiver.territory.contains(&neighbor)
            && adjacent.owner == Some(actor)
        {
            borders_receiver = !stock || unique_territory_city(game, actor, neighbor) == Some(city);
        }
    }
    if !borders_receiver {
        return Err("tile must border the receiving city's territory");
    }
    Ok(from_city)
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

fn validate_focus_change(
    rules: &Ruleset,
    city: &City,
    focus: CitizenFocus,
) -> Result<(), &'static str> {
    if city.focus.preferences() == focus.preferences() {
        return Err("focus unchanged");
    }
    if matches!(focus, CitizenFocus::Preferences(_)) {
        if !uses_stored_workforce(rules) {
            return Err("independent citizen yield preferences require stock rules");
        }
        if !CitizenFocus::YIELD_PRESETS
            .into_iter()
            .any(|(channel, _)| city.focus.cycle(channel) == focus)
        {
            return Err("citizen focus must cycle one yield preference");
        }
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
    SetFocus(CitizenFocus),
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

pub(crate) fn prepare_focus(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    focus: CitizenFocus,
) -> Result<Plan, String> {
    let owned = owned_city(game, actor, city).map_err(|_| "city is not owned")?;
    validate_focus_change(rules, owned, focus)?;
    Ok(Plan {
        city,
        operation: Operation::SetFocus(focus),
    })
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
            let receiver = owned_city(game, actor, city)?;
            validate_tile_swap(rules, game, city, receiver, plot, Some(from_city), None)?;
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
        let mut events = match operation {
            Operation::SetFocus(_) => Vec::new(),
            _ => vec!["City economy decision applied".into()],
        };
        match operation {
            Operation::SetFocus(focus) => game.cities.get_mut(city).unwrap().focus = focus,
            Operation::BuyTile { actor, plot, cost } => {
                game.players.get_mut(actor).unwrap().gold.spend_cents(cost);
                annex_plot(rules, game, city, plot, &mut events);
                let s = game.systems.city_economy.cities.entry(city).or_default();
                s.purchased_tiles = s.purchased_tiles.saturating_add(1);
                crate::research_boosts::improvement_repaired_or_purchased(rules, game, plot);
            }
            Operation::SwapTile { from_city, plot } => {
                let has_renewable = crate::environment::plot_has_renewable_improvement(game, plot);
                game.cities
                    .get_mut(from_city)
                    .unwrap()
                    .territory
                    .remove(&plot);
                let stock = uses_stock_tile_swaps(rules);
                if stock {
                    annex_plot(rules, game, city, plot, &mut events);
                    assign_citizens(rules, game, city);
                } else {
                    game.cities.get_mut(city).unwrap().territory.insert(plot);
                }
                if has_renewable {
                    crate::environment::refresh_city_free_power(rules, game, from_city);
                    if !stock {
                        crate::environment::refresh_city_free_power(rules, game, city);
                    }
                }
                assign_citizens(rules, game, from_city);
                if stock {
                    return events;
                }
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
pub(crate) fn annex_plot(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    events: &mut Vec<String>,
) {
    let (owner, unowned) = annex_claim(rules, game, city, plot);
    if rules.id == crate::content::STOCK_RULESET_ID {
        relocate(rules, game, AccessLoss::PlotAnnexation(plot), events);
    }
    events.extend(activate_claim(rules, game, city, plot, owner, unowned));
}

pub(crate) fn claim_founding_plot(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    events: &mut Vec<String>,
) {
    let (owner, unowned) = annex_claim(rules, game, city, plot);
    relocate(
        rules,
        game,
        AccessLoss::CityFounding {
            plot,
            center: false,
        },
        events,
    );
    events.extend(activate_claim(rules, game, city, plot, owner, unowned));
}

fn claim_plot(rules: &Ruleset, game: &mut Game, city: CityId, plot: PlotId) -> (PlayerId, bool) {
    let c = game.cities.get_mut(city).unwrap();
    c.territory.insert(plot);
    let owner = c.owner;
    let unowned = game.board.get(plot).unwrap().owner.is_none();
    crate::lifecycle::set_plot_owner(game, plot, Some(owner));
    if rules.id == crate::content::STOCK_RULESET_ID {
        clear_border_nomination(game, city);
    }
    (owner, unowned)
}

fn annex_claim(rules: &Ruleset, game: &mut Game, city: CityId, plot: PlotId) -> (PlayerId, bool) {
    let (owner, unowned) = claim_plot(rules, game, city, plot);
    // All installed base Gathering Storm improvements are capturable on annexation.
    if rules.id == crate::content::STOCK_RULESET_ID
        && game.board.get(plot).unwrap().improvement.is_some()
        && game.improvement_owner(plot) != Some(owner)
        && let Some(improvement) = improvement_ownership::remove_with_callbacks(rules, game, plot)
        && rules.improvements.contains_key(improvement.kind.as_str())
    {
        improvement_ownership::recreate_transferred(
            rules,
            game,
            plot,
            owner,
            improvement,
            improvement_ownership::Recreation::Annex,
        );
    }
    (owner, unowned)
}

fn activate_claim(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    owner: PlayerId,
    unowned: bool,
) -> Option<String> {
    if crate::environment::plot_has_renewable_improvement(game, plot) {
        crate::environment::refresh_city_free_power(rules, game, city);
    }
    crate::npc::remove_camp(game, plot);
    unowned
        .then(|| collect_claim_reward(rules, game, owner, plot))
        .flatten()
}

/// Resolve sites after a neutral plot joins the city's territory.
pub(crate) fn collect_claim_reward(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    plot: PlotId,
) -> Option<String> {
    crate::environment::collect_meteor_site(rules, game, owner, plot).or_else(|| {
        crate::npc::collect_claimed_village(rules, game, owner, plot).map(|reward| match reward {
            crate::npc::Reward::StrategicResources => {
                "Tribal Village reward: Strategic Resources".into()
            }
            _ => format!("Tribal village reward: {reward:?}"),
        })
    })
}
/// Builder actions can refresh the city that can work the changed plot.
pub(crate) fn builder_plot_changed(rules: &Ruleset, game: &mut Game, plot: PlotId) {
    if !uses_stored_workforce(rules) {
        return;
    }
    crate::resources::note_luxury_plot_change(game, plot);
    crate::resources::reconcile_luxury_amenities(rules, game);
    let owner = game.board.get(plot).and_then(|tile| tile.owner);
    let city = game.cities.iter().find_map(|(id, c)| {
        (Some(c.owner) == owner
            && (c.worked_plots.contains(&plot)
                || crate::query::is_workable_plot_with_rules(rules, game, c, plot)))
        .then_some(id)
    });
    if let Some(city) = city {
        assign_citizens(rules, game, city);
    }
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

fn authored_focus_score(focus: CitizenFocus, y: Yields) -> i64 {
    let food = i64::from(y.food);
    let production = i64::from(y.production);
    match focus {
        CitizenFocus::Balanced | CitizenFocus::Preferences(_) => {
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

    fn growth_bonus_percent(self) -> i32 {
        match self {
            Self::Ecstatic => 20,
            Self::Happy => 10,
            Self::Content => 0,
            Self::Displeased => -15,
            Self::Unhappy => -30,
            Self::Unrest | Self::Revolt => -100,
        }
    }
}

pub(crate) fn amenity_demand(population: u32) -> i32 {
    i32::try_from(population.div_ceil(2)).unwrap_or(i32::MAX)
}

/// Standard-speed Food required for the next citizen, in hundredths.
pub fn growth_threshold(population: u32) -> i32 {
    growth_threshold_at_speed(population, 100)
}

fn growth_threshold_at_speed(population: u32, speed: u32) -> i32 {
    let whole_food = growth_threshold_q8(population, speed) / FoodBank::UNITS_PER_FOOD;
    whole_food * 100
}

pub(crate) fn growth_threshold_q8(population: u32, speed: u32) -> i32 {
    let n = population.saturating_sub(1);
    let unit = i128::from(FoodBank::UNITS_PER_FOOD);
    let linear = (15 + 8 * i128::from(n)) * unit;
    let nonlinear = ((n as f32).powf(1.5) * FoodBank::UNITS_PER_FOOD as f32) as i128;
    let whole_food = (linear + nonlinear) * i128::from(speed) / (100 * unit);
    // Keep the threshold representable for authored populations far above stock play.
    (whole_food.min(i128::from(i32::MAX) / unit) * unit) as i32
}

/// Food required for the next citizen, in hundredths, at the saved Game Speed.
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
/// Nominal whole-percent estimate of how much positive Food surplus contributes to growth.
pub fn growth_percent(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(city_data) = game.cities.get(city) else {
        return 0;
    };
    let factors = GrowthFactors::new(rules, game, city, city_data);
    let base = (100 + i128::from(factors.amenities) + i128::from(factors.other_percent)).max(0);
    let unit = i128::from(FoodBank::UNITS_PER_FOOD);
    (base * i128::from(factors.housing) * i128::from(factors.loyalty) / (unit * unit))
        .min(i128::from(i32::MAX)) as i32
}

pub(crate) fn growth_multiplier_q8(rules: &Ruleset, game: &Game, city: CityId, data: &City) -> i32 {
    GrowthFactors::new(rules, game, city, data).apply(FoodBank::UNITS_PER_FOOD)
}

struct GrowthFactors {
    housing: i32,
    amenities: i32,
    other_percent: i64,
    other_q8: i32,
    loyalty: i32,
}

impl GrowthFactors {
    fn new(rules: &Ruleset, game: &Game, city: CityId, city_data: &City) -> Self {
        let spare_housing =
            i64::from(crate::query::housing(rules, game, city)) - i64::from(city_data.population);
        let housing = match spare_housing {
            ..=-5 => 0,
            -4..=0 => 64,
            1 => 128,
            _ => 256,
        };
        let amenities = crate::query::happiness(rules, game, city).growth_bonus_percent();
        use crate::setup::StartEra;
        let starting_era = match game.world.start_era {
            StartEra::Ancient => 0,
            StartEra::Classical | StartEra::Medieval => 10,
            StartEra::Renaissance | StartEra::Industrial => 20,
            StartEra::Modern | StartEra::Atomic => 30,
            StartEra::Information => 40,
        };
        let other = crate::ordinary_content::growth_bonuses(rules, game, city)
            .chain([
                starting_era,
                crate::religion::population_growth_percent(game, city),
                crate::diplomacy::growth_percent(game, city),
                crate::diplomacy::citystate_growth_percent(game, city),
            ])
            .chain(crate::congress::growth_bonuses(game, city_data.owner))
            .chain(crate::culture::corporation_city_bonuses(
                game,
                city,
                crate::culture::IndustryBonus::Growth,
            ));
        let (other_percent, other_q8) = other.fold((0i64, 0i32), |(percent, raw), bonus| {
            let bonus_q8 = (bonus as f32 * 0.01 * FoodBank::UNITS_PER_FOOD as f32).floor() as i32;
            (
                percent.saturating_add(i64::from(bonus)),
                raw.wrapping_add(bonus_q8),
            )
        });
        let loyalty = (100 + crate::diplomacy::loyalty_growth_percent(game, city))
            * FoodBank::UNITS_PER_FOOD
            / 100;
        Self {
            housing,
            amenities,
            other_percent,
            other_q8,
            loyalty,
        }
    }

    fn apply(&self, surplus_q8: i32) -> i32 {
        let unit = FoodBank::UNITS_PER_FOOD;
        let amenity_q8 = self.amenities * unit / 100;
        let base = (unit + amenity_q8).wrapping_add(self.other_q8).max(0);
        let multiply = |a, b| ((i64::from(a) * i64::from(b)) >> 8) as i32;
        let after_housing = multiply(base, self.housing);
        let after_loyalty = multiply(after_housing, self.loyalty);
        multiply(after_loyalty, surplus_q8)
    }
}

/// Food earned this turn minus consumption, in units of 1/256 Food.
#[derive(Clone, Copy)]
pub(crate) struct FoodBalance(i32);

impl FoodBalance {
    pub(crate) fn new(population: u32, food_yield: i32) -> Self {
        let gross = FoodBank::from_hundredths(food_yield).raw_q8();
        let consumed = i64::from(population) * 2 * i64::from(FoodBank::UNITS_PER_FOOD);
        Self((i64::from(gross) - consumed).max(i64::from(i32::MIN)) as i32)
    }

    pub(crate) fn is_starving(&self) -> bool {
        self.0 < 0
    }

    pub(crate) fn raw_q8(self) -> i32 {
        self.0
    }

    fn whole_food_needed(self) -> i64 {
        i64::from(-self.0.div_euclid(FoodBank::UNITS_PER_FOOD)).max(0)
    }
}

pub(crate) fn settle_stock_city_state_growth_focus(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
) {
    let player = game.players.get(actor).expect("settling player exists");
    if !uses_stored_workforce(rules) || player.kind != PlayerKind::CityState {
        return;
    }
    for city in player.cities.clone() {
        // The City-State's Settler founds its city after the opening city pass.
        let Some(data) = game.cities.get(city).filter(|city| city.owner == actor) else {
            continue;
        };
        if data.founder == actor && data.founded_turn == game.turn {
            continue;
        }
        let food = crate::query::city_yields(rules, game, city).food;
        let surplus = FoodBalance::new(data.population, food);
        let favor_food = surplus.0 < FoodBank::UNITS_PER_FOOD
            && i64::from(crate::query::housing(rules, game, city)) > i64::from(data.population);
        let mut preferences = data.focus.preferences();
        if favor_food == (preferences.food == YieldPreference::Favored) {
            continue;
        }
        preferences.food = if favor_food {
            YieldPreference::Favored
        } else {
            YieldPreference::Neutral
        };
        game.cities.get_mut(city).unwrap().focus = preferences.into();
        assign_citizens(rules, game, city);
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
    if !uses_stored_workforce(rules) {
        assign_citizens(rules, game, city);
    }
    events
}

pub(crate) fn settle_growth(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    FoodBalance(surplus): FoodBalance,
) -> Vec<String> {
    let amount = if surplus > 0 {
        let Some(city_data) = game.cities.get(city) else {
            return vec![];
        };
        GrowthFactors::new(rules, game, city, city_data).apply(surplus)
    } else {
        surplus
    };
    credit_food(rules, game, city, amount)
}

pub(crate) fn credit_harvest_food(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    amount: i32,
) -> Vec<String> {
    let events = credit_food(
        rules,
        game,
        city,
        FoodBank::from_hundredths(amount).raw_q8(),
    );
    if !uses_stored_workforce(rules) {
        assign_citizens(rules, game, city);
    }
    events
}

fn credit_food(rules: &Ruleset, game: &mut Game, city: CityId, amount_q8: i32) -> Vec<String> {
    let speed = crate::environment::speed_percent(game);
    let Some(c) = game.cities.get_mut(city) else {
        return vec![];
    };
    let previous = c.population;
    let bank = c.food.raw_q8().wrapping_add(amount_q8);
    let threshold = growth_threshold_q8(c.population, speed);
    let mut events = vec![];
    c.food = FoodBank::from_raw_q8(if bank >= threshold && c.population < i32::MAX as u32 {
        c.population += 1;
        events.push(format!("{} grew to {}", c.name, c.population));
        let remainder = bank - threshold;
        let next = growth_threshold_q8(c.population, speed);
        if remainder > next {
            next.saturating_sub(FoodBank::UNITS_PER_FOOD).max(0)
        } else {
            remainder
        }
    } else if bank < 0 {
        if c.population > 1 {
            c.population -= 1;
            events.push(format!("{} starved", c.name));
            // The smaller population's threshold is reduced by this entire credit.
            growth_threshold_q8(c.population, speed)
                .wrapping_add(amount_q8)
                .max(0)
        } else {
            0
        }
    } else {
        bank
    });
    if uses_stored_workforce(rules) {
        population_changed(rules, game, city, previous);
    }
    events
}
/// Standard-speed Culture required for the next cultural claim, in hundredths.
pub fn border_culture_threshold(culture_tiles: u32) -> i32 {
    border_culture_threshold_in_hundredths(culture_tiles, 100)
}

fn border_culture_whole_threshold(culture_tiles: u32, speed_percent: u32) -> i128 {
    // The stock exponent is stored as a float and promoted for the power calculation.
    let standard = 10 + (6.0 * f64::from(culture_tiles)).powf(f64::from(1.3_f32)) as i64;
    i128::from(standard) * i128::from(speed_percent) / 100
}

fn border_culture_threshold_in_hundredths(culture_tiles: u32, speed_percent: u32) -> i32 {
    (border_culture_whole_threshold(culture_tiles, speed_percent) * 100).min(i128::from(i32::MAX))
        as i32
}

/// Culture required for the next cultural claim, in hundredths, at the saved Game Speed.
pub fn border_culture_threshold_for_game(game: &Game, culture_tiles: u32) -> i32 {
    border_culture_threshold_in_hundredths(culture_tiles, crate::environment::speed_percent(game))
}

/// Read the saved stock Culture border nomination or preview an authored border pick.
/// A stock nomination can remain saved after another city acquires the plot.
pub fn next_border_tile(rules: &Ruleset, game: &Game, city: CityId) -> Option<PlotId> {
    if rules.id == crate::content::STOCK_RULESET_ID {
        game.cities.get(city)?;
        return city_state(game, city)?
            .next_border_tile
            .filter(|&plot| game.board.get(plot).is_some());
    }
    select_border_tile(
        rules,
        &border_tile_choices(rules, game, city),
        &mut game.rng.gameplay.clone(),
    )
}

fn select_border_tile(
    rules: &Ruleset,
    choices: &[PlotId],
    rng: &mut crate::rng::Rng,
) -> Option<PlotId> {
    if choices.is_empty() {
        return None;
    }
    let index = if rules.id == crate::content::STOCK_RULESET_ID {
        rng.native_below(choices.len() as u16)
    } else {
        rng.below(choices.len() as u32)?
    } as usize;
    Some(choices[index])
}

pub(crate) fn draw_border_tile(rules: &Ruleset, game: &mut Game, city: CityId) -> Option<PlotId> {
    let choices = border_tile_choices(rules, game, city);
    select_border_tile(rules, &choices, &mut game.rng.gameplay)
}

fn border_tile_choices(rules: &Ruleset, game: &Game, city: CityId) -> Vec<PlotId> {
    let Some(c) = game.cities.get(city) else {
        return Vec::new();
    };
    if rules.id == crate::content::STOCK_RULESET_ID {
        return stock_border_tile_choices(rules, game, c);
    }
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
        let adjacent = game.board.neighbors_into(plot, &mut neighbors);
        let score = border_tile_score(rules, game, c, plot, tile, distance, adjacent, false);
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

const STOCK_BORDER_RADIUS: i32 = 5;

fn stock_border_frontier(
    board: &crate::hex::Board,
    geometry: HexGeometry,
    city: &City,
    origin: Hex,
) -> [u16; (2 * STOCK_BORDER_RADIUS + 1) as usize] {
    const RADIUS: i32 = STOCK_BORDER_RADIUS;
    const SOURCE_RADIUS: i64 = (RADIUS + 1) as i64;
    // Each axial q offset has one bit per r offset in the search radius.
    let mut frontier = [0; (2 * RADIUS + 1) as usize];
    for &plot in &city.territory {
        let Some(source) = board
            .get(plot)
            .filter(|tile| tile.owner == Some(city.owner))
            .and_then(|_| geometry.hex(plot))
        else {
            continue;
        };
        let mut q = i64::from(source.q) - i64::from(origin.q);
        let r = source.r - origin.r;
        if board.wrap_x && q.abs() > SOURCE_RADIUS {
            q -= q.signum() * i64::from(board.width);
        }
        if q.abs()
            .max(i64::from(r).abs())
            .max((q + i64::from(r)).abs())
            > SOURCE_RADIUS
        {
            continue;
        }
        for direction in Hex::DIRECTIONS {
            let q = q as i32 + direction.q;
            let r = r + direction.r;
            if q.abs().max(r.abs()).max((q + r).abs()) <= RADIUS {
                frontier[(q + RADIUS) as usize] |= 1 << (r + RADIUS);
            }
        }
    }
    frontier
}

fn stock_border_tile_choices(rules: &Ruleset, game: &Game, city: &City) -> Vec<PlotId> {
    const RADIUS: i32 = STOCK_BORDER_RADIUS;
    let board = &game.board;
    let geometry = board.geometry();
    let Some(origin) = board.get(city.plot).and_then(|_| geometry.hex(city.plot)) else {
        return Vec::new();
    };
    // A wrapped image lies outside the search radius when the width exceeds its diameter.
    let use_offset_distance = !board.wrap_x || board.width > 2 * RADIUS as u32;
    // A plot bordering a candidate may be six steps away. On narrow wrapped
    // boards there can be multiple source images, so keep the full axial scan.
    let frontier = (!board.wrap_x || board.width > 2 * (RADIUS + 1) as u32)
        .then(|| stock_border_frontier(board, geometry, city, origin));
    let mut neighbors = [PlotId(0); 6];
    let mut best_score = i64::MAX;
    let mut choices = Vec::new();
    for dq in -RADIUS..=RADIUS {
        let mut candidates = frontier.as_ref().map_or_else(
            || {
                let first = (-RADIUS).max(-dq - RADIUS);
                let last = RADIUS.min(-dq + RADIUS);
                ((1_u16 << (last - first + 1)) - 1) << (first + RADIUS)
            },
            |rows| rows[(dq + RADIUS) as usize],
        );
        // Visit increasing axial offsets to preserve the order of tied plots.
        while candidates != 0 {
            let dr = candidates.trailing_zeros() as i32 - RADIUS;
            candidates &= candidates - 1;
            let hex = Hex {
                q: origin.q + dq,
                r: origin.r + dr,
            };
            let Some(plot) = geometry.id_at(hex) else {
                continue;
            };
            let Some(tile) = unclaimed_border_plot(game, plot) else {
                continue;
            };
            let adjacent = board.neighbors_into(plot, &mut neighbors);
            if frontier.is_none() && !touches_city(game, city, adjacent) {
                continue;
            }
            let distance = if use_offset_distance {
                dq.abs().max(dr.abs()).max((dq + dr).abs()) as u32
            } else {
                geometry
                    .distance(city.plot, plot)
                    .expect("board plots have coordinates")
            };
            if !(1..=RADIUS as u32).contains(&distance) {
                continue;
            }
            let score = border_tile_score(rules, game, city, plot, tile, distance, adjacent, true);
            if score < best_score {
                best_score = score;
                choices.clear();
            }
            if score == best_score {
                choices.push(plot);
            }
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
    neighbors: &[PlotId],
    stock: bool,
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
    let camp = game.world.camps.contains_key(&plot);
    let improvement =
        tile.improvement.is_some() || (stock && game.systems.npc.villages.contains(&plot));
    score -= 5 * i64::from(improvement && !(stock && camp));
    score += 100 * i64::from(camp);
    score -= 105 * i64::from(natural_wonder(plot));
    let mut nearby_wonder = false;
    for &neighbor in neighbors {
        let adjacent = game.board.get(neighbor).unwrap();
        let wonder = natural_wonder(neighbor);
        if adjacent.owner.is_none() {
            score -= i64::from(resource_visible(adjacent));
            score -= i64::from(wonder);
        }
        nearby_wonder |= wonder
            && (!stock || adjacent.owner.is_none())
            && game
                .board
                .distance(city.plot, neighbor)
                .is_some_and(|d| d <= if stock { 3 } else { 4 });
    }
    score -= i64::from(nearby_wonder);
    let yields = if stock
        && (tile.terrain == Terrain::Mountain || !crate::geography::passable(game, plot))
    {
        Yields::ZERO
    } else {
        crate::query::tile_yields_for_actor(rules, game, city.owner, plot)
    };
    let yield_total: i64 = [
        yields.food,
        yields.production,
        yields.gold,
        yields.science,
        yields.culture,
        yields.faith,
    ]
    .into_iter()
    .map(|amount| i64::from(if stock { amount / 100 } else { amount }))
    .sum();
    (if stock { score } else { score * 100 }) - yield_total
}
/// Free expansion shares ordinary culture-border placement and ownership hooks.
/// It consumes no culture or purchase investment and does not advance their costs.
pub fn grant_border_tiles(rules: &Ruleset, game: &mut Game, city: CityId, count: u32) {
    let mut claimed = false;
    for _ in 0..count {
        let Some(plot) = draw_border_tile(rules, game, city) else {
            break;
        };
        let (owner, unowned) = claim_plot(rules, game, city, plot);
        activate_claim(rules, game, city, plot, owner, unowned);
        claimed = true;
    }
    if claimed || !uses_stored_workforce(rules) {
        assign_citizens(rules, game, city);
    }
}
/// Accrue Culture and attempt one natural border expansion.
pub fn advance_borders(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    culture_yield: i32,
) -> Vec<String> {
    let settlement = settle_borders(
        rules,
        game,
        city,
        BorderCulture::from_hundredths(culture_yield),
    );
    if settlement.claimed_plot.is_some() || !uses_stored_workforce(rules) {
        assign_citizens(rules, game, city);
    }
    settlement.events
}

#[derive(Default)]
pub(crate) struct BorderSettlement {
    pub(crate) claimed_plot: Option<PlotId>,
    pub(crate) events: Vec<String>,
}

pub(crate) fn settle_borders(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    culture_yield: BorderCulture,
) -> BorderSettlement {
    let Some(owner) = game.cities.get(city).map(|c| c.owner) else {
        return BorderSettlement::default();
    };
    let Some(kind) = game.players.get(owner).map(|p| p.kind) else {
        return BorderSettlement::default();
    };
    if !crate::congress::border_growth_allowed(game, owner) {
        return BorderSettlement::default();
    }
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let can_annex = match kind {
        PlayerKind::Major => true,
        PlayerKind::CityState => false,
        PlayerKind::FreeCities | PlayerKind::Barbarian => !stock,
    };
    let settlement = if can_annex && spend_border_culture(game, city, owner, culture_yield) {
        annex_with_culture(rules, game, city, stock)
    } else {
        BorderSettlement::default()
    };
    if stock {
        clear_border_nomination(game, city);
        let next = draw_border_tile(rules, game, city);
        game.systems
            .city_economy
            .cities
            .entry(city)
            .or_default()
            .next_border_tile = next;
    }
    settlement
}

fn spend_border_culture(
    game: &mut Game,
    city: CityId,
    owner: PlayerId,
    culture_yield: BorderCulture,
) -> bool {
    let modifier = i64::from(crate::religion::border_growth_percent(game, owner))
        + i64::from(crate::diplomacy::border_growth_percent(game, city));
    let raw_yield = culture_yield.raw_q8();
    let increment = if modifier == 0 {
        raw_yield
    } else {
        (i128::from(raw_yield) * i128::from(100 + modifier) / 100) as i64
    };
    let speed_percent = crate::environment::speed_percent(game);
    let s = game.systems.city_economy.cities.entry(city).or_default();
    s.border_culture.raw_q8 = s.border_culture.raw_q8.saturating_add(increment);
    let needed = border_culture_whole_threshold(s.culture_tiles, speed_percent)
        * i128::from(BorderCulture::UNITS_PER_CULTURE);
    if i128::from(s.border_culture.raw_q8) < needed {
        return false;
    }
    s.border_culture.raw_q8 -= needed as i64;
    true
}

fn annex_with_culture(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    stock: bool,
) -> BorderSettlement {
    // Ownership is the only eligibility check when using a prior nomination.
    let cached = if stock {
        city_state(game, city)
            .and_then(|state| state.next_border_tile)
            .filter(|&plot| {
                game.board
                    .get(plot)
                    .is_some_and(|tile| tile.owner.is_none())
            })
    } else {
        None
    };
    let Some(plot) = cached.or_else(|| draw_border_tile(rules, game, city)) else {
        return BorderSettlement::default();
    };
    let mut events = vec![format!("City {} expanded to plot {}", city.0, plot.0)];
    annex_plot(rules, game, city, plot, &mut events);
    let s = game.systems.city_economy.cities.get_mut(&city).unwrap();
    s.culture_tiles = s.culture_tiles.saturating_add(1);
    BorderSettlement {
        claimed_plot: Some(plot),
        events,
    }
}
pub fn research_progress_percent(rules: &Ruleset, player: &Player) -> i32 {
    let tech = player.technologies.len() as u64 * 100 / rules.technologies.len().max(1) as u64;
    let civic = player.civics.len() as u64 * 100 / rules.civics.len().max(1) as u64;
    tech.max(civic).min(100) as i32
}

/// Shared fresh production quote; physical district sites retain their placement cost.
pub fn district_cost(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    kind: DistrictKind,
) -> Option<i32> {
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
    let states = &game.systems.city_economy.cities;
    if states.keys().any(|id| !game.cities.contains(*id)) {
        return Err("city economy references missing city".into());
    }

    for (id, c) in game.cities.iter() {
        let state = states.get(&id);
        let workforce = c
            .workforce
            .as_ref()
            .filter(|_| uses_stored_workforce(rules));
        if let Some(s) = state {
            if s.next_border_tile
                .is_some_and(|plot| game.board.get(plot).is_none())
            {
                return Err("city Culture border nomination references missing plot".into());
            }
            let workable = crate::query::workable_plots_with_rules(rules, game, id);
            if s.locked_tiles.iter().any(|p| {
                *p == c.plot
                    || !workable.contains(p)
                    || (workforce.is_some() && !c.worked_plots.contains(p))
            }) {
                return Err("invalid city tile lock".into());
            }
            if s.specialists.iter().any(|(district, &count)| {
                !c.districts.contains(district)
                    || (workforce.is_none() && count > specialist_slots(rules, game, *district))
            }) {
                return Err("invalid city specialists".into());
            }
        }
        let forced = committed_citizens(state, None);
        if let Some(workforce) = workforce {
            if workforce
                .ordinary_specialists
                .iter()
                .any(|(district, &count)| count == 0 || !c.districts.contains(district))
            {
                return Err("invalid ordinary district workers".into());
            }
            for district in &c.districts {
                let ordinary = workforce
                    .ordinary_specialists
                    .get(district)
                    .copied()
                    .unwrap_or(0);
                let locked = specialist_assignment(state, *district).unwrap_or(0);
                let workers = u64::from(ordinary) + u64::from(locked);
                if workers > 0
                    && workers
                        > u64::from(
                            game.districts
                                .get(*district)
                                .map_or(0, |d| specialists::workforce_capacity_bound(rules, d)),
                        )
                {
                    return Err("district workers exceed supported specialist capacity".into());
                }
            }
            let population = u64::from(c.population);
            let assigned = c.worked_plots.len() as u64
                + state
                    .into_iter()
                    .flat_map(|s| s.specialists.values())
                    .map(|&n| u64::from(n))
                    .sum::<u64>()
                + workforce
                    .ordinary_specialists
                    .values()
                    .map(|&n| u64::from(n))
                    .sum::<u64>();
            let total = assigned + u64::from(workforce.unassigned);
            // A full pass can trim only its first lock. Subsequent population
            // gains spend their new unassigned citizens while preserving that excess.
            if total < population || (total > population && total - population >= forced) {
                return Err("city workforce does not match population".into());
            }
        } else if forced > u64::from(c.population) {
            return Err("city assigns more citizens than population".into());
        }
    }
    Ok(())
}
