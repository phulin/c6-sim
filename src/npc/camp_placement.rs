use super::{camps::open_outpost_site, *};
use crate::{
    geography::ContinentId,
    hex::{Board, Hex},
    ids::Id,
    query::is_water,
    rng::Rng,
    setup::GameDifficulty,
};
use std::collections::VecDeque;

const CAMPS_PER_MAJOR: u128 = 3;
const FIRST_PLACEMENT_PERCENT: u128 = 33;
const CITY_RADIUS: u32 = 4;
const CAMP_RADIUS: u32 = 7;
const MIN_REGION_SIZE: usize = 11;

pub(super) fn attempt_count(game: &Game) -> usize {
    let major_seats = game.systems.culture.initial_major_count.map_or_else(
        || {
            game.players
                .iter()
                .filter(|(_, p)| p.kind == PlayerKind::Major)
                .count() as u128
        },
        u128::from,
    );
    let max_desired = major_seats * CAMPS_PER_MAJOR;
    let active_camps = game.world.camps.len() as u128;
    if active_camps >= max_desired {
        return 0;
    }
    let mut visible = vec![false; game.board.plots.len()];
    for (_, player) in game.players.iter().filter(|(_, player)| {
        player.alive && !matches!(player.kind, PlayerKind::Barbarian | PlayerKind::CityState)
    }) {
        mark_visible(&mut visible, &player.visible);
    }
    let (mut land, mut invisible) = (0usize, 0usize);
    for (tile, visible) in game.board.plots.iter().zip(visible) {
        if !is_water(tile) {
            land += 1;
            invisible += usize::from(!visible);
        }
    }
    let desired = max_desired * invisible as u128 / land.max(1) as u128;
    let deficit = desired.saturating_sub(active_camps);
    if game.systems.npc.camp_history.is_empty() && game.world.camps.is_empty() {
        (deficit * FIRST_PLACEMENT_PERCENT / 100) as usize
    } else {
        usize::from(deficit > 0)
    }
}

fn mark_visible(visible: &mut [bool], plots: &crate::model::SightMembership) {
    for plot in plots.iter() {
        if let Some(value) = visible.get_mut(plot.index()) {
            *value = true;
        }
    }
}

fn human_city_radius(level: GameDifficulty) -> u32 {
    let extra = match level {
        GameDifficulty::Settler => 3,
        GameDifficulty::Chieftain => 2,
        GameDifficulty::Warlord => 1,
        _ => 0,
    };
    CITY_RADIUS + extra
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Region {
    Map(usize),
    Continent(ContinentId),
    Landmass(PlotId),
}

#[derive(Default)]
struct Landmasses {
    labels: Vec<Option<usize>>,
    regions: Vec<(PlotId, usize)>,
    pending: Vec<PlotId>,
}

impl Landmasses {
    fn region(&mut self, board: &Board, origin: PlotId) -> (PlotId, usize) {
        if self.labels.is_empty() {
            self.labels.resize(board.plots.len(), None);
        }
        if let Some(label) = self.labels[origin.index()] {
            return self.regions[label];
        }

        let geometry = board.geometry();
        let label = self.regions.len();
        let mut first = origin;
        self.pending.push(origin);
        self.labels[origin.index()] = Some(label);
        let mut size = 0;
        while let Some(from) = self.pending.pop() {
            first = first.min(from);
            size += 1;
            let mut neighbors = [PlotId(0); 6];
            for &next in geometry.neighbors_into(from, &mut neighbors) {
                if self.labels[next.index()].is_none() && !is_water(&board.plots[next.index()]) {
                    self.labels[next.index()] = Some(label);
                    self.pending.push(next);
                }
            }
        }

        // Landmass tie order uses the first plot in board order even when the
        // candidate that triggered the search is elsewhere on the landmass.
        let region = (first, size);
        self.regions.push(region);
        region
    }
}

#[derive(Clone, Copy, Default)]
struct CityProximity {
    farthest: u32,
    blocked: bool,
}

fn spacing_scores(board: &Board, history: &[PlotId]) -> Vec<u32> {
    if history.is_empty() {
        return vec![0; board.plots.len()];
    }

    // The ordinary game retains the coordinates of deactivated tribes. Every
    // placement is one source, so two former tribes at the same plot count as
    // two nearest tribes. Each plot also needs its nearest placement distance.
    let mut nearest = vec![[None; 2]; board.plots.len()];
    let mut queue = VecDeque::new();
    let mut record = |plot: PlotId, tribe, distance, queue: &mut VecDeque<_>| {
        let [first, second] = &mut nearest[plot.index()];
        if first.is_none() {
            *first = Some((tribe, distance));
        } else if second.is_none() && first.is_some_and(|(source, _)| source != tribe) {
            *second = Some((tribe, distance));
        } else {
            return;
        }
        queue.push_back((plot, tribe, distance));
    };
    for (tribe, &plot) in history.iter().enumerate() {
        if board.get(plot).is_some() {
            record(plot, tribe, 0u32, &mut queue);
        }
    }
    let geometry = board.geometry();
    while let Some((plot, tribe, distance)) = queue.pop_front() {
        let mut neighbors = [PlotId(0); 6];
        for &next in geometry.neighbors_into(plot, &mut neighbors) {
            // A third tribe cannot beat the first two via this plot, so there
            // is no need to propagate its label past here.
            record(next, tribe, distance + 1, &mut queue);
        }
    }

    nearest
        .into_iter()
        .map(|[first, second]| match (first, second) {
            (Some((_, first)), Some((_, second))) => first.saturating_mul(2).saturating_add(second),
            (Some((_, first)), None) => first.saturating_mul(2).saturating_sub(1),
            (None, _) => 0,
        })
        .collect()
}

#[derive(Clone, Copy)]
struct OffsetPoint {
    column: u64,
    row: u32,
}

impl OffsetPoint {
    fn new(plot: PlotId, width: u32) -> Self {
        let row = plot.0 / width;
        Self {
            column: 2 * u64::from(plot.0 % width) + u64::from(row % 2),
            row,
        }
    }

    fn distance(self, to: Self, circumference: Option<u64>) -> u32 {
        let mut horizontal = self.column.abs_diff(to.column);
        if let Some(circumference) = circumference {
            horizontal = horizontal.min(circumference - horizontal);
        }
        let vertical = u64::from(self.row.abs_diff(to.row));
        // Each diagonal step advances one row and one doubled column. A
        // horizontal step spans two doubled columns.
        vertical.max((horizontal + vertical) / 2) as u32
    }
}

enum Spacing<'a> {
    Direct {
        board: &'a Board,
        placements: Vec<OffsetPoint>,
    },
    Precomputed(Vec<u32>),
}

impl<'a> Spacing<'a> {
    fn new(board: &'a Board, history: &[PlotId], candidates: usize) -> Self {
        // Use the full-board search when pairwise distances would grow much
        // faster than the board. Stock maps usually have few eligible sites.
        if (!history.is_empty() && board.geometry().plot_count() != board.plots.len())
            || candidates.saturating_mul(history.len()) > board.plots.len().saturating_mul(8)
        {
            Self::Precomputed(spacing_scores(board, history))
        } else {
            Self::Direct {
                board,
                placements: history
                    .iter()
                    .copied()
                    .filter(|&plot| board.get(plot).is_some())
                    .map(|plot| OffsetPoint::new(plot, board.width))
                    .collect(),
            }
        }
    }

    fn score(&self, plot: PlotId) -> u32 {
        let (board, placements) = match self {
            Self::Direct { board, placements } => (board, placements),
            Self::Precomputed(scores) => return scores[plot.index()],
        };
        if placements.is_empty() {
            return 0;
        }
        let point = OffsetPoint::new(plot, board.width);
        let circumference = board.wrap_x.then_some(2 * u64::from(board.width));
        let (mut first, mut second) = (u32::MAX, u32::MAX);
        for &placement in placements {
            let distance = point.distance(placement, circumference);
            second = second.min(first.max(distance));
            first = first.min(distance);
        }
        if placements.len() == 1 {
            first.saturating_mul(2).saturating_sub(1)
        } else {
            first.saturating_mul(2).saturating_add(second)
        }
    }
}

/// Visit each plot in the disk once, even when opposite sides of the disk wrap
/// to the same column.
fn visit_nearby(board: &Board, origin: PlotId, radius: u32, mut visit: impl FnMut(PlotId, u32)) {
    let geometry = board.geometry();
    let Some(center) = geometry.hex(origin) else {
        return;
    };
    let radius = radius as i32;
    for dr in -radius..=radius {
        let min_dq = (-radius).max(-dr - radius);
        let max_dq = radius.min(-dr + radius);
        let count = (max_dq - min_dq + 1) as u32;
        let count = if board.wrap_x {
            count.min(board.width)
        } else {
            count
        };
        for dq in min_dq..min_dq + count as i32 {
            let hex = Hex {
                q: center.q + dq,
                r: center.r + dr,
            };
            if let Some(plot) = geometry.id_at(hex) {
                let distance = if board.wrap_x && board.width <= 2 * radius as u32 {
                    geometry.distance(origin, plot).unwrap()
                } else {
                    center.distance(hex)
                };
                visit(plot, distance);
            }
        }
    }
}

fn cities_and_blockers(game: &Game) -> (Vec<CityProximity>, Vec<bool>) {
    let human = game.world.difficulty.filter(|settings| {
        game.players
            .get(settings.human_player)
            .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
    });
    let radius = human
        .map_or(CITY_RADIUS, |settings| human_city_radius(settings.level))
        .max(CAMP_RADIUS);
    let mut cities = vec![CityProximity::default(); game.board.plots.len()];
    let mut near_camp = vec![false; game.board.plots.len()];
    for &camp in game.world.camps.keys() {
        visit_nearby(&game.board, camp, CAMP_RADIUS, |plot, _| {
            near_camp[plot.index()] = true;
        });
    }
    for (_, city) in game.cities.iter().filter(|(_, city)| {
        game.players
            .get(city.owner)
            .is_some_and(|p| p.kind == PlayerKind::Major)
    }) {
        let exclusion = human
            .filter(|settings| settings.human_player == city.owner)
            .map_or(CITY_RADIUS, |settings| human_city_radius(settings.level));
        visit_nearby(&game.board, city.plot, radius, |plot, distance| {
            let proximity = &mut cities[plot.index()];
            proximity.farthest = proximity.farthest.max(distance);
            proximity.blocked |= distance < exclusion;
        });
    }
    (cities, near_camp)
}

pub(super) fn too_close_to_camp(game: &Game, plot: PlotId) -> bool {
    game.world.camps.keys().any(|&camp| {
        game.board
            .distance(camp, plot)
            .is_some_and(|distance| distance <= CAMP_RADIUS)
    })
}

pub(super) struct Candidates(BTreeMap<Region, Vec<PlotId>>);

impl Candidates {
    pub(super) fn find(game: &Game) -> Self {
        let geography = &game.systems.geography;
        let map_regions = geography.map_regions.as_ref().map(|partition| {
            let sizes = partition.footprint_sizes();
            let eligible = partition
                .regions
                .iter()
                .enumerate()
                .filter(|(_, region)| {
                    sizes.get(&region.id).copied().unwrap_or_default() >= MIN_REGION_SIZE
                        || region
                            .area
                            .and_then(|id| partition.areas.get(&id))
                            .is_some_and(|area| area.size >= MIN_REGION_SIZE)
                })
                .map(|(order, region)| (region.id, order))
                .collect::<BTreeMap<_, _>>();
            (&partition.plot_regions, eligible)
        });
        let mut region_sizes = BTreeMap::<_, usize>::new();
        if map_regions.is_none() {
            for (&plot, &continent) in &geography.continents {
                if game.board.get(plot).is_some_and(|tile| !is_water(tile)) {
                    *region_sizes.entry(continent).or_default() += 1;
                }
            }
        }
        let mut unavailable = vec![false; game.board.plots.len()];
        for (_, player) in game.players.iter().filter(|(_, p)| p.alive) {
            mark_visible(&mut unavailable, &player.visible);
        }
        for (_, unit) in game.units.iter() {
            if let Some(value) = unavailable.get_mut(unit.plot.index()) {
                *value = true;
            }
        }
        let (cities, near_camp) = cities_and_blockers(game);
        let candidates: Vec<_> = game
            .board
            .ids()
            .filter(|&plot| {
                let index = plot.index();
                !unavailable[index]
                    && !cities[index].blocked
                    && !near_camp[index]
                    && open_outpost_site(game, plot)
            })
            .collect();
        let spacing = Spacing::new(
            &game.board,
            &game.systems.npc.camp_history,
            candidates.len(),
        );
        let mut landmasses = Landmasses::default();
        let mut best = BTreeMap::<_, Vec<_>>::new();
        let mut highest = 0;
        for plot in candidates {
            let value = spacing
                .score(plot)
                .saturating_add(cities[plot.index()].farthest);
            if value < highest {
                continue;
            }
            let region = if let Some((plot_regions, eligible_regions)) = &map_regions {
                let Some(&order) = plot_regions
                    .get(&plot)
                    .and_then(|id| eligible_regions.get(id))
                else {
                    continue;
                };
                Region::Map(order)
            } else {
                let continent = geography.continents.get(&plot).copied();
                // Only competitive sites whose continent is too small or
                // missing need the fallback landmass to qualify.
                match continent {
                    Some(id) if region_sizes[&id] >= MIN_REGION_SIZE => Region::Continent(id),
                    _ => {
                        let (area, size) = landmasses.region(&game.board, plot);
                        if size < MIN_REGION_SIZE {
                            continue;
                        }
                        continent.map_or(Region::Landmass(area), Region::Continent)
                    }
                }
            };
            if value > highest {
                best.clear();
                highest = value;
            }
            best.entry(region).or_default().push(plot);
        }
        Self(best)
    }

    pub(super) fn draw(&mut self, rng: &mut Rng) -> Option<PlotId> {
        let mut weight = rng.below(self.0.values().map(|plots| plots.len() as u32).sum())?;
        let (region, plots) = self
            .0
            .iter()
            .find(|(_, plots)| {
                let len = plots.len() as u32;
                if weight < len {
                    true
                } else {
                    weight -= len;
                    false
                }
            })
            .expect("positive candidate weight");
        let plot = plots[rng.below(plots.len() as u32).unwrap() as usize];
        let region = *region;
        self.0.remove(&region);
        Some(plot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        environment::HazardMetadata,
        geography::map_regions::{Area, AreaId, MapRegion, MapRegionId, Partition},
        model::{City, Feature, Player, Plot, Terrain},
        rules::Ruleset,
        setup::{GameConfig, new_game},
    };

    fn flat_world() -> (Ruleset, Game) {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        game.board = Board::new(
            24,
            1,
            false,
            Plot {
                terrain: Terrain::Grassland,
                ..Default::default()
            },
        );
        game.systems.geography = Default::default();
        game.units = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.visible.clear();
        }
        (rules, game)
    }

    fn add_player(game: &mut Game, kind: PlayerKind) -> PlayerId {
        game.players.insert(Player {
            kind,
            alive: true,
            ..Default::default()
        })
    }

    fn reveal_except(game: &mut Game, plots: &[PlotId]) {
        game.players.get_mut(PlayerId(0)).unwrap().visible = game
            .board
            .ids()
            .filter(|plot| !plots.contains(plot))
            .collect();
    }

    #[test]
    fn invisible_land_scales_the_frozen_target_and_clearing_does_not_reset_first_placement() {
        let (_, mut game) = flat_world();
        let barbarian = add_player(&mut game, PlayerKind::Barbarian);
        let city_state = add_player(&mut game, PlayerKind::CityState);
        for id in [barbarian, city_state, PlayerId(3)] {
            game.players.get_mut(id).unwrap().visible = game.board.ids().collect();
        }
        game.players.get_mut(PlayerId(3)).unwrap().alive = false;
        for tile in &mut game.board.plots[20..] {
            tile.terrain = Terrain::Ocean;
        }
        game.board.plots[19].terrain = Terrain::Mountain;
        game.players.get_mut(PlayerId(0)).unwrap().visible = (0..10).map(PlotId).collect();
        assert_eq!(attempt_count(&game), 1); // floor(6 × 33%).
        game.players.get_mut(PlayerId(0)).unwrap().visible = (0..15).map(PlotId).collect();
        assert_eq!(attempt_count(&game), 0); // floor(3 × 33%).
        for plot in [PlotId(18), PlotId(17), PlotId(16)] {
            crate::npc::place_camp(&mut game, plot).unwrap();
        }
        assert_eq!(attempt_count(&game), 0);
        for plot in [PlotId(17), PlotId(18), PlotId(16)] {
            assert!(crate::npc::remove_camp(&mut game, plot));
        }
        assert_eq!(attempt_count(&game), 1);
        crate::npc::place_camp(&mut game, PlotId(18)).unwrap();
        let stored = serde_json::to_string(&game.systems.npc).unwrap();
        let restored: State = serde_json::from_str(&stored).unwrap();
        assert_eq!(
            restored.camp_history,
            [PlotId(18), PlotId(17), PlotId(16), PlotId(18)]
        );
    }

    #[test]
    fn only_global_best_candidates_survive_and_major_city_radius_depends_on_difficulty() {
        let (_, mut game) = flat_world();
        let barbarians = add_player(&mut game, PlayerKind::Barbarian);
        let minor = add_player(&mut game, PlayerKind::CityState);
        let mut add_city = |owner, plot| {
            game.cities.insert(City {
                owner,
                plot: PlotId(plot),
                ..Default::default()
            });
        };
        add_city(PlayerId(0), 0);
        add_city(PlayerId(1), 10);
        add_city(minor, 13);
        game.world.difficulty = Some(crate::setup::DifficultySettings {
            level: GameDifficulty::Settler,
            human_player: PlayerId(0),
        });
        crate::npc::place_camp(&mut game, PlotId(5)).unwrap();
        assert!(crate::npc::remove_camp(&mut game, PlotId(5)));
        crate::npc::place_camp(&mut game, PlotId(0)).unwrap();

        let visible_to_minor = PlotId(22);
        let visible_to_barbarians = PlotId(23);
        game.players
            .get_mut(minor)
            .unwrap()
            .visible
            .insert(visible_to_minor);
        game.players
            .get_mut(barbarians)
            .unwrap()
            .visible
            .insert(visible_to_barbarians);
        reveal_except(
            &mut game,
            &[
                PlotId(6),
                PlotId(12),
                PlotId(14),
                PlotId(20),
                visible_to_minor,
                visible_to_barbarians,
            ],
        );
        let mut candidates = Candidates::find(&game);
        let mut rng = Rng::new(13);
        // 6 is too close to the human city and the camp, 12 to the AI city.
        // 20 wins with its global distances, despite 14's local city score.
        assert_eq!(candidates.draw(&mut rng), Some(PlotId(20)));
        assert_eq!(candidates.draw(&mut rng), None);
        reveal_except(&mut game, &[PlotId(6), PlotId(12), PlotId(14)]);
        assert_eq!(Candidates::find(&game).draw(&mut rng), Some(PlotId(14)));
    }

    #[test]
    fn outposts_admit_floodplains_and_reject_flooded_coastal_lowlands() {
        let (_, mut game) = flat_world();
        add_player(&mut game, PlayerKind::Barbarian);
        for (plot, terrain) in [
            (PlotId(2), Terrain::Desert),
            (PlotId(3), Terrain::Grassland),
            (PlotId(4), Terrain::Plains),
        ] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.terrain = terrain;
            tile.feature = Some(Feature::Floodplains);
            game.systems.environment.hazards.insert(
                plot,
                HazardMetadata {
                    lowland: Some(1),
                    river_floods: 2,
                    ..Default::default()
                },
            );
            crate::npc::place_camp(&mut game, plot).unwrap();
        }

        let flooded = PlotId(20);
        game.systems.environment.hazards.insert(
            flooded,
            HazardMetadata {
                lowland: Some(1),
                flooded: true,
                ..Default::default()
            },
        );
        assert_eq!(
            crate::npc::place_camp(&mut game, flooded),
            Err("invalid barbarian outpost location".into())
        );
        assert!(!game.world.camps.contains_key(&flooded));
        assert!(!game.systems.npc.camp_history.contains(&flooded));
        crate::npc::place_village(&mut game, flooded).unwrap();
    }

    #[test]
    fn coastal_flooding_excludes_outpost_sites_before_scoring_and_drawing() {
        let (_, mut game) = flat_world();
        let floodplains = PlotId(3);
        let lowland = PlotId(20);
        game.board.get_mut(floodplains).unwrap().feature = Some(Feature::Floodplains);
        game.systems.npc.camp_history.push(PlotId(0));
        reveal_except(&mut game, &[floodplains, lowland]);

        let mut rng = Rng::new(11);
        let mut expected = rng.clone();
        assert_eq!(Candidates::find(&game).draw(&mut rng), Some(lowland));
        expected.below(1).unwrap();
        expected.below(1).unwrap();
        assert_eq!(rng, expected);

        game.systems.environment.hazards.insert(
            lowland,
            HazardMetadata {
                lowland: Some(1),
                flooded: true,
                ..Default::default()
            },
        );
        let mut candidates = Candidates::find(&game);
        assert_eq!(candidates.draw(&mut rng), Some(floodplains));
        assert_eq!(candidates.draw(&mut rng), None);
        expected.below(1).unwrap();
        expected.below(1).unwrap();
        assert_eq!(rng, expected);

        reveal_except(&mut game, &[lowland]);
        assert_eq!(Candidates::find(&game).draw(&mut rng), None);
        assert_eq!(rng, expected);
    }

    #[test]
    fn regional_ties_use_two_separate_draws_and_remove_the_selected_region() {
        let (_, mut game) = flat_world();
        let first = [PlotId(3), PlotId(4)];
        let second = [PlotId(10), PlotId(11), PlotId(12)];
        for (id, plots) in [first.as_slice(), second.as_slice()]
            .into_iter()
            .enumerate()
        {
            for &plot in plots {
                game.systems
                    .geography
                    .continents
                    .insert(plot, ContinentId(id as u32));
            }
        }
        reveal_except(&mut game, &[first.as_slice(), second.as_slice()].concat());
        let mut candidates = Candidates::find(&game);
        let mut rng = Rng::new(11);
        let mut expected = rng.clone();
        let (selected, remaining) = if expected.below(5).unwrap() < 2 {
            (first.as_slice(), second.as_slice())
        } else {
            (second.as_slice(), first.as_slice())
        };
        let first_draw = selected[expected.below(selected.len() as u32).unwrap() as usize];
        expected.below(remaining.len() as u32).unwrap();
        let second_draw = remaining[expected.below(remaining.len() as u32).unwrap() as usize];
        assert_eq!(candidates.draw(&mut rng), Some(first_draw));
        assert_eq!(candidates.draw(&mut rng), Some(second_draw));
        assert_eq!(candidates.draw(&mut rng), None);
        assert_eq!(rng, expected);

        reveal_except(&mut game, &[first[0]]);
        expected.below(1).unwrap();
        expected.below(1).unwrap();
        assert_eq!(Candidates::find(&game).draw(&mut rng), Some(first[0]));
        assert_eq!(rng, expected);
    }

    #[test]
    fn map_regions_use_record_order_and_draw_from_row_major_sites() {
        let (_, mut game) = flat_world();
        game.board = Board::new(36, 32, false, game.board.plots[0].clone());
        let main = [
            369, 370, 372, 409, 453, 506, 540, 551, 583, 690, 778, 878, 893, 902, 937, 945, 983,
            984, 985, 988, 989,
        ]
        .map(PlotId);
        let singleton = PlotId(804);
        reveal_except(&mut game, &[main.as_slice(), &[singleton]].concat());

        let large_region = MapRegionId(9);
        let small_region = MapRegionId(2);
        let area = AreaId(1);
        game.systems.geography.map_regions = Some(Partition {
            plot_regions: main
                .into_iter()
                .map(|plot| (plot, large_region))
                .chain([(singleton, small_region)])
                .collect(),
            regions: vec![
                MapRegion {
                    id: large_region,
                    area: Some(area),
                },
                MapRegion {
                    id: small_region,
                    area: Some(area),
                },
            ],
            areas: [(area, Area { size: 431 })].into(),
            plot_areas: None,
        });
        let mut candidates = Candidates::find(&game);
        assert_eq!(
            candidates.0,
            BTreeMap::from([
                (Region::Map(0), main.to_vec()),
                (Region::Map(1), vec![singleton]),
            ])
        );

        let mut rng = Rng::stock_gameplay(0x8d97_bf17);
        let mut expected = rng.clone();
        assert_eq!(expected.below(22), Some(3));
        assert_eq!(expected.below(21), Some(11));
        assert_eq!(candidates.draw(&mut rng), Some(PlotId(878)));
        assert_eq!(rng, expected);

        assert_eq!(candidates.draw(&mut rng), Some(singleton));
        expected.below(1).unwrap();
        expected.below(1).unwrap();
        assert_eq!(candidates.draw(&mut rng), None);
        assert_eq!(rng, expected);
    }

    #[test]
    fn map_region_eligibility_uses_its_footprint_or_associated_area() {
        let (_, mut game) = flat_world();
        let ten = MapRegionId(0);
        let eleven = MapRegionId(1);
        let singleton = MapRegionId(2);
        let small_area = AreaId(0);
        let large_area = AreaId(1);
        game.systems.geography.map_regions = Some(Partition {
            plot_regions: (0..10)
                .map(|index| (PlotId(index), ten))
                .chain((10..21).map(|index| (PlotId(index), eleven)))
                .chain([(PlotId(21), singleton)])
                .collect(),
            regions: vec![
                MapRegion {
                    id: ten,
                    area: Some(small_area),
                },
                MapRegion {
                    id: eleven,
                    area: None,
                },
                MapRegion {
                    id: singleton,
                    area: Some(large_area),
                },
            ],
            areas: [
                (small_area, Area { size: 10 }),
                (large_area, Area { size: 11 }),
            ]
            .into(),
            plot_areas: None,
        });

        let small_site = PlotId(0);
        let footprint_site = PlotId(10);
        let area_site = PlotId(21);
        let unassigned_site = PlotId(22);
        reveal_except(
            &mut game,
            &[small_site, footprint_site, area_site, unassigned_site],
        );
        assert_eq!(
            Candidates::find(&game).0,
            BTreeMap::from([
                (Region::Map(1), vec![footprint_site]),
                (Region::Map(2), vec![area_site]),
            ])
        );

        // The highest-scoring plot lacks a Map Region. The next highest is
        // eligible through its Area and is the only candidate still in the pool.
        game.systems.npc.camp_history.push(footprint_site);
        assert_eq!(
            Candidates::find(&game).0,
            BTreeMap::from([(Region::Map(2), vec![area_site])])
        );
        reveal_except(&mut game, &[small_site, unassigned_site]);
        assert!(Candidates::find(&game).0.is_empty());
    }

    #[test]
    fn either_the_continent_or_landmass_must_have_eleven_land_plots() {
        let (_, mut game) = flat_world();
        let target = PlotId(0);
        let region = ContinentId(0);
        for plot in (0..10).map(PlotId) {
            game.systems.geography.continents.insert(plot, region);
        }
        for tile in &mut game.board.plots[10..] {
            tile.terrain = Terrain::Ocean;
        }
        reveal_except(&mut game, &[target]);
        let mut rng = Rng::new(11);
        assert_eq!(Candidates::find(&game).draw(&mut rng), None);
        game.board.plots[10].terrain = Terrain::Mountain;
        assert_eq!(Candidates::find(&game).draw(&mut rng), Some(target));

        // A continent with eleven land plots also qualifies across landmasses.
        game.board.plots[10].terrain = Terrain::Ocean;
        game.board.plots[12].terrain = Terrain::Mountain;
        game.systems.geography.continents.insert(PlotId(12), region);
        assert_eq!(Candidates::find(&game).draw(&mut rng), Some(target));
    }

    #[test]
    fn landmass_fallback_keeps_board_order_and_named_continent_groups() {
        let (_, mut game) = flat_world();
        game.board.plots[12].terrain = Terrain::Ocean;
        let named = ContinentId(4);
        game.systems.geography.continents.insert(PlotId(4), named);
        reveal_except(&mut game, &[PlotId(2), PlotId(3), PlotId(4), PlotId(15)]);

        let candidates = Candidates::find(&game);
        assert_eq!(
            candidates.0.into_iter().collect::<Vec<_>>(),
            [
                (Region::Continent(named), vec![PlotId(4)]),
                (Region::Landmass(PlotId(0)), vec![PlotId(2), PlotId(3)]),
                (Region::Landmass(PlotId(13)), vec![PlotId(15)]),
            ],
        );

        game.board.wrap_x = true;
        let candidates = Candidates::find(&game);
        assert_eq!(
            candidates.0.into_iter().collect::<Vec<_>>(),
            [
                (Region::Continent(named), vec![PlotId(4)]),
                (
                    Region::Landmass(PlotId(0)),
                    vec![PlotId(2), PlotId(3), PlotId(15)]
                ),
            ],
        );
    }

    #[test]
    fn active_and_inactive_tribes_use_global_wrapped_distances_and_distinct_slots() {
        for width in [1, 2, 7, 18] {
            for wraps in [false, true] {
                let board = Board::new(width, 6, wraps, Plot::default());
                for history in [
                    vec![],
                    vec![PlotId(0)],
                    vec![PlotId(0), PlotId(0), PlotId(width + 1), PlotId(u32::MAX)],
                ] {
                    let scores = spacing_scores(&board, &history);
                    let direct = Spacing::new(&board, &history, board.plots.len());
                    for plot in board.ids() {
                        let mut distances: Vec<_> = history
                            .iter()
                            .filter_map(|&site| board.distance(plot, site))
                            .map(i64::from)
                            .collect();
                        distances.sort_unstable();
                        let first = distances.first().copied().unwrap_or(-1);
                        let second = distances.get(1).copied().unwrap_or(-1);
                        let observed = scores[plot.index()];
                        assert_eq!(i64::from(observed), (first + second + first.max(0)).max(0));
                        assert_eq!(direct.score(plot), observed);
                    }
                }
            }
        }
    }

    #[test]
    fn later_initial_attempts_recheck_spacing_without_repopulating_ties() {
        let (rules, mut game) = flat_world();
        add_player(&mut game, PlayerKind::Barbarian);
        // Resolve the initial Barbarian research choices before enabling outpost placement.
        assert!(crate::npc::on_round(&rules, &mut game).is_empty());
        let plots = [PlotId(3), PlotId(5)];
        for (i, plot) in plots.into_iter().enumerate() {
            game.systems
                .geography
                .continents
                .insert(plot, ContinentId(i as u32));
        }
        game.systems.npc.spawn_new_camps = true;
        // City-State sight excludes candidates without reducing demand.
        let outsider = add_player(&mut game, PlayerKind::CityState);
        game.players.get_mut(outsider).unwrap().visible = game
            .board
            .ids()
            .filter(|plot| !plots.contains(plot))
            .collect();
        assert_eq!(attempt_count(&game), 3);
        let mut expected = game.rng.gameplay.clone();
        let chosen = plots[expected.below(2).unwrap() as usize];
        expected.below(1).unwrap();
        let variant = expected.below(10).unwrap() + 1;
        for _ in 0..2 {
            expected.below(1).unwrap();
        }
        crate::npc::on_round(&rules, &mut game);
        assert_eq!(game.systems.npc.camp_history, [chosen]);
        let name = crate::npc::camp_tribe_name(&game, chosen).unwrap();
        assert_eq!(name.kind, crate::npc::CampKind::Land);
        assert_eq!(u32::from(name.variant.ordinal()), variant);
        let mut units = game.units.iter().map(|(_, unit)| unit);
        let defender = units.next().unwrap();
        let scout = units.next().unwrap();
        assert_eq!(defender.kind, UnitKind::Spearman);
        assert_eq!(defender.plot, chosen);
        assert!(!defender.fortified);
        assert_eq!(scout.kind, UnitKind::Scout);
        for unit in [defender, scout] {
            assert_eq!(unit.movement, crate::MovementPoints::ZERO);
            assert_eq!(unit.attacks_remaining, 1);
        }
        assert!(units.next().is_none());
        assert_eq!(game.rng.gameplay, expected);
    }
}
