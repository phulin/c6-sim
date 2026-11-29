use super::*;
use crate::geography::{NaturalWonder, VolcanoProfile, WonderInstance};
#[cfg(test)]
use crate::model::CivilizationKind;
#[cfg(test)]
use crate::model::PlayerCivilization;

mod effects;
pub(super) use effects::resolve_scheduled_eruption;

const OUTER_RING_SALT: u64 = 0xfda8_8920_127e_6aa7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VolcanoActivity {
    Dormant,
    Active,
    Erupting,
}

impl DisasterKind {
    /// The player-facing eruption name at the given simulator severity.
    pub fn eruption_name(self, severity: u32) -> Option<&'static str> {
        if self != Self::Volcano {
            return None;
        }
        match severity {
            1 => Some("Gentle Eruption"),
            2 => Some("Catastrophic Eruption"),
            3 => Some("Megacolossal Eruption"),
            _ => None,
        }
    }
}

fn volcanic_wonder(game: &Game, plot: PlotId) -> Option<&WonderInstance> {
    let (id, kind) = geography::natural_wonder_at(game, plot)?;
    VolcanoProfile::for_wonder(kind)?;
    game.systems.geography.wonders.get(&id)
}

pub(super) fn ordinary_volcano(game: &Game, plot: PlotId) -> bool {
    game.systems
        .environment
        .hazards
        .get(&plot)
        .is_some_and(|h| h.volcano && !h.submerged)
        && ordinary_volcano_terrain(game, plot)
}

fn ordinary_volcano_terrain(game: &Game, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .is_some_and(|tile| tile.terrain == Terrain::Mountain)
        && geography::natural_wonder_at(game, plot).is_none()
}

/// Map registration order determines the order of sites in the activity and eruption draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolcanoSite {
    pub plot: PlotId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discoverer: Option<PlayerId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_ordinal: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_since: Option<u32>,
}

impl VolcanoSite {
    pub(super) fn new(plot: PlotId) -> Self {
        Self {
            plot,
            discoverer: None,
            name_ordinal: None,
            active_since: None,
        }
    }

    fn active(self, environment: &State, turn: u32) -> bool {
        self.active_since.is_some_and(|turn| turn > 0)
            || legacy_active(environment, self.plot, turn)
    }
}

fn legacy_active(environment: &State, plot: PlotId, turn: u32) -> bool {
    environment
        .volcano_active_until
        .get(&plot)
        .is_some_and(|&until| turn < until)
}

fn ordinary_site(game: &Game, plot: PlotId) -> Option<VolcanoSite> {
    game.systems
        .environment
        .volcano_sites
        .iter()
        .flatten()
        .find(|site| site.plot == plot)
        .copied()
}

/// Board-authored and older saves may only carry the hazard flag. Append these
/// sites in plot order when their original placement order is unavailable.
pub(super) fn register_authored_sites(game: &mut Game) {
    let registered: BTreeSet<_> = game
        .systems
        .environment
        .volcano_sites
        .iter()
        .flatten()
        .map(|site| site.plot)
        .collect();
    let mut new_sites: Vec<_> = game
        .systems
        .environment
        .hazards
        .volcanoes()
        .difference(&registered)
        .copied()
        .collect();
    new_sites.retain(|&plot| ordinary_volcano(game, plot));
    game.systems
        .environment
        .volcano_sites
        .get_or_insert_with(Vec::new)
        .extend(new_sites.into_iter().map(VolcanoSite::new));
}

pub(crate) fn prepare_volcano_discovery(game: &mut Game) {
    if game.systems.environment.volcano_sites.is_none() {
        register_authored_sites(game);
    } else {
        game.systems.environment.hazards.volcanoes();
    }
}

pub(crate) fn pending_volcanoes(_rules: &Ruleset, game: &mut Game) -> BTreeSet<PlotId> {
    if game.systems.environment.volcano_sites.is_none() {
        register_authored_sites(game);
    }
    let environment = &mut game.systems.environment;
    // The sparse index carries the volcano and submergence flags.
    let volcanic_hazards = environment.hazards.volcanoes();
    let mut pending: BTreeSet<_> = environment
        .volcano_sites
        .iter()
        .flatten()
        .filter(|site| site.discoverer.is_none() && volcanic_hazards.contains(&site.plot))
        .map(|site| site.plot)
        .collect();
    pending.retain(|&plot| ordinary_volcano_terrain(game, plot));
    pending
}

pub(crate) fn discover_volcano(game: &mut Game, actor: PlayerId, plot: PlotId) {
    let Some(player) = game.players.get(actor) else {
        return;
    };
    if !player.alive || player.kind != PlayerKind::Major || !ordinary_volcano(game, plot) {
        return;
    }
    let Some(sites) = &mut game.systems.environment.volcano_sites else {
        return;
    };
    let Some(index) = sites
        .iter()
        .position(|site| site.plot == plot && site.discoverer.is_none())
    else {
        return;
    };
    let used: BTreeSet<_> = sites.iter().filter_map(|site| site.name_ordinal).collect();
    let available = |name: &u8| !used.contains(name);
    let mut names: Vec<_> = super::volcano_names::reservations(player.major_civilization())
        .iter()
        .copied()
        .filter(available)
        .collect();
    if names.is_empty() {
        let reserved: BTreeSet<_> = game
            .players
            .iter()
            // The roster retains eliminated majors and their reservations.
            .filter(|(id, player)| *id != actor && player.kind == PlayerKind::Major)
            .flat_map(|(_, player)| super::volcano_names::reservations(player.major_civilization()))
            .copied()
            .collect();
        names.extend(
            (0..super::volcano_names::COUNT)
                .filter(available)
                .filter(|name| !reserved.contains(name)),
        );
    }
    let site = &mut sites[index];
    site.discoverer = Some(actor);
    site.name_ordinal = game
        .rng
        .gameplay
        .below(names.len() as u32)
        .map(|index| names[index as usize]);
}

pub(super) fn validate_sites(game: &Game) -> Result<(), String> {
    if game
        .systems
        .environment
        .volcano_erupting_through
        .iter()
        .any(|(&plot, &through)| {
            through == 0
                || through > game.turn.saturating_add(2)
                || !(ordinary_volcano(game, plot)
                    || volcanic_wonder(game, plot)
                        .is_some_and(|wonder| wonder.tiles.first() == Some(&plot)))
        })
    {
        return Err("invalid volcanic eruption deadline".into());
    }
    let mut plots = BTreeSet::new();
    let mut names = BTreeSet::new();
    for site in game.systems.environment.volcano_sites.iter().flatten() {
        if game.board.get(site.plot).is_none()
            || !plots.insert(site.plot)
            || site
                .active_since
                .is_some_and(|turn| turn == 0 || turn > game.turn)
            || site.name_ordinal.is_some_and(|name| {
                site.discoverer.is_none()
                    || name >= super::volcano_names::COUNT
                    || !names.insert(name)
            })
            || site.discoverer.is_some_and(|id| {
                !game
                    .players
                    .get(id)
                    .is_some_and(|player| player.kind == PlayerKind::Major)
            })
        {
            return Err("invalid volcano site metadata".into());
        }
    }
    Ok(())
}

fn current_eruptions(game: &Game) -> impl Iterator<Item = PlotId> + '_ {
    game.systems
        .environment
        .events
        .iter()
        .rev()
        .take_while(|event| match event {
            Event::Disaster { turn, .. }
            | Event::StormWithoutOrigin { turn, .. }
            | Event::DroughtWithoutOrigin { turn, .. }
            | Event::SeaRise { turn, .. }
            | Event::EraChanged { turn, .. } => *turn >= game.turn,
            Event::HistoricMoment { .. } | Event::EraScore { .. } => true,
        })
        .filter_map(|event| match *event {
            Event::Disaster {
                turn,
                kind: DisasterKind::Volcano,
                epicenter,
                ..
            } if turn == game.turn => Some(epicenter),
            _ => None,
        })
}

fn is_erupting(game: &Game, plot: PlotId) -> bool {
    game.systems
        .environment
        .volcano_erupting_through
        .get(&plot)
        .is_some_and(|&through| game.turn <= through)
        || current_eruptions(game).any(|source| source == plot)
}

/// Current status of a volcanic site, including ongoing eruptions.
pub fn volcano_activity(game: &Game, plot: PlotId) -> Option<VolcanoActivity> {
    if let Some(wonder) = volcanic_wonder(game, plot) {
        return Some(
            if wonder.tiles.iter().any(|&plot| is_erupting(game, plot)) {
                VolcanoActivity::Erupting
            } else {
                VolcanoActivity::Active
            },
        );
    }
    ordinary_volcano(game, plot).then(|| {
        if is_erupting(game, plot) {
            VolcanoActivity::Erupting
        } else if legacy_active(&game.systems.environment, plot, game.turn)
            || ordinary_site(game, plot).is_some_and(|site| site.active_since.is_some())
        {
            VolcanoActivity::Active
        } else {
            VolcanoActivity::Dormant
        }
    })
}

pub(super) fn natural_eruption_eligible(game: &Game, plot: PlotId) -> bool {
    if let Some(wonder) = volcanic_wonder(game, plot) {
        return wonder.tiles.first() == Some(&plot)
            && !current_eruptions(game).any(|source| wonder.tiles.contains(&source));
    }
    ordinary_site(game, plot).is_some_and(|site| {
        site.name_ordinal.is_some() && site.active(&game.systems.environment, game.turn)
    }) && ordinary_volcano(game, plot)
        && !current_eruptions(game).any(|source| source == plot)
}

fn roll(seed: u64, turn: u32, plot: PlotId, salt: u64) -> u64 {
    let time_and_place = (u64::from(turn) << 32) | u64::from(plot.0);
    mix_u64(seed ^ time_and_place ^ salt)
}

pub(super) fn update_volcano_activity(game: &mut Game, expected_turns: u32) {
    game.systems
        .environment
        .volcano_erupting_through
        .retain(|_, through| game.turn <= *through);
    register_authored_sites(game);
    let environment = &game.systems.environment;
    let ordinary: Vec<_> = environment
        .volcano_sites
        .iter()
        .flatten()
        .enumerate()
        .filter(|(_, site)| ordinary_volcano(game, site.plot))
        .map(|(index, site)| {
            (
                index,
                site.name_ordinal.is_some(),
                site.active(environment, game.turn),
            )
        })
        .collect();
    let named = ordinary.iter().filter(|&&(_, named, _)| named).count() as u64;
    if named == 0 || expected_turns == 0 {
        return;
    }
    let active = ordinary.iter().filter(|&&(_, _, active)| active).count() as u64;
    let total = ordinary.len() as u64;
    let wonders = game
        .systems
        .geography
        .wonders
        .values()
        .filter(|wonder| VolcanoProfile::for_wonder(wonder.kind).is_some())
        .count() as u64;
    let percent = 100 * (active + wonders) / (total + wonders);
    let intensity = usize::from(u8::from(environment.disaster_intensity));
    let target = [45, 60, 70, 80, 95][intensity];
    let activating = percent < target;
    let mut bound = u64::from(expected_turns) / (2 * total);
    let choices = if activating {
        if named <= active {
            return;
        }
        let deficit = (target - percent) * named / 100;
        if deficit >= 2 {
            bound /= deficit;
        }
        named - active
    } else if active > 0 {
        active
    } else {
        return;
    };
    if game.rng.gameplay.native_below(bound as u16) != 0 {
        return;
    }
    let selected = game.rng.gameplay.native_below(choices as u16);
    let Some((index, _, _)) = ordinary
        .into_iter()
        .filter(|&(_, named, active)| named && active != activating)
        .nth(selected as usize)
    else {
        return;
    };
    let environment = &mut game.systems.environment;
    let site = &mut environment.volcano_sites.as_mut().unwrap()[index];
    site.active_since = activating.then_some(game.turn);
    environment.volcano_active_until.remove(&site.plot);
}

#[derive(Clone, Copy)]
struct EruptionDefinition {
    wonder: Option<NaturalWonder>,
    severity: u32,
    occurrence_tenths: [u32; 5],
}

const ERUPTIONS: [EruptionDefinition; 6] = [
    EruptionDefinition {
        wonder: Some(NaturalWonder::MountKilimanjaro),
        severity: 1,
        occurrence_tenths: [20, 30, 40, 60, 40],
    },
    EruptionDefinition {
        wonder: Some(NaturalWonder::MountKilimanjaro),
        severity: 2,
        occurrence_tenths: [10, 20, 25, 40, 60],
    },
    EruptionDefinition {
        wonder: Some(NaturalWonder::MountVesuvius),
        severity: 3,
        occurrence_tenths: [30, 50, 70, 90, 90],
    },
    EruptionDefinition {
        wonder: None,
        severity: 1,
        occurrence_tenths: [20, 30, 40, 60, 20],
    },
    EruptionDefinition {
        wonder: None,
        severity: 2,
        occurrence_tenths: [10, 20, 25, 40, 40],
    },
    EruptionDefinition {
        wonder: None,
        severity: 3,
        occurrence_tenths: [5, 10, 15, 20, 60],
    },
];

pub(super) fn eruption_tickets(game: &Game) -> Vec<(PlotId, u32, i64)> {
    let intensity = usize::from(u8::from(game.systems.environment.disaster_intensity));
    let environment = &game.systems.environment;
    let previous: BTreeSet<_> = environment
        .events
        .iter()
        .filter_map(|event| match *event {
            Event::Disaster {
                kind: DisasterKind::Volcano,
                epicenter,
                severity,
                ..
            } => Some((epicenter, severity)),
            _ => None,
        })
        .collect();
    let ordinary: Vec<_> = environment
        .volcano_sites
        .iter()
        .flatten()
        .filter_map(|site| {
            (site.name_ordinal.is_some()
                && site.active(environment, game.turn)
                && ordinary_volcano(game, site.plot))
            .then_some(site.plot)
        })
        .collect();
    let mut tickets = Vec::new();
    for definition in ERUPTIONS {
        let base = definition.occurrence_tenths[intensity];
        let grade = definition.severity;
        let weight = |erupted| i64::from(if erupted { base } else { base * 130 / 100 });
        if let Some(kind) = definition.wonder {
            // Wonder IDs are allocated in the order the map places them.
            tickets.extend(
                game.systems
                    .geography
                    .wonders
                    .values()
                    .filter(|wonder| wonder.kind == kind)
                    .filter_map(|wonder| {
                        let &plot = wonder.tiles.first()?;
                        let erupted = wonder
                            .tiles
                            .iter()
                            .any(|&tile| previous.contains(&(tile, grade)));
                        Some((plot, grade, weight(erupted)))
                    }),
            );
        } else {
            tickets.extend(
                ordinary
                    .iter()
                    .map(|&plot| (plot, grade, weight(previous.contains(&(plot, grade))))),
            );
        }
    }
    tickets
}

pub(super) fn volcanic_footprint(game: &Game, epicenter: PlotId, severity: u32) -> Vec<PlotId> {
    if game.board.get(epicenter).is_none() {
        return Vec::new();
    }
    let wonder = volcanic_wonder(game, epicenter);
    let source = wonder.map_or_else(
        || BTreeSet::from([epicenter]),
        |wonder| wonder.tiles.clone(),
    );
    let mut affected: BTreeSet<_> = source
        .iter()
        .flat_map(|&plot| game.board.neighbors(plot))
        .filter(|plot| !source.contains(plot))
        .collect();
    if wonder.is_none() && !ordinary_volcano(game, epicenter) {
        // Scripted impacts at arbitrary coordinates retain their center and adjacent tiles.
        affected.insert(epicenter);
        return affected.into_iter().collect();
    }

    let kind = wonder.map(|wonder| wonder.kind);
    let intensity = game.systems.environment.disaster_intensity;
    let heavy = matches!(
        intensity,
        DisasterIntensity::Heavy | DisasterIntensity::Hyperreal
    );
    let wide = kind == Some(NaturalWonder::MountVesuvius) && severity == 3
        || heavy
            && (severity == 3 || kind == Some(NaturalWonder::MountKilimanjaro) && severity == 2);
    if wide {
        let anchor = source.first().unwrap();
        let salt = OUTER_RING_SALT ^ u64::from(anchor.0).rotate_left(17);
        let outer: BTreeSet<_> = affected
            .iter()
            .flat_map(|&plot| game.board.neighbors(plot))
            .filter(|plot| !source.contains(plot) && !affected.contains(plot))
            .filter(|&plot| roll(game.seed, game.turn, plot, salt).is_multiple_of(3))
            .collect();
        affected.extend(outer);
    }
    affected.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diplomacy::{GovernorKind, Promotion};
    use crate::model::ImprovementKind;
    use crate::{
        hex::Board,
        rng::Rng,
        setup::{GameConfig, new_game},
    };

    const ERUPTION_SOURCE: PlotId = PlotId(96);

    fn fixture(plots: &[PlotId]) -> Game {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.turn = 10;
        game.board = Board::new(16, 12, false, Plot::default());
        game.systems.geography.wonders.clear();
        game.systems.environment.hazards.clear();
        game.systems.environment.events.clear();
        game.systems.environment.volcano_sites =
            Some(plots.iter().copied().map(VolcanoSite::new).collect());
        for &plot in plots {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
            game.systems
                .environment
                .hazards
                .entry(plot)
                .or_default()
                .volcano = true;
        }
        game
    }

    #[test]
    fn authored_registration_tracks_hazard_and_terrain_edits_in_plot_order() {
        let (first, second, third, fourth) = (PlotId(90), PlotId(20), PlotId(70), PlotId(10));
        let mut game = fixture(&[first]);
        let register = |game: &mut Game| {
            register_authored_sites(game);
            game.systems
                .environment
                .volcano_sites
                .iter()
                .flatten()
                .map(|site| site.plot)
                .collect::<Vec<_>>()
        };
        let hazards = &mut game.systems.environment.hazards;
        for plot in [third, second] {
            hazards.entry(plot).or_default().volcano = true;
        }
        hazards.get_mut(&third).unwrap().submerged = true;
        game.board.get_mut(third).unwrap().terrain = Terrain::Mountain;
        assert_eq!(register(&mut game), [first]);

        game.board.get_mut(second).unwrap().terrain = Terrain::Mountain;
        game.systems
            .environment
            .hazards
            .values_mut()
            .for_each(|hazard| hazard.submerged = false);
        assert_eq!(register(&mut game), [first, second, third]);

        game.systems.environment.volcano_sites = None;
        let mut game = serde_json::from_slice::<Game>(&serde_json::to_vec(&game).unwrap()).unwrap();
        game.board.get_mut(fourth).unwrap().terrain = Terrain::Mountain;
        let hazards = &mut game.systems.environment.hazards;
        hazards.insert(
            fourth,
            HazardMetadata {
                volcano: true,
                ..Default::default()
            },
        );
        assert_eq!(register(&mut game), [fourth, second, third, first]);
        assert_eq!(register(&mut game), [fourth, second, third, first]);
    }

    fn impact_fixture(seed: u64) -> Game {
        let mut game = fixture(&[ERUPTION_SOURCE]);
        game.board = Board::new(
            16,
            12,
            true,
            Plot {
                terrain: Terrain::Mountain,
                ..Plot::default()
            },
        );
        game.rng.gameplay = Rng::stock_gameplay(seed);
        game.systems.environment.disaster_intensity = DisasterIntensity::Heavy;
        game.units = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
        }
        game
    }

    fn run_eruption(rules: &Ruleset, game: &mut Game, severity: u32, draws: usize) -> Vec<PlotId> {
        let mut expected = game.rng.clone();
        for _ in 0..draws {
            expected.gameplay.next_u64();
        }
        resolve_scheduled_eruption(
            rules,
            game,
            DisasterOccurrence::new(DisasterKind::Volcano, ERUPTION_SOURCE, severity),
        );
        assert_eq!(game.rng, expected);
        let Some(Event::Disaster {
            turn,
            kind: DisasterKind::Volcano,
            epicenter: ERUPTION_SOURCE,
            severity: recorded_severity,
            affected,
            river: None,
        }) = game.systems.environment.events.last()
        else {
            panic!("expected scheduled eruption");
        };
        assert_eq!((*turn, *recorded_severity), (game.turn, severity));
        affected.clone()
    }

    fn add_eruption_unit(game: &mut Game, plot: PlotId, kind: UnitKind) -> UnitId {
        let owner = game.active_player;
        let unit = game.units.insert(Unit {
            owner,
            kind,
            plot,
            hp: 100,
            standing_order: StandingOrder::MoveTo {
                destination: ERUPTION_SOURCE,
                allow_attack: false,
            },
            ..Unit::default()
        });
        game.players.get_mut(owner).unwrap().units.push(unit);
        unit
    }

    #[test]
    fn gentle_eruption_rolls_by_row_and_converts_only_eligible_land() {
        let rules = Ruleset::stock();
        let mut game = impact_fixture(1);
        let (woods, coast, floodplain, soil, oasis, outer) = (
            PlotId(112),
            PlotId(97),
            PlotId(80),
            PlotId(111),
            PlotId(127),
            PlotId(110),
        );
        game.systems.environment.climate_phase = 7;
        for (plot, terrain, feature, resource) in [
            (
                woods,
                Terrain::Grassland,
                Some(Feature::Woods),
                ResourceKind::Deer,
            ),
            (coast, Terrain::Coast, None, ResourceKind::Fish),
            (
                floodplain,
                Terrain::Grassland,
                Some(Feature::Floodplains),
                ResourceKind::Wheat,
            ),
            (soil, Terrain::Grassland, None, ResourceKind::Diamonds),
            (
                oasis,
                Terrain::Desert,
                Some(Feature::Oasis),
                ResourceKind::Wheat,
            ),
            (
                outer,
                Terrain::Desert,
                Some(Feature::Oasis),
                ResourceKind::Wheat,
            ),
        ] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.terrain = terrain;
            tile.feature = feature;
            tile.resource = Some(resource);
            tile.original_vegetation = crate::vegetation::initial(feature);
        }
        game.board.get_mut(woods).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::LumberMill,
            pillaged: false,
        });
        game.systems.environment.hazards.insert(
            soil,
            HazardMetadata {
                volcanic_soil: true,
                fertility: Yields {
                    food: 500,
                    ..Yields::ZERO
                },
                ..HazardMetadata::default()
            },
        );

        // Six adjacent damage rolls, two zero-chance outer rolls, four fertility rolls.
        assert_eq!(run_eruption(&rules, &mut game, 1, 12), [coast, soil, woods]);
        let tile = game.board.get(woods).unwrap();
        assert_eq!(tile.feature, None);
        assert_eq!(tile.improvement, None);
        assert_eq!(
            tile.original_vegetation,
            OriginalVegetation::Removed(VegetationKind::Woods)
        );
        assert_eq!(tile.resource, None);
        assert_eq!(game.board.get(coast).unwrap().resource, None);
        for plot in [floodplain, oasis, outer] {
            let tile = game.board.get(plot).unwrap();
            assert_eq!(tile.resource, Some(ResourceKind::Wheat));
            assert!(!game.systems.environment.hazards.contains_key(&plot));
        }
        let hazards = &game.systems.environment.hazards;
        assert!(!hazards.contains_key(&coast));
        assert!(hazards[&woods].volcanic_soil);
        assert_eq!(hazards[&woods].fertility.food, 0);
        assert_eq!(hazards[&woods].fertility.production, 100);
        assert_eq!(
            hazards[&woods].fertility,
            hazards[&woods].desertifiable_fertility
        );
        assert_eq!(hazards[&soil].fertility.food, 600);
        assert_eq!(hazards[&soil].desertifiable_fertility.food, 100);
        assert_eq!(
            game.board.get(soil).unwrap().resource,
            Some(ResourceKind::Diamonds)
        );
        assert!(!hazards[&ERUPTION_SOURCE].volcanic_soil);
    }

    #[test]
    fn catastrophic_eruption_rolls_separate_unit_garrison_and_wall_damage() {
        let rules = Ruleset::stock();
        let mut game = impact_fixture(0);
        let plot = PlotId(112);
        let owner = game.active_player;
        let city = game.cities.insert(City {
            owner,
            plot,
            territory: [plot].into(),
            population: 5,
            hp: 30,
            ..City::default()
        });
        let district = game.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            buildings: [crate::model::BuildingKind::AncientWalls]
                .into_iter()
                .collect(),
            ..District::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(city);
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.owner = Some(owner);
        tile.city = Some(city);
        tile.district = Some(district);
        let city_state = game.cities.get_mut(city).unwrap();
        city_state.districts.push(district);
        let food = city_state.food;
        let capacity = crate::fortifications::capacity(&rules, &game, city);
        let city_state = game.cities.get_mut(city).unwrap();
        city_state.outer_defense.damage = capacity - 12;
        city_state.outer_defense.last_damage_turn = Some(game.turn - 1);
        let military = add_eruption_unit(&mut game, plot, UnitKind::Warrior);
        let civilian = add_eruption_unit(&mut game, plot, UnitKind::Builder);
        let mut fully_damaged = game.clone();
        let damaged_city = fully_damaged.cities.get_mut(city).unwrap();
        damaged_city.hp = 0;
        damaged_city.outer_defense.damage = capacity;
        let mut reinforced = game.clone();
        reinforced
            .players
            .get_mut(owner)
            .unwrap()
            .governors
            .push(Governor {
                city: Some(city),
                promotions: [Promotion::ReinforcedMaterials].into(),
                ..Governor::new(GovernorKind::Liang)
            });

        // Nine damage rolls, three successful HP magnitudes, three fertility rolls.
        assert_eq!(run_eruption(&rules, &mut game, 2, 15), [plot]);
        let city_state = game.cities.get(city).unwrap();
        assert_eq!(city_state.population, 4);
        assert_eq!(city_state.food, food);
        assert_eq!(city_state.hp, 0);
        assert_eq!(city_state.outer_defense.damage, capacity);
        assert_eq!(city_state.outer_defense.last_damage_turn, Some(game.turn));
        let unit = game.units.get(military).unwrap();
        assert_eq!(unit.hp, 44);
        assert_eq!(unit.standing_order, StandingOrder::None);
        assert_eq!(unit.recovery_eligible, Some(false));
        assert_eq!(game.units.get(civilian).unwrap().hp, 100);
        assert_eq!(
            game.systems.environment.hazards[&plot].fertility.production,
            100
        );
        assert!(game.systems.congress.opportunities.is_empty());

        // Reinforced Materials prevents the two defensive magnitude draws.
        assert_eq!(run_eruption(&rules, &mut reinforced, 2, 13), [plot]);
        let city_state = reinforced.cities.get(city).unwrap();
        assert_eq!(city_state.population, 4);
        assert_eq!(city_state.hp, 30);
        assert_eq!(city_state.outer_defense.damage, capacity - 12);
        assert_eq!(
            city_state.outer_defense.last_damage_turn,
            Some(reinforced.turn - 1)
        );
        assert_eq!(reinforced.units.get(military).unwrap().hp, 44);

        // Saturated walls skip their draw. A positive Garrison damage roll
        // still updates the clock when the Garrison is already at 0 HP.
        assert_eq!(run_eruption(&rules, &mut fully_damaged, 2, 14), [plot]);
        let city_state = fully_damaged.cities.get(city).unwrap();
        assert_eq!(city_state.hp, 0);
        assert_eq!(city_state.outer_defense.damage, capacity);
        assert_eq!(
            city_state.outer_defense.last_damage_turn,
            Some(fully_damaged.turn)
        );
    }

    #[test]
    fn megacolossal_eruption_rolls_outer_plots_in_axial_order_without_fertility() {
        let rules = Ruleset::stock();
        let mut game = impact_fixture(0);
        let (west, east) = (PlotId(110), PlotId(98));
        for plot in [west, east] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Desert;
            tile.feature = Some(Feature::Oasis);
            tile.resource = Some(ResourceKind::Wheat);
        }
        let western = add_eruption_unit(&mut game, west, UnitKind::Warrior);
        let eastern = add_eruption_unit(&mut game, east, UnitKind::Warrior);

        assert_eq!(run_eruption(&rules, &mut game, 3, 19), [west]);
        assert_eq!(game.units.get(western).unwrap().hp, 24);
        assert_eq!(game.units.get(eastern).unwrap().hp, 100);
        for plot in [west, east] {
            assert_eq!(
                game.board.get(plot).unwrap().resource,
                Some(ResourceKind::Wheat)
            );
            assert!(!game.systems.environment.hazards.contains_key(&plot));
        }
    }

    #[test]
    fn vesuvius_counts_outlying_population_and_civilian_deaths_toward_aid() {
        let rules = Ruleset::stock();
        let mut game = impact_fixture(0);
        geography::place_wonder(
            &mut game,
            NaturalWonder::MountVesuvius,
            [ERUPTION_SOURCE].into(),
        )
        .unwrap();
        let (city_plot, east, northeast) = (PlotId(98), PlotId(97), PlotId(112));
        let owner = game.active_player;
        let city = game.cities.insert(City {
            owner,
            plot: city_plot,
            territory: [city_plot, east, northeast].into(),
            population: 3,
            hp: 200,
            ..City::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(city);
        for plot in [city_plot, east, northeast] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Grassland;
            tile.owner = Some(owner);
        }
        game.board.get_mut(city_plot).unwrap().city = Some(city);
        let first = add_eruption_unit(&mut game, east, UnitKind::Builder);
        let second = add_eruption_unit(&mut game, northeast, UnitKind::Builder);

        let mut fewer_casualties = game.clone();
        crate::lifecycle::remove_unit(&rules, &mut fewer_casualties, second);
        assert_eq!(
            run_eruption(&rules, &mut fewer_casualties, 3, 26),
            [east, northeast]
        );
        assert!(fewer_casualties.systems.congress.opportunities.is_empty());

        assert_eq!(run_eruption(&rules, &mut game, 3, 26), [east, northeast]);
        assert_eq!(game.cities.get(city).unwrap().population, 1);
        assert_eq!(game.cities.get(city).unwrap().hp, 200);
        assert!(game.units.get(first).is_none() && game.units.get(second).is_none());
        let held: Vec<_> = game
            .units
            .units_for_owner_in_slot_order_including_held(owner)
            .filter_map(|(id, unit, facts)| facts.is_some().then_some((id, unit.hp)))
            .collect();
        assert_eq!(held, [(first, 100), (second, 100)]);
        assert!(
            game.systems
                .congress
                .opportunities
                .iter()
                .any(|opportunity| {
                    opportunity.kind == crate::congress::EmergencyKind::Aid { victim: owner }
                })
        );
    }

    #[test]
    fn a_new_gentle_eruption_replaces_a_longer_ongoing_eruption() {
        let rules = Ruleset::stock();
        let mut game = impact_fixture(0);
        assert!(run_eruption(&rules, &mut game, 3, 0).is_empty());
        game.turn += 1;
        assert_eq!(
            volcano_activity(&game, ERUPTION_SOURCE),
            Some(VolcanoActivity::Erupting)
        );
        assert!(run_eruption(&rules, &mut game, 1, 0).is_empty());
        game.turn += 1;
        update_volcano_activity(&mut game, 0);
        assert_eq!(
            volcano_activity(&game, ERUPTION_SOURCE),
            Some(VolcanoActivity::Dormant)
        );
        assert!(game.systems.environment.volcano_erupting_through.is_empty());
        assert_eq!(game.systems.environment.events.len(), 2);
    }

    #[test]
    fn a_discovered_site_with_no_available_name_consumes_no_draw_or_retry() {
        let plots: Vec<_> = (0..=u32::from(super::super::volcano_names::COUNT))
            .map(PlotId)
            .collect();
        let mut game = fixture(&plots);
        let actor = game.active_player;
        let site = *plots.last().unwrap();
        let sites = game.systems.environment.volcano_sites.as_mut().unwrap();
        for (ordinal, other) in sites.iter_mut().enumerate().take(plots.len() - 1) {
            other.name_ordinal = Some(ordinal as u8);
            other.discoverer = Some(actor);
        }
        let before = game.rng.gameplay.clone();
        discover_volcano(&mut game, actor, site);
        assert_eq!(game.rng.gameplay, before);
        assert_eq!(ordinary_site(&game, site).unwrap().discoverer, Some(actor));
        assert_eq!(ordinary_site(&game, site).unwrap().name_ordinal, None);
        game.systems.environment.volcano_sites.as_mut().unwrap()[0].name_ordinal = None;
        discover_volcano(&mut game, actor, site);
        assert_eq!(game.rng.gameplay, before);
        assert_eq!(ordinary_site(&game, site).unwrap().name_ordinal, None);
        assert!(!pending_volcanoes(&Ruleset::stock(), &mut game).contains(&site));
    }

    #[test]
    fn exhausted_civilization_pool_falls_back_to_ascending_unreserved_ordinals() {
        let mut game = fixture(&[PlotId(90), PlotId(20)]);
        let actor = game.active_player;
        let rival = game.players.ids().find(|&id| id != actor).unwrap();
        game.players.get_mut(actor).unwrap().civilization =
            Some(PlayerCivilization::Major(CivilizationKind::India));
        let rival = game.players.get_mut(rival).unwrap();
        rival.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        rival.alive = false;
        let mut expected = game.rng.gameplay.clone();
        expected.below(1).unwrap();
        discover_volcano(&mut game, actor, PlotId(90));
        assert_eq!(
            ordinary_site(&game, PlotId(90)).unwrap().name_ordinal,
            Some(10)
        );
        let fallback: Vec<_> = (0..118)
            .filter(|name| ![10, 25, 47, 77, 101, 113].contains(name))
            .collect();
        let index = expected.below(fallback.len() as u32).unwrap() as usize;
        discover_volcano(&mut game, actor, PlotId(20));
        assert_eq!(
            ordinary_site(&game, PlotId(20)).unwrap().name_ordinal,
            Some(fallback[index])
        );
        assert_eq!(game.rng.gameplay, expected);
    }

    #[test]
    fn activation_indexes_only_named_dormant_sites_in_placement_order() {
        let mut game = fixture(&[PlotId(90), PlotId(20), PlotId(70)]);
        let before = game.rng.gameplay.clone();
        update_volcano_activity(&mut game, 500);
        assert_eq!(game.rng.gameplay, before);
        let sites = game.systems.environment.volcano_sites.as_mut().unwrap();
        for (index, ordinal) in [(0, 0), (2, 1)] {
            sites[index].name_ordinal = Some(ordinal);
            sites[index].discoverer = Some(game.active_player);
        }
        update_volcano_activity(&mut game, 0);
        assert_eq!(game.rng.gameplay, before);

        game.rng.gameplay = crate::rng::Rng::stock_gameplay(0);
        let mut expected = game.rng.gameplay.clone();
        assert_eq!(expected.native_below(0), 0);
        assert_eq!(expected.native_below(2), 1);
        update_volcano_activity(&mut game, 5);
        assert_eq!(game.rng.gameplay, expected);
        assert_eq!(ordinary_site(&game, PlotId(90)).unwrap().active_since, None);
        assert_eq!(ordinary_site(&game, PlotId(20)).unwrap().active_since, None);
        assert_eq!(
            ordinary_site(&game, PlotId(70)).unwrap().active_since,
            Some(game.turn)
        );
    }

    #[test]
    fn deactivation_index_can_exceed_named_active_sites() {
        let mut game = fixture(&[PlotId(90), PlotId(20)]);
        let sites = game.systems.environment.volcano_sites.as_mut().unwrap();
        sites[0].name_ordinal = Some(0);
        sites[0].discoverer = Some(game.active_player);
        for site in sites {
            site.active_since = Some(game.turn);
        }
        game.rng.gameplay = crate::rng::Rng::stock_gameplay(0);
        let mut expected = game.rng.gameplay.clone();
        assert_eq!(expected.native_below(0), 0);
        assert_eq!(expected.native_below(2), 1);
        update_volcano_activity(&mut game, 3);
        assert_eq!(game.rng.gameplay, expected);
        for plot in [PlotId(90), PlotId(20)] {
            assert_eq!(
                ordinary_site(&game, plot).unwrap().active_since,
                Some(game.turn)
            );
        }
    }

    #[test]
    fn eruption_weights_use_the_history_of_each_site_and_exact_grade() {
        let (first, second, unnamed) = (PlotId(90), PlotId(20), PlotId(70));
        let mut game = fixture(&[first, second, unnamed]);
        let rules = Ruleset::stock();
        let environment = &mut game.systems.environment;
        environment.disaster_intensity = DisasterIntensity::Moderate;
        let sites = environment.volcano_sites.as_mut().unwrap();
        for (ordinal, site) in sites.iter_mut().enumerate() {
            site.active_since = Some(1);
            if site.plot != unnamed {
                site.discoverer = Some(game.active_player);
                site.name_ordinal = Some(ordinal as u8);
            }
        }
        resolve_disaster(&rules, &mut game, DisasterKind::Volcano, first, 2);
        assert_eq!(
            eruption_tickets(&game),
            [
                (first, 1, 52),
                (second, 1, 52),
                (first, 2, 25),
                (second, 2, 32),
                (first, 3, 19),
                (second, 3, 19)
            ],
        );
        game.systems.environment.climate_phase = 7;
        game.world.co2 = i32::MAX;
        assert_eq!(eruption_tickets(&game)[2], (first, 2, 25));
        game.turn += 1;
        game.systems.environment.volcano_sites.as_mut().unwrap()[0].active_since = None;
        assert_eq!(
            eruption_tickets(&game),
            [(second, 1, 52), (second, 2, 32), (second, 3, 19)],
        );
    }

    #[test]
    fn mountainless_island_gains_an_inland_volcano_and_tiny_island_stays_passable() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.units = Default::default();
        game.systems.geography = Default::default();
        game.board = Board::new(
            11,
            7,
            false,
            Plot {
                terrain: Terrain::Ocean,
                ..Plot::default()
            },
        );
        let inland = PlotId(36);
        let tiny_island = PlotId(42);
        let ring = game.board.neighbors(inland);
        assert_eq!(ring.len(), 6);
        for plot in ring.iter().copied().chain([inland, tiny_island]) {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        let reserved = BTreeSet::new();
        geography::initialize_preserving(&rules, &mut game, &reserved, Some(&BTreeSet::new()));
        assert_ne!(
            geography::continent(&game, inland),
            geography::continent(&game, tiny_island)
        );

        prepare_volcano_mountains(&mut game, &reserved);
        init_game(&mut game);

        assert!(ordinary_volcano(&game, inland));
        assert!(ring.into_iter().all(|plot| {
            query::is_passable_land(game.board.get(plot).unwrap())
                && !game.board.has_cliff(inland, plot)
        }));
        assert!(query::is_passable_land(
            game.board.get(tiny_island).unwrap()
        ));
        assert!(!game.systems.environment.hazards[&tiny_island].volcano);
    }
}
