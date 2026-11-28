//! Initial conditions for later-era starts. See `docs/getting-started.md#start-era`.
use crate::model::UnitKind;
use super::GameSpeed;
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::{
    civilization::{self, ContentKind},
    geography::{WonderId, WonderInstance, wonder_passable},
    hex::{Board, Hex},
    ids::{Id, PlayerId, PlotId, UnitId},
    model::{Era, Game, Player},
    research::{
        self, ResearchKey, ResearchKind,
        membership::{CivicId, TechnologyId},
    },
    rules::{Domain, Ruleset, UnitDef},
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

    fn starting_currency(_rules: &Ruleset, speed: GameSpeed, amount: i32) -> i32 {
        amount * speed.percent() as i32 / 100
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
        (self.era() as u8) < 2 || self.allows_wonder_era(wonder_era(rules, def))
    }

    pub(crate) fn allows_wonder_era(self, wonder_era: Era) -> bool {
        self.era() as u8 <= wonder_era as u8 + 1
    }

    pub(super) fn starting_roster(self) -> &'static [(UnitKind, u32)] {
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
                    (UnitKind::Settler, 1),
                    (UnitKind::Scout, 1),
                    (UnitKind::Spearman, 1),
                    (UnitKind::Builder, 1),
                ],
                tech_boosts: &[
                    TechnologyId::CelestialNavigation,
                    TechnologyId::HorsebackRiding,
                    TechnologyId::IronWorking,
                ],
                civic_boosts: &[CivicId::PoliticalPhilosophy, CivicId::DramaAndPoetry],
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
                units: &[
                    (UnitKind::Settler, 2),
                    (UnitKind::Scout, 1),
                    (UnitKind::Archer, 1),
                ],
                traders: 1,
                tech_boosts: &[
                    TechnologyId::MilitaryTactics,
                    TechnologyId::Apprenticeship,
                    TechnologyId::Education,
                ],
                civic_boosts: &[CivicId::NavalTradition, CivicId::Feudalism],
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
                units: &[
                    (UnitKind::Settler, 2),
                    (UnitKind::Skirmisher, 2),
                    (UnitKind::Crossbowman, 1),
                ],
                founded_unit: Some(UnitKind::Pikeman),
                traders: 1,
                tech_boosts: &[
                    TechnologyId::Cartography,
                    TechnologyId::MassProduction,
                    TechnologyId::Banking,
                ],
                civic_boosts: &[
                    CivicId::Humanism,
                    CivicId::DiplomaticService,
                    CivicId::Mercantilism,
                    CivicId::Enlightenment,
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
                units: &[
                    (UnitKind::Settler, 2),
                    (UnitKind::Skirmisher, 2),
                    (UnitKind::Crossbowman, 2),
                ],
                founded_unit: Some(UnitKind::Pikeman),
                traders: 1,
                tech_boosts: &[
                    TechnologyId::ScientificTheory,
                    TechnologyId::Ballistics,
                    TechnologyId::MilitaryScience,
                    TechnologyId::Rifling,
                ],
                civic_boosts: &[CivicId::Colonialism, CivicId::Nationalism],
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
                units: &[
                    (UnitKind::Settler, 3),
                    (UnitKind::Ranger, 3),
                    (UnitKind::FieldCannon, 2),
                ],
                founded_unit: Some(UnitKind::Pikeman),
                traders: 2,
                tech_boosts: &[
                    TechnologyId::Flight,
                    TechnologyId::ReplaceableParts,
                    TechnologyId::Steel,
                    TechnologyId::Refining,
                ],
                civic_boosts: &[CivicId::Mobilization],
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
                units: &[
                    (UnitKind::Settler, 3),
                    (UnitKind::Ranger, 3),
                    (UnitKind::FieldCannon, 3),
                ],
                founded_unit: Some(UnitKind::AntiTankCrew),
                traders: 2,
                tech_boosts: &[
                    TechnologyId::CombinedArms,
                    TechnologyId::Plastics,
                    TechnologyId::Computers,
                ],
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
                units: &[
                    (UnitKind::Settler, 4),
                    (UnitKind::Ranger, 3),
                    (UnitKind::MachineGun, 3),
                ],
                founded_unit: Some(UnitKind::AntiTankCrew),
                traders: 2,
                tech_boosts: &[TechnologyId::GuidanceSystems],
                civic_boosts: &[],
                capital: FoundingProfile::new(13, 11, 6, 7),
                city: FoundingProfile::new(6, 4, 2, 7),
            },
        }
    }
}

pub(crate) fn wonder_era(rules: &Ruleset, def: &crate::rules::WonderDef) -> Era {
    def.requirements
        .technology
        .as_ref()
        .and_then(|key| rules.technologies.get(&(*key).into()))
        .into_iter()
        .chain(
            def.requirements
                .civic
                .as_ref()
                .and_then(|key| rules.civics.get(&(*key).into())),
        )
        .map(|research| research.era)
        .max()
        .unwrap_or_default()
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
    units: &'static [(UnitKind, u32)],
    founded_unit: Option<UnitKind>,
    traders: u32,
    tech_boosts: &'static [TechnologyId],
    civic_boosts: &'static [CivicId],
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
const BUILDINGS: &[(StartEra, BuildingKind)] = {
    use StartEra::*;
    &[
        (Medieval, BuildingKind::Monument),
        (Renaissance, BuildingKind::Granary),
        (Renaissance, BuildingKind::AncientWalls),
        (Renaissance, BuildingKind::Library),
        (Renaissance, BuildingKind::Shrine),
        (Renaissance, BuildingKind::Grove),
        (Industrial, BuildingKind::Temple),
        (Industrial, BuildingKind::Market),
        (Industrial, BuildingKind::Lighthouse),
        (Industrial, BuildingKind::Amphitheater),
        (Industrial, BuildingKind::Arena),
        (Industrial, BuildingKind::Consulate),
        (Modern, BuildingKind::MedievalWalls),
        (Modern, BuildingKind::University),
        (Modern, BuildingKind::Workshop),
        (Atomic, BuildingKind::RenaissanceWalls),
        (Atomic, BuildingKind::Bank),
        (Atomic, BuildingKind::Shipyard),
        (Atomic, BuildingKind::Chancery),
        (Information, BuildingKind::Sewer),
        (Information, BuildingKind::Zoo),
        (Information, BuildingKind::FerrisWheel),
        (Information, BuildingKind::Aquarium),
    ]
};

pub(crate) fn free_buildings(
    rules: &Ruleset,
    start: StartEra,
    player: &Player,
    district: DistrictKind,
) -> impl Iterator<Item = BuildingKind> {
    BUILDINGS
        .iter()
        .filter(move |(era, _)| era.era() <= start.era())
        .filter_map(move |(_, base)| {
            let key = civilization::building_for(rules, player, *base);
            let def = rules.buildings.get(key)?;
            (civilization::is_district(rules, district, def.district)
                && civilization::building_available(rules, player, key))
            .then_some(key)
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

    player.diplomatic_victory_points = profile.diplomatic_points;
    player.opening_traders = profile.traders;
    for kind in ResearchKind::ALL {
        for (key, _) in kind
            .definitions(rules)
            .iter()
            .filter(|(key, def)| def.era < start.era() && *key != kind.repeatable_key())
        {
            if kind.insert_completion(player, key) && kind.is_civic() {
                crate::engine::apply_research_completion_reward(rules, player, kind, key);
            }
        }
    }
    player.free_configuration = player
        .civics
        .contains(&crate::research::membership::CivicId::CodeOfLaws);
    let civ_boosts = civilization::complete::starting_technology_boosts(rules, player);
    for &key in profile.tech_boosts.iter().chain(civ_boosts) {
        prepare_boost(rules, game, actor, &key.into(), ResearchKind::Technology)?;
    }
    for &key in profile.civic_boosts {
        prepare_boost(rules, game, actor, &key.into(), ResearchKind::Civic)?;
    }
    if profile.traders > 0 {
        for key in [
            UnitKind::Builder,
            UnitKind::Trader,
            profile.founded_unit.unwrap_or(UnitKind::Spearman),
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
    key: &ResearchKey,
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
        kind.track_mut(player).investments.insert(*key, investment);
    }
    Ok(())
}

pub(super) fn resolve_roster_unit<'a>(
    rules: &'a Ruleset,
    player: &Player,
    base: UnitKind,
) -> Result<(UnitKind, &'a crate::rules::UnitDef), String> {
    let key = civilization::replacement_for(rules, player, ContentKind::Unit, base);
    let def = rules
        .units
        .get(key)
        .filter(|d| d.domain == Domain::Land)
        .ok_or_else(|| format!("starting roster requires land unit {key} in the ruleset"))?;
    Ok((key, def))
}

pub(super) fn starting_warrior_plot(rules: &Ruleset, game: &Game, id: UnitId) -> PlotId {
    let warrior = game.units.get(id).unwrap();
    let origin = warrior.plot;
    let owner = warrior.owner;
    let player = game.players.get(owner).unwrap();
    let definition = rules.units.get(warrior.kind).unwrap();
    // Initial placement supplies sight before the first decision is published.
    let initial_sight: Vec<_> = player
        .units
        .iter()
        .filter_map(|&unit| crate::visibility::unit_sight(rules, game, unit))
        .collect();
    let board = &game.board;
    let center = board.hex(origin).unwrap();
    let mut candidates = Vec::new();
    // Starting plots are passable land, so a valid neighbor shares the origin's Area.
    for dq in -2..=2 {
        for dr in -2..=2 {
            let Some(plot) = board.id_at(Hex {
                q: center.q + dq,
                r: center.r + dr,
            }) else {
                continue;
            };
            let distance = board.distance(origin, plot).unwrap();
            let tile = board.get(plot).unwrap();
            if !(1..=2).contains(&distance)
                || !starting_land_passable(game, plot)
                || !(player.discovered.contains(&plot)
                    || initial_sight.iter().any(|sight| sight.sees_plot(plot)))
                || !crate::query::movement::territorial_entry_allowed(rules, game, id, tile.owner)
                || crate::fortifications::blocks_entry(game, owner, plot)
                || tile
                    .city
                    .and_then(|city| game.cities.get(city))
                    .is_some_and(|city| city.owner != owner)
                || starting_warrior_slot_blocked(rules, game, plot, owner, definition)
            {
                continue;
            }
            if distance == 1 {
                return plot;
            }
            candidates.push((plot, distance));
        }
    }
    if candidates.is_empty() {
        return origin;
    }

    let area = starting_land_area(game, origin);
    candidates
        .into_iter()
        .min_by_key(|&(plot, distance)| {
            if area[plot.index()] {
                distance
            } else {
                3 * distance
            }
        })
        .map_or(origin, |(plot, _)| plot)
}

fn starting_warrior_slot_blocked(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    owner: PlayerId,
    definition: &UnitDef,
) -> bool {
    let armed = |def: &UnitDef| def.melee > 0 || def.range > 0;
    game.units.iter().any(|(_, occupant)| {
        occupant.plot == plot
            && occupant.hp > 0
            && (occupant.owner != owner
                || rules.units.get(occupant.kind).is_some_and(|other| {
                    !other.can_trade
                        && crate::unit_orders::hold_placement::shares_formation_type(
                            definition,
                            other.domain,
                            other.formation_class(),
                        )
                        && armed(other) == armed(definition)
                }))
    })
}

fn starting_land_passable(game: &Game, plot: PlotId) -> bool {
    let tile = game.board.get(plot).unwrap();
    crate::query::is_passable_land(tile)
        && tile.feature != Some(crate::model::Feature::Ice)
        && crate::geography::passable(game, plot)
}

fn starting_land_area(game: &Game, origin: PlotId) -> Vec<bool> {
    let mut area = vec![false; game.board.plots.len()];
    area[origin.index()] = true;
    let mut pending = vec![origin];
    let mut neighbors = [PlotId(0); 6];
    while let Some(plot) = pending.pop() {
        for &next in game.board.neighbors_into(plot, &mut neighbors) {
            if !area[next.index()] && starting_land_passable(game, next) {
                area[next.index()] = true;
                pending.push(next);
            }
        }
    }
    area
}

/// Each stacking layer uses the same ordered candidate list. The largest layer
/// therefore determines how many distinct land plots this roster needs.
pub(super) fn opening_plot_count(
    rules: &Ruleset,
    player: &Player,
    units: &[(UnitKind, u32)],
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
    units: &[(UnitKind, u32)],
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
        if base == UnitKind::Settler && !def.can_found {
            return Err(format!("starting Settler {key} cannot found cities"));
        }
        let layer = crate::query::stacking_layer(def.class);
        for _ in 0..count {
            let plot = plots.iter().copied()
                .find(|&plot| occupied.insert((plot, layer)))
                .ok_or("unable to deploy the opening roster near its start; try a larger map or a different seed")?;
            roster.push((plot, key, base == UnitKind::Settler && founding_grants));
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
        .or_else(|| (start == StartEra::Medieval && trader).then_some(UnitKind::Spearman));
    let grants: Vec<_> = [
        Some(UnitKind::Builder),
        military,
        trader.then_some(UnitKind::Trader),
    ]
    .into_iter()
    .flatten()
    .map(|key| civilization::replacement_for(rules, player, ContentKind::Unit, key))
    .collect();
    for key in grants {
        crate::ordinary_content::grant_units(rules, game, actor, city, key, 1);
    }
}

#[cfg(test)]
mod starting_warrior_tests {
    use super::*;
    use crate::{
        model::{Plot, Terrain},
        setup::{GameConfig, new_game},
    };

    fn opening(rules: &Ruleset) -> (Game, UnitId, UnitId) {
        let game = new_game(
            rules,
            GameConfig {
                major_players: 1,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                natural_wonder_pool: Some(Vec::new()),
                ..GameConfig::default()
            },
        )
        .unwrap();
        let units = &game.players.get(game.active_player).unwrap().units;
        let settler = units[0];
        let warrior = units[1];
        (game, settler, warrior)
    }

    fn relocate_to_origin(game: &mut Game, settler: UnitId, warrior: UnitId, origin: PlotId) {
        game.players
            .get_mut(game.active_player)
            .unwrap()
            .discovered
            .clear();
        game.units.relocate(settler, origin).unwrap();
        game.units.relocate(warrior, origin).unwrap();
    }

    #[test]
    fn stock_ancient_new_game_deploys_the_warrior_ready_at_an_alternate_plot() {
        let rules = Ruleset::stock();
        let (game, settler, warrior) = opening(&rules);
        let anchor = game.systems.culture.people_effects.starting_plots[&game.active_player];
        let settler = game.units.get(settler).unwrap();
        let warrior = game.units.get(warrior).unwrap();
        assert_eq!(settler.kind, UnitKind::Settler);
        assert_eq!(settler.plot, anchor);
        assert_eq!(warrior.kind, UnitKind::Warrior);
        assert_eq!(game.board.distance(anchor, warrior.plot), Some(1));
        assert_eq!(warrior.movement, crate::MovementPoints::from_whole(2));
        assert_eq!(warrior.attacks_remaining, 1);
    }

    #[test]
    fn stock_ancient_search_uses_wrapped_axial_order_and_rejects_occupied_plots() {
        let rules = Ruleset::stock();
        let (mut game, settler, warrior) = opening(&rules);
        game.board = Board::new(8, 8, true, Plot::default());
        let [origin, west, next, third] = [(-2, 4), (-3, 4), (-3, 5), (-2, 3)]
            .map(|(q, r)| game.board.id_at(Hex { q, r }).unwrap());
        assert_eq!(west, PlotId(39));
        relocate_to_origin(&mut game, settler, warrior, origin);
        let owner = game.active_player;
        let rng = game.rng.clone();
        assert_eq!(starting_warrior_plot(&rules, &game, warrior), west);
        let foreign = game.players.insert(Player::default());
        crate::engine::create_unit(&rules, &mut game, foreign, UnitKind::Settler, west);
        assert_eq!(starting_warrior_plot(&rules, &game, warrior), next);
        crate::engine::create_unit(&rules, &mut game, owner, UnitKind::Spearman, next);
        crate::engine::create_unit(&rules, &mut game, owner, UnitKind::Settler, third);
        assert_eq!(starting_warrior_plot(&rules, &game, warrior), third);
        assert_eq!(game.rng, rng);
    }

    #[test]
    fn stock_ancient_search_prefers_revealed_plots_in_the_same_area() {
        let rules = Ruleset::stock();
        let (mut game, settler, warrior) = opening(&rules);
        game.board = Board::new(
            8,
            8,
            false,
            Plot {
                terrain: Terrain::Mountain,
                ..Plot::default()
            },
        );
        let [origin, island, occupied, connected] =
            [(2, 4), (0, 4), (3, 4), (4, 4)].map(|(q, r)| game.board.id_at(Hex { q, r }).unwrap());
        for plot in [origin, island] {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        relocate_to_origin(&mut game, settler, warrior, origin);
        // A mountain screens the other Area, so a newly created Warrior stays put.
        assert_eq!(starting_warrior_plot(&rules, &game, warrior), origin);
        let owner = game.active_player;
        game.players
            .get_mut(owner)
            .unwrap()
            .discovered
            .insert(island);
        assert_eq!(starting_warrior_plot(&rules, &game, warrior), island);
        for plot in [occupied, connected] {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        crate::engine::create_unit(&rules, &mut game, owner, UnitKind::Warrior, occupied);
        assert_eq!(starting_warrior_plot(&rules, &game, warrior), connected);
    }
}
