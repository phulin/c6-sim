//! Initial conditions for later-era starts. See `docs/getting-started.md#start-era`.
use super::GameSpeed;
use crate::{
    civilization::{self, ContentKind},
    geography::{WonderId, WonderInstance, wonder_passable},
    hex::Board,
    ids::{PlayerId, PlotId},
    model::{Era, Game, Key, Player},
    research::{self, ResearchKind},
    rules::{Domain, Ruleset},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    str::FromStr,
};

pub(crate) fn no_opening_traders(count: &u32) -> bool {
    *count == 0
}

/// The eras offered by the Start Era setup option.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartEra {
    #[default]
    Ancient,
    Classical,
    Medieval,
    Renaissance,
    Industrial,
    Modern,
    Atomic,
    Information,
}

impl FromStr for StartEra {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "ancient" => Ok(Self::Ancient),
            "classical" => Ok(Self::Classical),
            "medieval" => Ok(Self::Medieval),
            "renaissance" => Ok(Self::Renaissance),
            "industrial" => Ok(Self::Industrial),
            "modern" => Ok(Self::Modern),
            "atomic" => Ok(Self::Atomic),
            "information" => Ok(Self::Information),
            _ => Err(
                "start era must be ancient, classical, medieval, renaissance, industrial, modern, atomic, or information",
            ),
        }
    }
}

impl StartEra {
    pub const fn era(self) -> Era {
        match self {
            Self::Ancient => Era::Ancient,
            Self::Classical => Era::Classical,
            Self::Medieval => Era::Medieval,
            Self::Renaissance => Era::Renaissance,
            Self::Industrial => Era::Industrial,
            Self::Modern => Era::Modern,
            Self::Atomic => Era::Atomic,
            Self::Information => Era::Information,
        }
    }

    pub(crate) fn is_ancient(&self) -> bool {
        *self == Self::Ancient
    }

    pub(crate) fn opening_turn(self, speed: GameSpeed) -> u32 {
        self.opening_turn_at_speed_percent(speed.percent())
    }

    pub(crate) fn opening_turn_at_speed_percent(self, speed_percent: u32) -> u32 {
        1 + (self.profile().standard_turn - 1).saturating_mul(speed_percent) / 100
    }

    pub(super) fn starting_gold(self, rules: &Ruleset, speed: GameSpeed) -> i32 {
        Self::starting_currency(rules, speed, self.profile().gold)
    }

    pub(super) fn starting_faith(self, rules: &Ruleset, speed: GameSpeed) -> i32 {
        Self::starting_currency(rules, speed, self.profile().faith)
    }

    fn starting_currency(rules: &Ruleset, speed: GameSpeed, amount: i32) -> i32 {
        if rules.id == crate::content::STOCK_RULESET_ID {
            amount * speed.percent() as i32 / 100
        } else {
            amount
        }
    }

    pub(crate) fn city(self, capital: bool) -> FoundingProfile {
        let profile = self.profile();
        if capital {
            profile.capital
        } else {
            profile.city
        }
    }

    pub(crate) fn opening_traders(self) -> u32 {
        self.profile().traders
    }

    /// Initial (melee, ranged) training history for this Start Era.
    pub(super) const fn starting_combat_history(self, city_state: bool) -> (i32, i32) {
        match (self, city_state) {
            (Self::Ancient, false) => (20, 0),
            (Self::Ancient, true) => (25, 0),
            (Self::Classical, false) => (35, 0),
            (Self::Classical, true) => (40, 0),
            (Self::Medieval, _) => (35, 25),
            (Self::Renaissance | Self::Industrial, _) => (50, 40),
            (Self::Modern, _) => (50, 60),
            (Self::Atomic, _) => (70, 60),
            (Self::Information, _) => (70, 75),
        }
    }

    /// Ancient wonders expire in Medieval starts, Classical in Renaissance, and so on.
    pub(crate) fn allows_wonder(self, rules: &Ruleset, def: &crate::rules::WonderDef) -> bool {
        let start = self.era() as u8;
        if start < 2 {
            return true;
        }
        let wonder = def
            .requirements
            .technology
            .as_ref()
            .and_then(|key| rules.technologies.get(key))
            .into_iter()
            .chain(
                def.requirements
                    .civic
                    .as_ref()
                    .and_then(|key| rules.civics.get(key)),
            )
            .map(|research| research.era)
            .max()
            .unwrap_or_default();
        start <= wonder as u8 + 1
    }

    pub(super) fn starting_roster(self) -> &'static [(&'static str, u32)] {
        self.profile().units
    }

    fn profile(self) -> Profile {
        match self {
            Self::Ancient => Profile::default(),
            Self::Classical => Profile {
                standard_turn: 76,
                gold: 110,
                faith: 10,
                envoys: 1,
                units: &[
                    ("settler", 1),
                    ("scout", 1),
                    ("spearman", 1),
                    ("builder", 1),
                ],
                tech_boosts: &["celestial_navigation", "horseback_riding", "iron_working"],
                civic_boosts: &["political_philosophy", "drama_and_poetry"],
                capital: FoundingProfile::new(4, 2, 1, 1),
                city: FoundingProfile::new(1, 0, 0, 1),
                ..Profile::default()
            },
            Self::Medieval => Profile {
                standard_turn: 136,
                gold: 210,
                faith: 20,
                envoys: 3,
                governor_titles: 4,
                units: &[("settler", 2), ("scout", 1), ("archer", 1)],
                traders: 1,
                tech_boosts: &["military_tactics", "apprenticeship", "education"],
                civic_boosts: &["naval_tradition", "feudalism"],
                capital: FoundingProfile::new(4, 2, 1, 2),
                city: FoundingProfile::new(2, 1, 0, 2),
                ..Profile::default()
            },
            Self::Renaissance => Profile {
                standard_turn: 196,
                gold: 250,
                faith: 20,
                envoys: 5,
                governor_titles: 4,
                units: &[("settler", 2), ("skirmisher", 2), ("crossbowman", 1)],
                founded_unit: Some("pikeman"),
                traders: 1,
                tech_boosts: &["cartography", "mass_production", "banking"],
                civic_boosts: &[
                    "humanism",
                    "diplomatic_service",
                    "mercantilism",
                    "enlightenment",
                ],
                capital: FoundingProfile::new(7, 5, 3, 3),
                city: FoundingProfile::new(2, 1, 0, 3),
                ..Profile::default()
            },
            Self::Industrial => Profile {
                standard_turn: 256,
                gold: 360,
                faith: 400,
                envoys: 5,
                governor_titles: 4,
                diplomatic_points: 4,
                units: &[("settler", 2), ("skirmisher", 2), ("crossbowman", 2)],
                founded_unit: Some("pikeman"),
                traders: 1,
                tech_boosts: &[
                    "scientific_theory",
                    "ballistics",
                    "military_science",
                    "rifling",
                ],
                civic_boosts: &["colonialism", "nationalism"],
                capital: FoundingProfile::new(7, 5, 3, 4),
                city: FoundingProfile::new(4, 2, 1, 4),
            },
            Self::Modern => Profile {
                standard_turn: 316,
                gold: 485,
                faith: 800,
                envoys: 13,
                governor_titles: 4,
                diplomatic_points: 6,
                units: &[("settler", 3), ("ranger", 3), ("field_cannon", 2)],
                founded_unit: Some("pikeman"),
                traders: 2,
                tech_boosts: &["flight", "replaceable_parts", "steel", "refining"],
                civic_boosts: &["mobilization"],
                capital: FoundingProfile::new(10, 8, 4, 5),
                city: FoundingProfile::new(4, 2, 0, 5),
            },
            Self::Atomic => Profile {
                standard_turn: 366,
                gold: 550,
                faith: 1600,
                envoys: 16,
                governor_titles: 4,
                diplomatic_points: 10,
                units: &[("settler", 3), ("ranger", 3), ("field_cannon", 3)],
                founded_unit: Some("anti_tank_crew"),
                traders: 2,
                tech_boosts: &["combined_arms", "plastics", "computers"],
                civic_boosts: &[],
                capital: FoundingProfile::new(10, 8, 4, 6),
                city: FoundingProfile::new(6, 4, 2, 6),
            },
            Self::Information => Profile {
                standard_turn: 416,
                gold: 710,
                faith: 2400,
                envoys: 19,
                governor_titles: 4,
                diplomatic_points: 14,
                units: &[("settler", 4), ("ranger", 3), ("machine_gun", 3)],
                founded_unit: Some("anti_tank_crew"),
                traders: 2,
                tech_boosts: &["guidance_systems"],
                civic_boosts: &[],
                capital: FoundingProfile::new(13, 11, 6, 7),
                city: FoundingProfile::new(6, 4, 2, 7),
            },
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FoundingProfile {
    pub population: u32,
    pub housing: i32,
    pub amenities: i32,
    pub extra_tiles: u32,
}

impl FoundingProfile {
    const fn new(population: u32, housing: i32, amenities: i32, extra_tiles: u32) -> Self {
        Self {
            population,
            housing,
            amenities,
            extra_tiles,
        }
    }
}

struct Profile {
    standard_turn: u32,
    gold: i32,
    faith: i32,
    envoys: u32,
    governor_titles: u32,
    diplomatic_points: u32,
    units: &'static [(&'static str, u32)],
    founded_unit: Option<&'static str>,
    traders: u32,
    tech_boosts: &'static [&'static str],
    civic_boosts: &'static [&'static str],
    capital: FoundingProfile,
    city: FoundingProfile,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            standard_turn: 1,
            gold: 10,
            faith: 0,
            envoys: 0,
            governor_titles: 0,
            diplomatic_points: 0,
            units: &[],
            founded_unit: None,
            traders: 0,
            tech_boosts: &[],
            civic_boosts: &[],
            capital: FoundingProfile::new(1, 0, 0, 0),
            city: FoundingProfile::new(1, 0, 0, 0),
        }
    }
}

/// Profile additions are cumulative. This order also respects building prerequisites.
const BUILDINGS: &[(StartEra, &str)] = {
    use StartEra::*;
    &[
        (Medieval, "monument"),
        (Renaissance, "granary"),
        (Renaissance, "ancient_walls"),
        (Renaissance, "library"),
        (Renaissance, "shrine"),
        (Renaissance, "grove"),
        (Industrial, "temple"),
        (Industrial, "market"),
        (Industrial, "lighthouse"),
        (Industrial, "amphitheater"),
        (Industrial, "arena"),
        (Industrial, "consulate"),
        (Modern, "medieval_walls"),
        (Modern, "university"),
        (Modern, "workshop"),
        (Atomic, "renaissance_walls"),
        (Atomic, "bank"),
        (Atomic, "shipyard"),
        (Atomic, "chancery"),
        (Information, "sewer"),
        (Information, "zoo"),
        (Information, "ferris_wheel"),
        (Information, "aquarium"),
    ]
};

pub(crate) fn free_buildings(
    rules: &Ruleset,
    start: StartEra,
    player: &Player,
    district: &str,
) -> impl Iterator<Item = Key> {
    BUILDINGS
        .iter()
        .filter(move |(era, _)| era.era() <= start.era())
        .filter_map(move |(_, base)| {
            let key = civilization::replacement_for(rules, player, ContentKind::Building, base);
            let def = rules.buildings.get(key)?;
            (civilization::is_kind(rules, ContentKind::District, district, &def.district)
                && civilization::content_available(rules, player, ContentKind::Building, key))
            .then(|| key.into())
        })
}

pub(super) fn initialize_major(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    anchor: PlotId,
    starts: &[PlotId],
) -> Result<(), String> {
    let start = game.world.start_era;
    let profile = start.profile();
    let player = game.players.get_mut(actor).unwrap();
    player.era = player.era.max(start.era());
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    if !stock {
        player.unassigned_envoys = profile.envoys;
        player.governor_titles = profile.governor_titles;
    }
    player.diplomatic_victory_points = profile.diplomatic_points;
    player.opening_traders = profile.traders;
    for kind in ResearchKind::ALL {
        for (key, _) in kind
            .definitions(rules)
            .iter()
            .filter(|(key, def)| def.era < start.era() && key.as_str() != kind.repeatable_key())
        {
            if kind.insert_completion(player, key) && stock && kind.is_civic() {
                crate::engine::apply_research_completion_reward(rules, player, kind, key);
            }
        }
    }
    player.free_configuration = player.civics.contains("code_of_laws");
    let civ_boosts = civilization::complete::starting_technology_boosts(rules, player);
    for &key in profile.tech_boosts.iter().chain(civ_boosts) {
        prepare_boost(rules, game, actor, key, ResearchKind::Technology)?;
    }
    for &key in profile.civic_boosts {
        prepare_boost(rules, game, actor, key, ResearchKind::Civic)?;
    }
    if profile.traders > 0 {
        for key in [
            "builder",
            "trader",
            profile.founded_unit.unwrap_or("spearman"),
        ] {
            resolve_roster_unit(rules, game.players.get(actor).unwrap(), key)?;
        }
    }
    place_roster(
        rules,
        game,
        actor,
        anchor,
        starts,
        profile.units,
        profile.traders > 0,
    )
}

pub(super) fn prepare_boost(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    kind: ResearchKind,
) -> Result<(), String> {
    let cost = research::full_cost(rules, game, kind, key)
        .ok_or_else(|| format!("start era requires research {key} in the ruleset"))?;
    let player = game.players.get_mut(actor).unwrap();
    if !kind.can_receive_boost(player, key) {
        return Ok(());
    }
    let percent =
        civilization::research_boost_percent(rules, player, kind.is_civic()).clamp(0, 100);
    kind.insert_boost(player, key);
    if !kind.is_civic()
        && civilization::traits::has(rules, player, civilization::traits::Trait::EnumaAnuEnlil)
    {
        kind.insert_completion(player, key);
        player.era = player.era.max(rules.technologies[key].era);
        return Ok(());
    }
    let investment = (i64::from(cost) * i64::from(percent) / 100) as i32;
    if investment > 0 {
        kind.track_mut(player)
            .investments
            .insert(key.into(), investment);
    }
    Ok(())
}

pub(super) fn resolve_roster_unit<'a>(
    rules: &'a Ruleset,
    player: &Player,
    base: &'a str,
) -> Result<(&'a str, &'a crate::rules::UnitDef), String> {
    let key = civilization::replacement_for(rules, player, ContentKind::Unit, base);
    let def = rules
        .units
        .get(key)
        .filter(|d| d.domain == Domain::Land)
        .ok_or_else(|| format!("starting roster requires land unit {key} in the ruleset"))?;
    Ok((key, def))
}

/// Each stacking layer uses the same ordered candidate list. The largest layer
/// therefore determines how many distinct land plots this roster needs.
pub(super) fn opening_plot_count(
    rules: &Ruleset,
    player: &Player,
    units: &[(&str, u32)],
) -> Result<usize, String> {
    let mut layers = [0; 4];
    for &(base, count) in units {
        let (_, def) = resolve_roster_unit(rules, player, base)?;
        let layer = crate::query::stacking_layer(def.class);
        layers[usize::from(layer)] += count as usize;
    }
    Ok(layers.into_iter().max().unwrap().max(1))
}

pub(super) fn reachable_opening_land(
    board: &Board,
    anchor: PlotId,
    wonders: &BTreeMap<WonderId, WonderInstance>,
) -> Vec<PlotId> {
    let passable = |plot| {
        crate::query::is_passable_land(board.get(plot).unwrap()) && wonder_passable(wonders, plot)
    };
    let mut plots = vec![(0, anchor)];
    for first in board.neighbors(anchor).into_iter().filter(|&p| passable(p)) {
        plots.push((1, first));
        for second in board.neighbors(first) {
            if board.distance(anchor, second) == Some(2) && passable(second) {
                plots.push((2, second));
            }
        }
    }
    plots.sort_unstable();
    plots.dedup();
    plots.into_iter().map(|(_, plot)| plot).collect()
}

fn available_opening_land<'a>(
    board: &'a Board,
    anchor: PlotId,
    starts: &'a [PlotId],
    occupied: &'a BTreeSet<PlotId>,
    wonders: &BTreeMap<WonderId, WonderInstance>,
) -> impl Iterator<Item = PlotId> + 'a {
    reachable_opening_land(board, anchor, wonders)
        .into_iter()
        .filter(move |p| {
            !occupied.contains(p)
                && starts
                    .iter()
                    .all(|&other| other == anchor || board.distance(*p, other).unwrap() >= 2)
        })
}

pub(super) fn openings_fit(
    board: &Board,
    starts: &[PlotId],
    plot_counts: impl Iterator<Item = usize>,
    wonders: &BTreeMap<WonderId, WonderInstance>,
) -> bool {
    let mut occupied = BTreeSet::new();
    for (&anchor, count) in starts.iter().zip(plot_counts) {
        let deployment: Vec<_> = available_opening_land(board, anchor, starts, &occupied, wonders)
            .take(count)
            .collect();
        if deployment.len() < count {
            return false;
        }
        occupied.extend(deployment);
    }
    true
}

pub(super) fn place_roster(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    anchor: PlotId,
    starts: &[PlotId],
    units: &[(&str, u32)],
    founding_grants: bool,
) -> Result<(), String> {
    let other_units: BTreeSet<_> = game.units.iter().map(|(_, unit)| unit.plot).collect();
    let plots: Vec<_> = available_opening_land(
        &game.board,
        anchor,
        starts,
        &other_units,
        &game.systems.geography.wonders,
    )
    .collect();
    let mut occupied = BTreeSet::new();
    let player = game.players.get(actor).unwrap();
    let mut roster = Vec::new();
    for &(base, count) in units {
        let (key, def) = resolve_roster_unit(rules, player, base)?;
        if base == "settler" && !def.can_found {
            return Err(format!("starting Settler {key} cannot found cities"));
        }
        let layer = crate::query::stacking_layer(def.class);
        for _ in 0..count {
            let plot = plots.iter().copied()
                .find(|&plot| occupied.insert((plot, layer)))
                .ok_or("unable to deploy the opening roster near its start; try a larger map or a different seed")?;
            roster.push((plot, key, base == "settler" && founding_grants));
        }
    }
    for (plot, key, opening_settler) in roster {
        let unit = crate::engine::create_unit(rules, game, actor, key, plot);
        if opening_settler {
            game.units.get_mut(unit).unwrap().opening_settler_for = Some(actor);
        }
    }
    Ok(())
}

pub(crate) fn deploy_founding_units(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city: crate::ids::CityId,
) {
    let start = game.world.start_era;
    let profile = start.profile();
    let player = game.players.get_mut(actor).unwrap();
    let trader = player.opening_traders > 0;
    if trader {
        player.opening_traders -= 1;
    }
    let military = profile
        .founded_unit
        .or_else(|| (start == StartEra::Medieval && trader).then_some("spearman"));
    let grants: Vec<_> = [Some("builder"), military, trader.then_some("trader")]
        .into_iter()
        .flatten()
        .map(|key| civilization::replacement_for(rules, player, ContentKind::Unit, key))
        .collect();
    for key in grants {
        crate::ordinary_content::grant_units(rules, game, actor, city, key, 1);
    }
}
