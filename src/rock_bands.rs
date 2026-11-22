//! Public-reference Rock Band rules with portable simulator RNG.
//! Performance probabilities use the rounded public table, not native RNG reconstruction.
use crate::{culture, ids::*, model::*, rules::*};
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
pub fn purchase_cost(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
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
    let plot = game.board.get(u.plot)?;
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
    let has = |p| b.promotions.contains(&p);
    let city = game
        .cities
        .iter()
        .find(|(_, c)| c.owner == target && c.territory.contains(&u.plot))
        .map(|(id, _)| id)?;
    let mut best = None;
    let mut consider = |base_tourism, level_bonus| {
        best = best.max(Some((base_tourism, level_bonus)));
    };
    if plot
        .wonder
        .as_ref()
        .is_some_and(|w| game.world.wonders.contains_key(w))
    {
        consider(1000, u8::from(has(Promotion::AlbumCoverArt)));
    }
    if has(Promotion::MusicFestival)
        && (game
            .systems
            .culture
            .parks
            .iter()
            .any(|p| p.plots.contains(&u.plot))
            || plot
                .wonder
                .as_ref()
                .is_some_and(|w| !game.world.wonders.contains_key(w)))
    {
        consider(1000, 1);
    }
    if has(Promotion::SurfBand)
        && plot
            .improvement
            .as_ref()
            .is_some_and(|i| i.kind == "seaside_resort" && !i.pillaged)
        && !crate::air::fallout_at(game, u.plot)
        && !crate::environment::flood_at(game, u.plot)
    {
        consider(500, 1);
    }
    if let Some(d) = plot
        .district
        .and_then(|d| game.districts.get(d))
        .filter(|d| !d.pillaged)
    {
        let has_building = |keys: &[&str]| keys.iter().any(|k| d.building_operational(k));
        let level = match d.kind.as_str() {
            "theater_square" if has(Promotion::GlamRock) => 2,
            "entertainment_complex" if has(Promotion::ArenaRock) => 2,
            "water_park" if has(Promotion::ReggaeRock) => 2,
            _ => 0,
        };
        let (low, high) = match d.kind.as_str() {
            "theater_square" => (
                has_building(&["amphitheater", "marae"]),
                has_building(&["broadcast_center", "film_studio"]),
            ),
            "entertainment_complex" => (
                has_building(&["arena", "tlachtli"]),
                has_building(&["stadium"]),
            ),
            "water_park" => (
                has_building(&["ferris_wheel"]),
                has_building(&["aquatics_center"]),
            ),
            _ => (false, false),
        };
        if low || high {
            consider(
                if high {
                    750 + if low { 250 } else { 0 }
                } else {
                    250
                },
                level,
            );
        }
        if d.kind == "campus" {
            let university = has_building(&["university", "madrasa", "navigation_school"]);
            if university || has(Promotion::SpaceRock) {
                consider(
                    if university && has(Promotion::SpaceRock) {
                        1000
                    } else {
                        500
                    },
                    u8::from(has(Promotion::SpaceRock)),
                );
            }
        }
        if d.kind == "harbor" {
            let shipyard = has_building(&["shipyard"]);
            if shipyard || has(Promotion::SurfBand) {
                consider(
                    if shipyard && has(Promotion::SurfBand) {
                        1000
                    } else {
                        500
                    },
                    u8::from(has(Promotion::SurfBand)),
                );
            }
        }
        if d.kind == "spaceport" && has(Promotion::SpaceRock) {
            consider(500, 1);
        }
    }
    let (base_tourism, level_bonus) = best?;
    Some(Venue {
        city,
        target,
        base_tourism,
        level_bonus,
    })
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
        purchase_count: u32,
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
            let cost = purchase_cost(rules, game, actor);
            if p.faith < cost {
                return Err(unmet.into());
            }
            let purchase_count = band_state
                .purchased
                .get(&actor)
                .copied()
                .unwrap_or_default()
                .checked_add(1)
                .ok_or(unmet)?;
            let plot =
                crate::query::deployment_plot(rules, game, *city, "rock_band").ok_or(unmet)?;
            Operation::Purchase {
                name: name.clone(),
                cost,
                plot,
                purchase_count,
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
                .filter(|u| u.owner == actor && !u.movement.is_empty())
                .ok_or(unmet)?;
            let b = band_state
                .bands
                .get(unit)
                .filter(|b| {
                    b.owner == actor
                        && valid_name(&b.name)
                        && b.offered.is_empty()
                        && !b.performed.contains(&u.plot)
                })
                .ok_or(unmet)?;
            Operation::Concert {
                unit: *unit,
                plot: u.plot,
                venue: venue_for(rules, game, u, b).ok_or(unmet)?,
            }
        }
        _ => return Err(unmet.into()),
    };
    Ok(Plan { actor, operation })
}
fn promotion_choices<'a>(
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

fn offer(game: &mut Game, unit: UnitId) {
    let Some(b) = state(game).bands.get(&unit) else {
        return;
    };
    if b.promotions.len() >= 3 {
        return;
    }
    let mut available: Vec<_> = PROMOTIONS
        .into_iter()
        .filter(|p| !b.promotions.contains(p))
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
    state_mut(game).bands.get_mut(&unit).unwrap().offered = available;
}
/// Rounded public probability table in ascending stars, normalized by its row sum.
const WEIGHTS: [[u32; 6]; 6] = [
    [184, 265, 265, 184, 82, 20],
    [121, 223, 262, 223, 121, 49],
    [76, 170, 245, 245, 170, 94],
    [42, 116, 214, 251, 214, 163],
    [19, 74, 167, 241, 241, 259],
    [5, 42, 116, 213, 250, 375],
];
pub fn performance_stars(rng: &mut crate::rng::Rng, level: u8) -> u8 {
    let weights = WEIGHTS[(level.clamp(1, 6) - 1) as usize];
    let mut draw = rng.below(weights.iter().sum()).unwrap();
    for (i, n) in weights.into_iter().enumerate() {
        if draw < n {
            return i as u8 + 1;
        }
        draw -= n;
    }
    6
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
            purchase_count,
        } => {
            let unit = crate::lifecycle::insert_unit(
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
            p.faith -= cost;
            state_mut(game).purchased.insert(actor, purchase_count);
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
            offer(game, unit);
            crate::diplomacy::on_unit_acquired(rules, game, actor, "rock_band");
        }
        Operation::Name { unit, name } => state_mut(game).bands.get_mut(&unit).unwrap().name = name,
        Operation::Promote { unit, promotion } => {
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
            let stars = performance_stars(
                &mut game.rng.gameplay,
                b.level.saturating_add(v.level_bonus),
            );
            let (sales, bomb) = match stars {
                1 => (0, -25),
                2 => (0, 100),
                3 => (50, -25),
                4 => (100, 150),
                5 => (150, 0),
                _ => (200, 200),
            };
            let album_sales = b
                .album_sales
                .saturating_add(crate::congress::rock_album_sales(game, actor));
            let amount =
                i64::from(v.base_tourism) * (100 + i64::from(bomb) + i64::from(album_sales));
            culture::accrue_tourism(game, actor, v.target, amount);
            let peace_percent = crate::ordinary_content::tourism_percent(
                rules,
                game,
                actor,
                v.city,
                crate::ordinary_content::TourismSource::ConcertsAtPeace,
            );
            let peace_bonus = amount * i64::from(peace_percent) / 100;
            let mut venue_tourism = amount;
            if peace_bonus > 0 {
                let peaceful_civilizations: Vec<_> = game
                    .players
                    .iter()
                    .filter(|(id, p)| {
                        *id != actor
                            && p.alive
                            && p.kind == PlayerKind::Major
                            && !crate::systems::is_at_war(game, actor, *id)
                    })
                    .map(|(id, _)| id)
                    .collect();
                for target in peaceful_civilizations {
                    culture::accrue_tourism(game, actor, target, peace_bonus);
                    if target == v.target {
                        venue_tourism += peace_bonus;
                    }
                }
            }
            if b.promotions.contains(&Promotion::GoesTo11) {
                let targets: Vec<_> = game
                    .cities
                    .iter()
                    .filter(|(_, c)| {
                        c.owner != actor
                            && c.owner != v.target
                            && game.board.distance(plot, c.plot).is_some_and(|d| d <= 10)
                            && game
                                .players
                                .get(c.owner)
                                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
                    })
                    .map(|(_, c)| c.owner)
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                for target in targets {
                    culture::accrue_tourism(game, actor, target, amount / 2);
                }
            }
            if b.promotions.contains(&Promotion::PopStar) {
                let p = game.players.get_mut(actor).unwrap();
                p.add_generated_gold_saturating((venue_tourism / 4).min(i64::from(i32::MAX)) as i32);
            }
            if b.promotions.contains(&Promotion::Indie) {
                crate::diplomacy::write_loyalty(rules, game, v.city, |n| {
                    n.saturating_sub(40).max(0)
                });
            }
            if b.promotions.contains(&Promotion::ReligiousRock)
                && let Some(religion) = game.players.get(actor).unwrap().religion
            {
                crate::religion::force_majority_by(game, actor, v.city, religion);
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
                crate::lifecycle::remove_unit(rules, game, unit);
            } else {
                let b = state_mut(game).bands.get_mut(&unit).unwrap();
                b.performed.insert(plot);
                b.album_sales = b.album_sales.saturating_add(sales);
                if stars >= 5 {
                    b.level = b.level.saturating_add(1).min(4);
                }
                game.units.get_mut(unit).unwrap().mark_activity();
                game.units.get_mut(unit).unwrap().movement = crate::MovementPoints::ZERO;
                if stars >= 5 {
                    offer(game, unit);
                }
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
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut out = vec![];
    for &city in &p.cities {
        out.push(Command::Purchase {
            city,
            name: "Rock Band".into(),
        });
    }
    for (&unit, b) in &state(game).bands {
        if b.owner != actor {
            continue;
        }
        for promotion in promotion_choices(rules, game, b) {
            out.push(Command::Promote { unit, promotion });
        }
        out.push(Command::Concert { unit });
    }
    out.retain(|c| validate(rules, game, actor, c).is_ok());
    out
}
pub fn observation(rules: &Ruleset, game: &Game, actor: PlayerId) -> State {
    State {
        purchased: state(game)
            .purchased
            .iter()
            .filter(|(p, _)| **p == actor)
            .map(|(&p, &n)| (p, n))
            .collect(),
        bands: state(game)
            .bands
            .iter()
            .filter(|(_, b)| b.owner == actor)
            .map(|(&u, b)| {
                let mut band = b.clone();
                band.offered = promotion_choices(rules, game, b).collect();
                (u, band)
            })
            .collect(),
        concerts: state(game)
            .concerts
            .iter()
            .filter(|c| c.owner == actor)
            .cloned()
            .collect(),
    }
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
