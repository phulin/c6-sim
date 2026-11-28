//! Rock Band venue eligibility and concert settlement.
use crate::model::DistrictKind;
mod decisions;
use crate::{culture, ids::*, model::*, rules::*};
pub use decisions::DecisionScope;
pub(crate) use decisions::{Decisions, concert_availability, owned_band};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Promotion {
    AlbumCoverArt,
    ArenaRock,
    GlamRock,
    GoesTo11,
    Indie,
    MusicFestival,
    PopStar,
    ReggaeRock,
    ReligiousRock,
    Roadies,
    SpaceRock,
    SurfBand,
}
pub const PROMOTIONS: [Promotion; 12] = [
    Promotion::AlbumCoverArt,
    Promotion::ArenaRock,
    Promotion::GlamRock,
    Promotion::GoesTo11,
    Promotion::Indie,
    Promotion::MusicFestival,
    Promotion::PopStar,
    Promotion::ReggaeRock,
    Promotion::ReligiousRock,
    Promotion::Roadies,
    Promotion::SpaceRock,
    Promotion::SurfBand,
];
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub purchased: BTreeMap<PlayerId, u32>,
    pub bands: BTreeMap<UnitId, Band>,
    pub concerts: Vec<Concert>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub promotion_selection_counts: BTreeMap<PlayerId, BTreeMap<Promotion, u32>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Band {
    pub owner: PlayerId,
    pub name: String,
    pub level: u8,
    pub album_sales: u32,
    pub promotions: BTreeSet<Promotion>,
    pub offered: Vec<Promotion>,
    pub performed: BTreeSet<PlotId>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Purchase { city: CityId, name: String },
    Name { unit: UnitId, name: String },
    Promote { unit: UnitId, promotion: Promotion },
    Concert { unit: UnitId },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Concert {
    pub turn: u32,
    pub owner: PlayerId,
    pub unit: UnitId,
    pub target: PlayerId,
    pub plot: PlotId,
    pub stars: u8,
    pub tourism: i64,
    pub retired: bool,
}
fn state(game: &Game) -> &State {
    &game.systems.culture.rock_bands
}
fn state_mut(game: &mut Game) -> &mut State {
    &mut game.systems.culture.rock_bands
}
/// Player-level price before discounts from a particular city.
pub fn purchase_cost(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    if rules.id == crate::content::STOCK_RULESET_ID {
        return stock_purchase_cost(rules, game, actor, None).unwrap_or_default();
    }
    let n = state(game)
        .purchased
        .get(&actor)
        .copied()
        .unwrap_or(0)
        .min(100000);
    let base = 60000i32.saturating_add(n as i32 * 10000);
    let base = base
        .saturating_mul(crate::environment::speed_percent(game).min(i32::MAX as u32) as i32)
        / 100;
    let base = (i64::from(base)
        * i64::from((100 - crate::government::purchase_discount(rules, game, actor, true)).max(0))
        / 100)
        .clamp(0, i64::from(i32::MAX)) as i32;
    (i64::from(base) * i64::from(100 - crate::congress::rock_purchase_discount(game, actor)) / 100)
        as i32
}

fn stock_purchase_cost(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: Option<CityId>,
) -> Option<i32> {
    crate::query::stock_special_faith_unit_cost(
        rules,
        game,
        actor,
        city,
        "rock_band",
        crate::congress::rock_purchase_discount(game, actor),
    )
}

pub(crate) fn purchase_cost_in_city(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
) -> Option<i32> {
    if rules.id == crate::content::STOCK_RULESET_ID {
        stock_purchase_cost(rules, game, actor, Some(city))
    } else {
        Some(purchase_cost(rules, game, actor))
    }
}
fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control)
}
pub fn movement_bonus(game: &Game, unit: UnitId) -> i32 {
    if state(game)
        .bands
        .get(&unit)
        .is_some_and(|b| b.promotions.contains(&Promotion::Roadies))
    {
        4
    } else {
        0
    }
}
pub fn may_enter(rules: &Ruleset, game: &Game, unit: UnitId, plot: PlotId) -> Option<bool> {
    let u = game.units.get(unit)?;
    if u.kind != "rock_band" {
        return None;
    }
    Some(game.board.get(plot).is_some_and(|t| {
        t.owner.is_none_or(|o| {
            o == u.owner
                || (game.players.contains(o)
                    && !crate::ordinary_content::blocks_foreign_rock_bands(rules, game, o))
        })
    }))
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Venue {
    pub city: CityId,
    pub target: PlayerId,
    pub base_tourism: i32,
    pub level_bonus: u8,
}
pub fn venue(rules: &Ruleset, game: &Game, unit: UnitId) -> Option<Venue> {
    venue_for(
        rules,
        game,
        game.units.get(unit)?,
        state(game).bands.get(&unit)?,
    )
}

fn venue_for(rules: &Ruleset, game: &Game, u: &Unit, b: &Band) -> Option<Venue> {
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let plot = game.board.get(u.plot)?;
    if stock && !stock_concert_terrain(plot, || crate::geography::passable(game, u.plot)) {
        return None;
    }
    let target = plot.owner?;
    if target == u.owner
        || !game.players.get(target).is_some_and(|p| {
            p.alive
                && p.kind == PlayerKind::Major
                && !crate::ordinary_content::blocks_foreign_rock_bands(rules, game, target)
        })
    {
        return None;
    }
    let city = game
        .cities
        .iter()
        .find(|(_, c)| c.owner == target && c.territory.contains(&u.plot))
        .map(|(id, _)| id)?;
    let (base_tourism, level_bonus) = if stock {
        stock_venue_bonuses(game, u.plot, plot, b)?
    } else {
        authored_venue_bonuses(game, u.plot, plot, b)?
    };
    Some(Venue {
        city,
        target,
        base_tourism,
        level_bonus,
    })
}

fn stock_concert_terrain(plot: &Plot, natural_wonder_passable: impl FnOnce() -> bool) -> bool {
    plot.city.is_none()
        && plot.terrain != Terrain::Mountain
        && (!crate::query::is_water(plot) || crate::query::is_navigable_water(plot))
        && natural_wonder_passable()
}

const STOCK_VENUE_BUILDINGS: [(&str, i32); 13] = [
    ("amphitheater", 250),
    ("marae", 250),
    ("arena", 250),
    ("tlachtli", 250),
    ("ferris_wheel", 250),
    ("shipyard", 500),
    ("university", 500),
    ("madrasa", 500),
    ("navigation_school", 500),
    ("stadium", 750),
    ("broadcast_center", 750),
    ("film_studio", 750),
    ("aquatics_center", 750),
];

fn stock_district_venue_bonus(kind: DistrictKind, band: &Band) -> (i32, u8) {
    let has = |promotion| band.promotions.contains(&promotion);
    match kind {
        DistrictKind::TheaterSquare | DistrictKind::Acropolis if has(Promotion::GlamRock) => (0, 2),
        DistrictKind::EntertainmentComplex
        | DistrictKind::StreetCarnival
        | DistrictKind::Hippodrome
            if has(Promotion::ArenaRock) =>
        {
            (0, 2)
        }
        DistrictKind::WaterPark | DistrictKind::Copacabana if has(Promotion::ReggaeRock) => (0, 2),
        DistrictKind::Campus
        | DistrictKind::Spaceport
        | DistrictKind::Seowon
        | DistrictKind::Observatory
            if has(Promotion::SpaceRock) =>
        {
            (500, 1)
        }
        DistrictKind::Harbor | DistrictKind::RoyalNavyDockyard | DistrictKind::Cothon
            if has(Promotion::SurfBand) =>
        {
            (500, 1)
        }
        _ => (0, 0),
    }
}

fn seaside_resort_venue(plot: &Plot, band: &Band) -> bool {
    band.promotions.contains(&Promotion::SurfBand)
        && plot.improvement.as_ref().is_some_and(|improvement| {
            improvement.kind == "seaside_resort" && !improvement.pillaged
        })
}

fn stock_venue_bonuses(game: &Game, at: PlotId, plot: &Plot, band: &Band) -> Option<(i32, u8)> {
    let has = |promotion| band.promotions.contains(&promotion);
    let is_wonder = plot
        .wonder
        .as_ref()
        .is_some_and(|key| game.world.wonders.contains_key(key));
    let mut eligible = is_wonder;
    let mut tourism = if is_wonder { 1000 } else { 0 };
    let mut level = u8::from(is_wonder && has(Promotion::AlbumCoverArt));
    if let Some(district) = plot.district.and_then(|id| game.districts.get(id)) {
        if district.kind == DistrictKind::CityCenter {
            return None;
        }
        // Admission checks individual building damage. Installed buildings
        // contribute their own amount even when another venue admits the concert.
        for (key, amount) in STOCK_VENUE_BUILDINGS {
            if district.buildings.is_installed(key) {
                tourism += amount;
                eligible |= district.buildings.is_unpillaged(key);
            }
        }
        let (district_tourism, district_level) = stock_district_venue_bonus(district.kind, band);
        eligible |= district_tourism > 0 && crate::production::district_operational(district);
        tourism += district_tourism;
        level += district_level;
    }
    if has(Promotion::MusicFestival) {
        let park = game
            .systems
            .culture
            .parks
            .iter()
            .any(|park| park.plots.contains(&at));
        let natural_wonder = crate::geography::natural_wonder_at(game, at).is_some();
        let festival_venues = u8::from(park) + u8::from(natural_wonder);
        eligible |= festival_venues > 0;
        tourism += 1000 * i32::from(festival_venues);
        level += festival_venues;
    }
    if seaside_resort_venue(plot, band) {
        eligible = true;
        tourism += 500;
        level += 1;
    }
    eligible.then_some((tourism, level))
}

fn authored_venue_bonuses(game: &Game, at: PlotId, plot: &Plot, band: &Band) -> Option<(i32, u8)> {
    let has = |promotion| band.promotions.contains(&promotion);
    let mut best = None;
    let mut add = |tourism, levels| {
        best = best.max(Some((tourism, levels)));
    };
    if plot
        .wonder
        .as_ref()
        .is_some_and(|w| game.world.wonders.contains_key(w))
    {
        add(1000, u8::from(has(Promotion::AlbumCoverArt)));
    }
    if has(Promotion::MusicFestival) {
        if game
            .systems
            .culture
            .parks
            .iter()
            .any(|p| p.plots.contains(&at))
        {
            add(1000, 1);
        }
        if crate::geography::natural_wonder_at(game, at).is_some() {
            add(1000, 1);
        }
    }
    if seaside_resort_venue(plot, band)
        && !crate::air::fallout_at(game, at)
        && !crate::environment::flood_at(game, at)
    {
        add(500, 1);
    }
    if let Some(d) = plot
        .district
        .and_then(|d| game.districts.get(d))
        .filter(|d| !d.pillaged)
    {
        let has_building = |keys: &[&str]| keys.iter().any(|k| d.building_operational(k));
        let level = match d.kind {
            DistrictKind::TheaterSquare if has(Promotion::GlamRock) => 2,
            DistrictKind::EntertainmentComplex if has(Promotion::ArenaRock) => 2,
            DistrictKind::WaterPark if has(Promotion::ReggaeRock) => 2,
            _ => 0,
        };
        let (low, high) = match d.kind {
            DistrictKind::TheaterSquare => (
                has_building(&["amphitheater", "marae"]),
                has_building(&["broadcast_center", "film_studio"]),
            ),
            DistrictKind::EntertainmentComplex => (
                has_building(&["arena", "tlachtli"]),
                has_building(&["stadium"]),
            ),
            DistrictKind::WaterPark => (
                has_building(&["ferris_wheel"]),
                has_building(&["aquatics_center"]),
            ),
            _ => (false, false),
        };
        if low || high {
            add(
                if high {
                    750 + if low { 250 } else { 0 }
                } else {
                    250
                },
                level,
            );
        }
        if d.kind == DistrictKind::Campus {
            let university = has_building(&["university", "madrasa", "navigation_school"]);
            if university || has(Promotion::SpaceRock) {
                add(
                    if university && has(Promotion::SpaceRock) {
                        1000
                    } else {
                        500
                    },
                    u8::from(has(Promotion::SpaceRock)),
                );
            }
        }
        if d.kind == DistrictKind::Harbor {
            let shipyard = has_building(&["shipyard"]);
            if shipyard || has(Promotion::SurfBand) {
                add(
                    if shipyard && has(Promotion::SurfBand) {
                        1000
                    } else {
                        500
                    },
                    u8::from(has(Promotion::SurfBand)),
                );
            }
        }
        if d.kind == DistrictKind::Spaceport && has(Promotion::SpaceRock) {
            add(500, 1);
        }
    }
    best
}

pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    prepare(rules, game, actor, cmd).map(|_| ())
}

pub(crate) struct Plan {
    actor: PlayerId,
    operation: Operation,
}

enum Operation {
    Purchase {
        name: String,
        cost: i32,
        plot: PlotId,
        authored_count: Option<u32>,
    },
    Name {
        unit: UnitId,
        name: String,
    },
    Promote {
        unit: UnitId,
        promotion: Promotion,
    },
    Concert {
        unit: UnitId,
        plot: PlotId,
        venue: Venue,
    },
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<Plan, String> {
    let p = game.players.get(actor).ok_or("unknown Rock Band actor")?;
    if !p.alive || p.kind != PlayerKind::Major {
        return Err("living major required".into());
    }
    let band_state = state(game);
    let unmet = "Rock Band prerequisites unmet";
    let operation = match cmd {
        Command::Purchase { city, name } => {
            if !valid_name(name)
                || !p.civics.contains("cold_war")
                || !game.cities.get(*city).is_some_and(|c| c.owner == actor)
            {
                return Err(unmet.into());
            }
            let cost = purchase_cost_in_city(rules, game, actor, *city).ok_or(unmet)?;
            if !p.faith.can_afford(cost) {
                return Err(unmet.into());
            }
            let authored_count = if rules.id == crate::content::STOCK_RULESET_ID {
                None
            } else {
                Some(
                    band_state
                        .purchased
                        .get(&actor)
                        .copied()
                        .unwrap_or_default()
                        .checked_add(1)
                        .ok_or(unmet)?,
                )
            };
            let plot =
                crate::query::deployment_plot(rules, game, *city, "rock_band").ok_or(unmet)?;
            Operation::Purchase {
                name: name.clone(),
                cost,
                plot,
                authored_count,
            }
        }
        Command::Name { unit, name }
            if valid_name(name)
                && band_state.bands.get(unit).is_some_and(|b| b.owner == actor)
                && game.units.contains(*unit) =>
        {
            Operation::Name {
                unit: *unit,
                name: name.clone(),
            }
        }
        Command::Promote { unit, promotion }
            if band_state.bands.get(unit).is_some_and(|b| {
                b.owner == actor
                    && promotion_choices(rules, game, b).any(|choice| choice == *promotion)
            }) && game
                .units
                .get(*unit)
                .is_some_and(|u| u.owner == actor && !u.movement.is_empty()) =>
        {
            Operation::Promote {
                unit: *unit,
                promotion: *promotion,
            }
        }
        Command::Concert { unit } => {
            let u = game
                .units
                .get(*unit)
                .filter(|u| u.owner == actor)
                .ok_or("owned Rock Band required")?;
            let b = band_state
                .bands
                .get(unit)
                .ok_or("owned Rock Band required")?;
            concert_readiness(rules, u, b)?;
            Operation::Concert {
                unit: *unit,
                plot: u.plot,
                venue: venue_for(rules, game, u, b).ok_or("no eligible foreign concert venue")?,
            }
        }
        _ => return Err(unmet.into()),
    };
    Ok(Plan { actor, operation })
}
pub(crate) fn promotion_choices<'a>(
    rules: &Ruleset,
    game: &Game,
    band: &'a Band,
) -> impl Iterator<Item = Promotion> + 'a {
    let unrestricted = crate::ordinary_content::all_rock_band_promotions(rules, game, band.owner);
    PROMOTIONS.into_iter().filter(move |promotion| {
        !band.offered.is_empty()
            && band.promotions.len() < 3
            && !band.promotions.contains(promotion)
            && (unrestricted || band.offered.contains(promotion))
    })
}

fn concert_readiness(rules: &Ruleset, unit: &Unit, band: &Band) -> Result<(), &'static str> {
    if unit.kind != "rock_band" || band.owner != unit.owner {
        return Err("owned Rock Band required");
    }
    if unit.movement.is_empty() {
        return Err("Rock Band has no Movement remaining");
    }
    if !valid_name(&band.name) {
        return Err("Rock Band needs a name before performing");
    }
    if rules.id != crate::content::STOCK_RULESET_ID && !band.offered.is_empty() {
        return Err("Rock Band has a pending promotion");
    }
    if band.performed.contains(&unit.plot) {
        return Err("Rock Band has already performed on this tile");
    }
    Ok(())
}

fn previous_selections(bands: &State, actor: PlayerId) -> BTreeMap<Promotion, u32> {
    if let Some(counts) = bands.promotion_selection_counts.get(&actor) {
        return counts.clone();
    }
    // Older saves only retain the selections of Bands still in play.
    let mut counts = BTreeMap::new();
    for band in bands.bands.values().filter(|band| band.owner == actor) {
        for &promotion in &band.promotions {
            *counts.entry(promotion).or_default() += 1;
        }
    }
    counts
}

fn offer(rules: &Ruleset, game: &mut Game, actor: PlayerId, unit: UnitId) {
    let offered = if rules.id != crate::content::STOCK_RULESET_ID {
        let band = &state(game).bands[&unit];
        let mut available: Vec<_> = PROMOTIONS
            .into_iter()
            .filter(|p| !band.promotions.contains(p))
            .collect();
        for i in 0..3.min(available.len()) {
            let j = i + game
                .rng
                .gameplay
                .below((available.len() - i) as u32)
                .unwrap() as usize;
            available.swap(i, j);
        }
        available.truncate(3);
        available
    } else if crate::ordinary_content::all_rock_band_promotions(rules, game, actor) {
        PROMOTIONS.to_vec()
    } else {
        let counts = previous_selections(state(game), actor);
        let mut candidates = PROMOTIONS.to_vec();
        let mut ordered = Vec::with_capacity(candidates.len());
        while !candidates.is_empty() {
            let index = game.rng.gameplay.native_below(candidates.len() as u16) as usize;
            ordered.push(candidates.remove(index));
        }
        ordered.sort_by_key(|promotion| counts.get(promotion).copied().unwrap_or_default());
        ordered.truncate(3);
        ordered
    };
    state_mut(game).bands.get_mut(&unit).unwrap().offered = offered;
}
// Three six-sided dice yield these counts for sums 0 to 18.
const DICE_COUNTS: [u32; 19] = [
    0, 0, 0, 1, 3, 6, 10, 15, 21, 25, 27, 27, 25, 21, 15, 10, 6, 3, 1,
];

fn performance_weights(level: u8) -> [u32; 6] {
    let mut weights = [0; 6];
    let mut previous = 19;
    let level_bonus = i32::from(level) - 1;
    for (index, threshold) in [17, 15, 13, 11, 9, 7].into_iter().enumerate() {
        let high = previous - 1;
        let low = (threshold - level_bonus).clamp(8 - index as i32, high);
        weights[index] = DICE_COUNTS[low as usize..=high as usize].iter().sum();
        previous = low;
    }
    weights
}

pub fn performance_stars(rng: &mut crate::rng::Rng, level: u8) -> u8 {
    let weights = performance_weights(level.max(1));
    let mut draw = rng.below(weights.iter().sum()).unwrap();
    for (i, n) in weights.into_iter().enumerate() {
        if draw < n {
            return 6 - i as u8;
        }
        draw -= n;
    }
    unreachable!("concert draw must fall inside a result bucket")
}

fn authored_performance_stars(rng: &mut crate::rng::Rng, level: u8) -> u8 {
    // Legacy rounded public table in ascending star order.
    const WEIGHTS: [[u32; 6]; 6] = [
        [184, 265, 265, 184, 82, 20],
        [121, 223, 262, 223, 121, 49],
        [76, 170, 245, 245, 170, 94],
        [42, 116, 214, 251, 214, 163],
        [19, 74, 167, 241, 241, 259],
        [5, 42, 116, 213, 250, 375],
    ];
    let weights = WEIGHTS[(level.clamp(1, 6) - 1) as usize];
    let mut draw = rng.below(weights.iter().sum()).unwrap();
    for (i, n) in weights.into_iter().enumerate() {
        if draw < n {
            return i as u8 + 1;
        }
        draw -= n;
    }
    unreachable!("concert draw must fall inside a result bucket")
}

fn tourism_hundredths(whole: i128) -> i64 {
    (whole * 100).clamp(0, i128::from(i64::MAX)) as i64
}

fn nearby_concert_targets(
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
    plot: PlotId,
) -> BTreeSet<PlayerId> {
    game.cities
        .iter()
        .filter(|(_, city)| {
            city.owner != actor
                && city.owner != target
                && game
                    .board
                    .distance(plot, city.plot)
                    .is_some_and(|d| d <= 10)
                && game
                    .players
                    .get(city.owner)
                    .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        })
        .map(|(_, city)| city.owner)
        .collect()
}

fn settle_tourism(
    rules: &Ruleset,
    game: &mut Game,
    band: &Band,
    plot: PlotId,
    venue: Venue,
    result_percent: i32,
) -> i64 {
    let actor = band.owner;
    let player_sales = crate::congress::rock_album_sales(game, actor);
    let peace_percent = crate::ordinary_content::tourism_percent(
        rules,
        game,
        actor,
        venue.city,
        crate::ordinary_content::TourismSource::ConcertsAtPeace,
    );
    let targets = if band.promotions.contains(&Promotion::GoesTo11) {
        nearby_concert_targets(game, actor, venue.target, plot)
    } else {
        BTreeSet::new()
    };
    if rules.id == crate::content::STOCK_RULESET_ID {
        let sales = i128::from(band.album_sales) + i128::from(player_sales);
        let mut tourism =
            i128::from(venue.base_tourism) * (100 + i128::from(result_percent) + sales) / 100;
        let host_at_war = game.players.iter().any(|(id, p)| {
            id != venue.target
                && p.alive
                && p.kind == PlayerKind::Major
                && crate::systems::is_at_war(game, venue.target, id)
        });
        if !host_at_war {
            tourism = tourism * (100 + i128::from(peace_percent)) / 100;
        }
        let venue_tourism = tourism_hundredths(tourism);
        culture::accrue_tourism(game, actor, venue.target, venue_tourism);
        let spillover = tourism_hundredths(tourism / 2);
        for target in targets {
            culture::accrue_tourism(game, actor, target, spillover);
        }
        return venue_tourism;
    }
    let sales = band.album_sales.saturating_add(player_sales);
    let amount =
        i64::from(venue.base_tourism) * (100 + i64::from(result_percent) + i64::from(sales));
    let mut pressure = vec![(venue.target, amount)];
    let mut venue_tourism = amount;
    let peace_bonus = (i128::from(amount) * i128::from(peace_percent) / 100)
        .clamp(0, i128::from(i64::MAX)) as i64;
    if peace_bonus > 0 {
        for (target, _) in game.players.iter().filter(|(id, p)| {
            *id != actor
                && p.alive
                && p.kind == PlayerKind::Major
                && !crate::systems::is_at_war(game, actor, *id)
        }) {
            pressure.push((target, peace_bonus));
            if target == venue.target {
                venue_tourism = venue_tourism.saturating_add(peace_bonus);
            }
        }
    }
    pressure.extend(targets.into_iter().map(|target| (target, amount / 2)));
    culture::accrue_tourism_batch(game, actor, pressure);
    venue_tourism
}

/// Apply a checked Rock Band command or report its rejection without changing the game.
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    match prepare(rules, game, actor, &cmd) {
        Ok(plan) => apply_plan(rules, game, plan),
        Err(error) => vec![format!("rejected Rock Band command: {error}")],
    }
}

pub(crate) fn apply_plan(rules: &Ruleset, game: &mut Game, plan: Plan) -> Vec<String> {
    let Plan { actor, operation } = plan;
    match operation {
        Operation::Purchase {
            name,
            cost,
            plot,
            authored_count,
        } => {
            crate::formation_production::pricing::record_city_unit(rules, game, actor, "rock_band");
            let unit = crate::lifecycle::create_unit(
                rules,
                game,
                Unit {
                    owner: actor,
                    kind: "rock_band".into(),
                    plot,
                    hp: 100,
                    movement: crate::MovementPoints::ZERO,
                    ..Unit::default()
                },
            );
            let p = game.players.get_mut(actor).unwrap();
            p.faith.spend(cost);
            if let Some(count) = authored_count {
                state_mut(game).purchased.insert(actor, count);
            }
            state_mut(game).bands.insert(
                unit,
                Band {
                    owner: actor,
                    name,
                    level: 1,
                    album_sales: 0,
                    promotions: BTreeSet::new(),
                    offered: vec![],
                    performed: BTreeSet::new(),
                },
            );
            offer(rules, game, actor, unit);
            crate::diplomacy::on_unit_acquired(rules, game, actor, "rock_band");
        }
        Operation::Name { unit, name } => state_mut(game).bands.get_mut(&unit).unwrap().name = name,
        Operation::Promote { unit, promotion } => {
            if rules.id == crate::content::STOCK_RULESET_ID {
                let mut counts = previous_selections(state(game), actor);
                let count = counts.entry(promotion).or_default();
                *count = count.saturating_add(1);
                state_mut(game)
                    .promotion_selection_counts
                    .insert(actor, counts);
            }
            let b = state_mut(game).bands.get_mut(&unit).unwrap();
            b.promotions.insert(promotion);
            b.offered.clear();
            let u = game.units.get_mut(unit).unwrap();
            u.mark_activity();
            u.movement = crate::MovementPoints::ZERO;
        }
        Operation::Concert {
            unit,
            plot,
            venue: v,
        } => {
            let b = state(game).bands[&unit].clone();
            let effective_level = b.level.saturating_add(v.level_bonus);
            let stock = rules.id == crate::content::STOCK_RULESET_ID;
            let stars = if stock {
                performance_stars(&mut game.rng.gameplay, effective_level)
            } else {
                authored_performance_stars(&mut game.rng.gameplay, effective_level)
            };
            let (sales, bomb) = match stars {
                1 => (0, -25),
                2 => (0, 100),
                3 => (50, -25),
                4 => (100, 150),
                5 => (150, 0),
                _ => (200, 200),
            };
            let venue_tourism = settle_tourism(rules, game, &b, plot, v, bomb);
            if b.promotions.contains(&Promotion::PopStar) {
                let p = game.players.get_mut(actor).unwrap();
                if stock {
                    let gold = ((venue_tourism / 400) * 100).min(i64::from(i32::MAX)) as i32;
                    p.gold.add_cents(i64::from(gold));
                } else {
                    p.add_generated_gold_saturating(
                        (venue_tourism / 4).min(i64::from(i32::MAX)) as i32
                    );
                }
            }
            if b.promotions.contains(&Promotion::Indie) {
                if stock {
                    crate::diplomacy::change_loyalty_directly(game, v.city, -40);
                } else {
                    crate::diplomacy::change_loyalty(rules, game, v.city, -40);
                }
            }
            if b.promotions.contains(&Promotion::ReligiousRock) {
                if stock {
                    crate::religion::religious_rock_pressure(game, actor, v.city);
                } else if let Some(religion) = game.players.get(actor).unwrap().religion {
                    crate::religion::force_majority_by(game, actor, v.city, religion);
                }
            }
            if stock {
                crate::environment::rock_band_concert_moment(game, actor);
            }
            let retired = stars <= 2;
            let concert = Concert {
                turn: game.turn,
                owner: actor,
                unit,
                target: v.target,
                plot,
                stars,
                tourism: venue_tourism,
                retired,
            };
            state_mut(game).concerts.push(concert);
            if retired {
                if stock && !state(game).promotion_selection_counts.contains_key(&actor) {
                    let counts = previous_selections(state(game), actor);
                    if !counts.is_empty() {
                        state_mut(game)
                            .promotion_selection_counts
                            .insert(actor, counts);
                    }
                }
                crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, unit);
            } else {
                let b = state_mut(game).bands.get_mut(&unit).unwrap();
                b.performed.insert(plot);
                b.album_sales = b.album_sales.saturating_add(sales);
                if stars >= 5 {
                    b.level = b.level.saturating_add(1).min(4);
                }
                if stars >= 5 && b.promotions.len() < 3 && b.offered.is_empty() {
                    offer(rules, game, actor, unit);
                }
                let u = game.units.get_mut(unit).unwrap();
                u.mark_activity();
                u.movement = crate::MovementPoints::ZERO;
            }
            return vec![format!(
                "Rock concert: {stars} stars, {} Tourism{}",
                venue_tourism / 100,
                if retired { "; band retired" } else { "" }
            )];
        }
    }
    vec!["Rock Band action completed".into()]
}
pub fn install_rules(rules: &mut Ruleset) {
    rules.units.insert(
        "rock_band".into(),
        UnitDef {
            worker: Default::default(),
            name: "Rock Band".into(),
            acquisition: crate::rules::UnitAcquisition::Specialized,
            class: UnitClass::Civilian,
            movement: 4,
            sight: 2,
            requirements: Requirements {
                civic: Some("cold_war".into()),
                ..Requirements::default()
            },
            ..UnitDef::default()
        },
    );
}
