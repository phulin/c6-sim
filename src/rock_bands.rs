//! Rock Band venue eligibility and concert settlement.
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::research::membership::CivicId;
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
    {
        return stock_purchase_cost(rules, game, actor, None).unwrap_or_default();
    }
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
        UnitKind::RockBand,
        crate::congress::rock_purchase_discount(game, actor),
    )
}

pub(crate) fn purchase_cost_in_city(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
) -> Option<i32> {
    stock_purchase_cost(rules, game, actor, Some(city))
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
    if u.kind != UnitKind::RockBand {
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
    let plot = game.board.get(u.plot)?;
    if !stock_concert_terrain(plot, || crate::geography::passable(game, u.plot)) {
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
    let (base_tourism, level_bonus) = { stock_venue_bonuses(game, u.plot, plot, b)? };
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

const STOCK_VENUE_BUILDINGS: [(BuildingKind, i32); 12] = [
    (BuildingKind::Amphitheater, 250),
    (BuildingKind::Marae, 250),
    (BuildingKind::Arena, 250),
    (BuildingKind::Tlachtli, 250),
    (BuildingKind::FerrisWheel, 250),
    (BuildingKind::Shipyard, 500),
    (BuildingKind::University, 500),
    (BuildingKind::Madrasa, 500),
    (BuildingKind::NavigationSchool, 500),
    (BuildingKind::Stadium, 750),
    (BuildingKind::BroadcastCenter, 750),
    (BuildingKind::FilmStudio, 750),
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
            improvement.kind == ImprovementKind::SeasideResort && !improvement.pillaged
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
                || !p
                    .civics
                    .contains(&crate::research::membership::CivicId::ColdWar)
                || !game.cities.get(*city).is_some_and(|c| c.owner == actor)
            {
                return Err(unmet.into());
            }
            let cost = purchase_cost_in_city(rules, game, actor, *city).ok_or(unmet)?;
            if !p.faith.can_afford(cost) {
                return Err(unmet.into());
            }
            let plot = crate::query::deployment_plot(rules, game, *city, UnitKind::RockBand)
                .ok_or(unmet)?;
            Operation::Purchase {
                name: name.clone(),
                cost,
                plot,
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

fn concert_readiness(_rules: &Ruleset, unit: &Unit, band: &Band) -> Result<(), &'static str> {
    if unit.kind != UnitKind::RockBand || band.owner != unit.owner {
        return Err("owned Rock Band required");
    }
    if unit.movement.is_empty() {
        return Err("Rock Band has no Movement remaining");
    }
    if !valid_name(&band.name) {
        return Err("Rock Band needs a name before performing");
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
    let offered = if crate::ordinary_content::all_rock_band_promotions(rules, game, actor) {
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
    {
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
        Operation::Purchase { name, cost, plot } => {
            crate::formation_production::pricing::record_city_unit(
                rules,
                game,
                actor,
                UnitKind::RockBand,
            );
            let unit = crate::lifecycle::create_unit(
                rules,
                game,
                Unit {
                    owner: actor,
                    kind: UnitKind::RockBand,
                    plot,
                    hp: 100,
                    movement: crate::MovementPoints::ZERO,
                    ..Unit::default()
                },
            );
            let p = game.players.get_mut(actor).unwrap();
            p.faith.spend(cost);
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
            crate::diplomacy::on_unit_acquired(rules, game, actor, UnitKind::RockBand);
        }
        Operation::Name { unit, name } => state_mut(game).bands.get_mut(&unit).unwrap().name = name,
        Operation::Promote { unit, promotion } => {
            {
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

            let stars = { performance_stars(&mut game.rng.gameplay, effective_level) };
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
                {
                    let gold = ((venue_tourism / 400) * 100).min(i64::from(i32::MAX)) as i32;
                    p.gold.add_cents(i64::from(gold));
                }
            }
            if b.promotions.contains(&Promotion::Indie) {
                {
                    crate::diplomacy::change_loyalty_directly(game, v.city, -40);
                }
            }
            if b.promotions.contains(&Promotion::ReligiousRock) {
                {
                    crate::religion::religious_rock_pressure(game, actor, v.city);
                }
            }
            {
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
                if !state(game).promotion_selection_counts.contains_key(&actor) {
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
        UnitKind::RockBand,
        UnitDef {
            worker: Default::default(),
            name: "Rock Band".into(),
            acquisition: crate::rules::UnitAcquisition::Specialized,
            class: UnitClass::Civilian,
            movement: 4,
            sight: 2,
            requirements: Requirements {
                civic: Some(CivicId::ColdWar),
                ..Requirements::default()
            },
            ..UnitDef::default()
        },
    );
}
