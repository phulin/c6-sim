mod stock_balanced_sites;
mod stock_candidates;
mod stock_city_state_sites;
mod stock_major_bias;
mod stock_major_sites;
mod stock_regions;

use super::resource_options::stock_feature_blocks_deposit;
use crate::{
    civilization::{StartBias, StartBiasTier, TieredStartBias},
    geography::{
        ContinentStamp, WonderId, WonderInstance, wonder_allows_generated_resource, wonder_on_plot,
        wonder_passable,
    },
    hex::{Board, Hex},
    ids::{Id, PlotId},
    model::{Feature, Plot, Terrain},
    query::{is_navigable_water, is_passable_land, terrain_feature_yields},
    resources::{ResourceTypeId, ResourceTypeNames},
    rng::Rng,
    rules::{ResourceClass, ResourceDef, Ruleset},
    yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    str::FromStr,
    sync::Arc,
};

// Standard has eight default majors. Stock adds ceil(8 × 1.25) and floor(8 × 1.5).
const STANDARD_MAJOR_LUXURY_SEAT_LIMIT: usize = 10 + 12;

pub(super) fn choose_stock_duel_land_starts(
    board: &mut Board,
    rules: &Ruleset,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    continent_stamps: &[ContinentStamp],
    preferences: &[StartPreference<'_>],
    start_position: StartPosition,
    map_rand: &mut Rng,
) -> Option<Vec<PlotId>> {
    let regions = stock_regions::major_regions_with_minimum(
        &stock_candidates::StockMajorStartCandidates {
            board,
            rules,
            wonders,
        },
        continent_stamps,
        preferences.len(),
        stock_regions::PANGAEA_MAJOR_FERTILITY,
    );
    // Only commit early site adjustments after every seat has a usable start.
    let mut adjusted = board.clone();
    let mut rng = map_rand.clone();
    let sites = stock_major_sites::select_major_sites(
        &mut adjusted,
        rules,
        wonders,
        &regions,
        preferences.len(),
        true,
        start_position,
        &mut rng,
    );
    let starts = assign_stock_major_starts(&adjusted, &mut rng, &sites, preferences)?;
    if !usable_stock_starts(
        &adjusted,
        &starts,
        preferences
            .iter()
            .map(|preference| preference.opening_plots),
        wonders,
    ) {
        return None;
    }
    if start_position == StartPosition::Balanced {
        stock_balanced_sites::augment(
            &mut adjusted,
            rules,
            wonders,
            continent_stamps,
            &sites,
            &mut rng,
        );
    }
    *board = adjusted;
    *map_rand = rng;
    Some(starts)
}

/// Assigned starts in major roster order and City-State seat order.
pub(super) struct StockContinentsStarts {
    pub(super) major_starts: Vec<PlotId>,
    pub(super) city_state_starts: Vec<PlotId>,
}

pub(super) struct CityStateStartPreference<'a> {
    pub(super) key: &'a str,
    pub(super) opening_plots: usize,
}

/// Select starts on the finalized Ancient Era Standard Continents resource board.
/// Commit site adjustments and map RNG draws only when every requested start is usable.
pub(super) fn choose_stock_continents_land_starts(
    board: &mut Board,
    rules: &Ruleset,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    continent_stamps: &[ContinentStamp],
    volcanoes: &[PlotId],
    major_preferences: &[StartPreference<'_>],
    city_state_preferences: &[CityStateStartPreference<'_>],
    map_rand: &mut Rng,
) -> Option<StockContinentsStarts> {
    let regions = stock_regions::major_regions(
        &stock_candidates::StockMajorStartCandidates {
            board,
            rules,
            wonders,
        },
        continent_stamps,
        major_preferences.len(),
    );
    let mut adjusted = board.clone();
    let mut rng = map_rand.clone();
    let require_luxury =
        major_preferences.len() + city_state_preferences.len() < STANDARD_MAJOR_LUXURY_SEAT_LIMIT;
    let major_sites = stock_major_sites::select_major_sites(
        &mut adjusted,
        rules,
        wonders,
        &regions,
        major_preferences.len(),
        require_luxury,
        StartPosition::Standard,
        &mut rng,
    );
    let major_starts =
        assign_stock_major_starts(&adjusted, &mut rng, &major_sites, major_preferences)?;
    // Selection excludes the original major sites. Weighting uses the registered starts.
    let city_state_sites = stock_city_state_sites::select_sites(
        &mut adjusted,
        rules,
        wonders,
        &regions,
        &major_sites,
        &major_starts,
        city_state_preferences.len(),
    );
    if city_state_sites.len() != city_state_preferences.len() {
        return None;
    }
    let city_state_keys: Vec<_> = city_state_preferences.iter().map(|seat| seat.key).collect();
    let city_state_starts: Vec<_> = stock_major_bias::assign_city_states(
        &adjusted,
        &mut rng,
        &city_state_sites,
        &city_state_keys,
        volcanoes,
    )
    .into_iter()
    .collect::<Option<_>>()?;
    let starts: Vec<_> = major_starts
        .iter()
        .chain(&city_state_starts)
        .copied()
        .collect();
    let openings = major_preferences
        .iter()
        .map(|preference| preference.opening_plots)
        .chain(city_state_preferences.iter().map(|seat| seat.opening_plots));
    if !usable_stock_starts(&adjusted, &starts, openings, wonders) {
        return None;
    }

    *board = adjusted;
    *map_rand = rng;
    Some(StockContinentsStarts {
        major_starts,
        city_state_starts,
    })
}

fn assign_stock_major_starts(
    board: &Board,
    rng: &mut Rng,
    sites: &[PlotId],
    preferences: &[StartPreference<'_>],
) -> Option<Vec<PlotId>> {
    if sites.len() != preferences.len() {
        return None;
    }
    let biases: Vec<_> = preferences
        .iter()
        .map(|preference| preference.biases)
        .collect();
    stock_major_bias::assign(board, rng, sites, &biases)
        .into_iter()
        .collect()
}

fn usable_stock_starts(
    board: &Board,
    starts: &[PlotId],
    opening_plots: impl Iterator<Item = usize>,
    wonders: &BTreeMap<WonderId, WonderInstance>,
) -> bool {
    let usable = starts.iter().all(|&start| {
        board.get(start).is_some_and(|tile| {
            is_passable_land(tile)
                && tile.feature != Some(Feature::Oasis)
                && wonder_on_plot(wonders, start).is_none()
        })
    });
    let distinct = starts.iter().copied().collect::<BTreeSet<_>>().len() == starts.len();
    usable && distinct && super::start_era::openings_fit(board, starts, opening_plots, wonders)
}

/// Controls the quality of major civilizations' starting neighborhoods.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartPosition {
    #[default]
    Standard,
    Balanced,
    Legendary,
}

impl FromStr for StartPosition {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "standard" => Ok(Self::Standard),
            "balanced" => Ok(Self::Balanced),
            "legendary" => Ok(Self::Legendary),
            _ => Err("start position must be standard, balanced, or legendary"),
        }
    }
}

impl StartPosition {
    pub(super) fn is_standard(&self) -> bool {
        *self == Self::Standard
    }

    pub(super) fn enrich(
        self,
        board: &mut Board,
        rules: &Ruleset,
        names: &Arc<ResourceTypeNames>,
        starts: &[PlotId],
        deposit_limit: usize,
        wonders: &BTreeMap<WonderId, WonderInstance>,
    ) {
        if self.is_standard() {
            return;
        }
        for &start in starts {
            let ring = workable_ring(board, start, starts, wonders);
            add_hills(board, rules, &ring, 2);
            add_food(board, rules, names, start, &ring, 1, deposit_limit, wonders);
            if self == Self::Legendary {
                add_hills(board, rules, &ring, 4);
                add_food(
                    board,
                    rules,
                    names,
                    start,
                    &ring,
                    2,
                    deposit_limit + 1,
                    wonders,
                );
            }
        }
    }
}

const MIN_START_SPACING: u32 = 4;
const MIN_WORKABLE_LAND: usize = 2;
const BIAS_RADIUS: i32 = 3;
const TIER_COUNT: usize = 5;

#[derive(Clone, Copy, Default)]
pub(super) struct StartPreference<'a> {
    pub biases: &'a [TieredStartBias],
    pub legacy_bias: Option<&'a StartBias>,
    pub opening_plots: usize,
}

impl StartPreference<'_> {
    fn biases(&self) -> impl Iterator<Item = (StartBiasTier, &StartBias)> {
        self.biases
            .iter()
            .map(|bias| (bias.tier, &bias.target))
            .chain(
                self.legacy_bias
                    .map(|target| (StartBiasTier::Three, target)),
            )
    }

    fn priority(&self) -> Option<StartBiasTier> {
        self.biases().map(|(tier, _)| tier).min()
    }

    fn prefers_terrain(&self, tile: &Plot) -> bool {
        self.biases()
            .any(|(_, bias)| matches!(bias, StartBias::Terrain { .. }) && matches_tile(bias, tile))
    }
}

pub(super) fn city_state_biases(key: &str) -> &'static [TieredStartBias] {
    const COAST: TieredStartBias = TieredStartBias {
        tier: StartBiasTier::One,
        target: StartBias::Coast,
    };
    const DESERT: TieredStartBias = TieredStartBias {
        tier: StartBiasTier::One,
        target: StartBias::Terrain {
            terrain: Terrain::Desert,
            hills: Some(false),
        },
    };
    match key {
        "mogadishu" | "nan_madol" | "rapa_nui" => &[COAST],
        "nazca" => &[DESERT],
        _ => &[],
    }
}

fn matches_tile(bias: &StartBias, tile: &Plot) -> bool {
    match bias {
        StartBias::Terrain { terrain, hills } => {
            tile.terrain == *terrain && hills.is_none_or(|hills| tile.hills == hills)
        }
        StartBias::Feature(feature) => tile.feature == Some(*feature),
        StartBias::Resource(key) => tile.resource.as_deref() == Some(key.as_str()),
        StartBias::Coast | StartBias::River => false,
    }
}

fn bias_score(
    board: &Board,
    site: &StartSite,
    preference: StartPreference<'_>,
    map_seed: u64,
) -> [u32; TIER_COUNT] {
    let mut score = [0; TIER_COUNT];
    let mut neighborhood = None;
    for (tier, target) in preference.biases() {
        let value = match target {
            StartBias::Coast => u32::from(site.coast),
            StartBias::River => u32::from(board.get(site.plot).unwrap().river),
            _ => neighborhood
                .get_or_insert_with(|| bias_neighborhood(board, site.plot))
                .iter()
                .filter_map(|&(plot, weight)| {
                    let tile = board.get(plot)?;
                    let floodplain = matches!(target, StartBias::Feature(Feature::Floodplains))
                        && tile.river
                        && super::floodplain_terrain(tile)
                        && super::floodplain_rank(map_seed, plot).is_multiple_of(2);
                    (matches_tile(target, tile) || floodplain).then_some(weight)
                })
                .sum(),
        };
        score[tier as usize] += value;
    }
    score
}

fn bias_neighborhood(board: &Board, plot: PlotId) -> Vec<(PlotId, u32)> {
    let geometry = board.geometry();
    let center = geometry.hex(plot).unwrap();
    let mut neighborhood = Vec::with_capacity(36);
    for dq in -BIAS_RADIUS..=BIAS_RADIUS {
        let low = (-BIAS_RADIUS).max(-dq - BIAS_RADIUS);
        let high = BIAS_RADIUS.min(-dq + BIAS_RADIUS);
        for dr in low..=high {
            if let Some(neighbor) = geometry.id_at(Hex {
                q: center.q + dq,
                r: center.r + dr,
            }) && neighbor != plot
            {
                let weight = BIAS_RADIUS as u32 + 1 - geometry.distance(plot, neighbor).unwrap();
                neighborhood.push((neighbor, weight));
            }
        }
    }
    neighborhood.sort_unstable();
    neighborhood.dedup();
    neighborhood
}

struct StartSite {
    plot: PlotId,
    mainland: bool,
    coast: bool,
    quality: u32,
    opening_plots: usize,
    wonder_distance: u32,
}

// The start buffer visits a box in axial coordinates, including its corners.
fn wonder_buffer_distance(
    board: &Board,
    wonders: &BTreeMap<WonderId, WonderInstance>,
    origin: PlotId,
) -> u32 {
    let origin = board.hex(origin).unwrap();
    wonders
        .values()
        .flat_map(|wonder| &wonder.tiles)
        .map(|&plot| {
            let tile = board.hex(plot).unwrap();
            let mut dx = origin.q.abs_diff(tile.q);
            if board.wrap_x {
                dx %= board.width;
                dx = dx.min(board.width - dx);
            }
            dx.max(origin.r.abs_diff(tile.r))
        })
        .min()
        .unwrap_or(u32::MAX)
}

pub(super) fn choose_land_starts(
    board: &Board,
    preferences: &[StartPreference<'_>],
    major_count: usize,
    mainland: Option<&[bool]>,
    offset: u32,
    map_seed: u64,
    wonder_settings: Option<(&BTreeMap<WonderId, WonderInstance>, StartPosition)>,
) -> Result<Vec<PlotId>, String> {
    let empty_wonders = BTreeMap::new();
    let (wonders, position) = wonder_settings.unwrap_or((&empty_wonders, StartPosition::Standard));
    let count = preferences.len();
    let area = board.plots.len() as u32;
    let max_opening_plots = preferences
        .iter()
        .map(|p| p.opening_plots)
        .max()
        .unwrap_or(0);
    let sites: Vec<_> = (0..area)
        .filter_map(|i| {
            let plot = PlotId((i + offset) % area);
            let center = board.get(plot)?;
            if !is_passable_land(center)
                || center.feature == Some(Feature::Oasis)
                || wonder_on_plot(wonders, plot).is_some()
            {
                return None;
            }
            let mut land = 0;
            let mut food = 0;
            let mut production = 0;
            let mut coast = false;
            let mut adjacent_wonder = false;
            let mut adjacent_ice = false;
            for id in board.neighbors(plot) {
                let tile = board.get(id)?;
                adjacent_wonder |= wonder_on_plot(wonders, id).is_some();
                adjacent_ice |= tile.feature == Some(Feature::Ice);
                if is_passable_land(tile) && wonder_passable(wonders, id) {
                    let yields = terrain_feature_yields(tile);
                    land += 1;
                    food += u32::from(yields.food >= 200);
                    production += u32::from(yields.production >= 100);
                } else {
                    coast |= tile.terrain == Terrain::Coast && is_navigable_water(tile);
                }
            }
            if land < MIN_WORKABLE_LAND {
                return None;
            }
            let opening_plots = if land + 1 < max_opening_plots {
                super::start_era::reachable_opening_land(board, plot, wonders).len()
            } else {
                land + 1
            };
            let wonder_fertility =
                u32::from(adjacent_wonder && !adjacent_ice && center.terrain != Terrain::Snow);
            Some(StartSite {
                plot,
                mainland: mainland.is_none_or(|land| land[plot.0 as usize]),
                coast,
                // Keep the score comparable across water and land profiles. A
                // full ring of land contributes little over four workable plots.
                quality: land.min(4) as u32
                    + 2 * food.min(3)
                    + production.min(2)
                    + wonder_fertility,
                opening_plots,
                wonder_distance: if position == StartPosition::Legendary {
                    u32::MAX
                } else {
                    wonder_buffer_distance(board, wonders, plot)
                },
            })
        })
        .collect();

    let mut biased_order: Vec<_> = (0..count).collect();
    biased_order.sort_by_key(|&index| {
        (
            index >= major_count,
            preferences[index]
                .priority()
                .map_or(TIER_COUNT, |tier| tier as usize),
        )
    });
    let mut farthest = 0;
    // On tight maps retry by spacing in seeded order so a bias cannot veto setup.
    for attempt in 0..4 {
        let shift = sites.len() * attempt / 4;
        let mut distances = vec![board.width + board.height; sites.len()];
        let mut starts = vec![None; count];
        for (seat, &biased_index) in biased_order.iter().enumerate() {
            let index = if attempt == 0 { biased_index } else { seat };
            let major = index < major_count;
            let preference = preferences[index];
            let best = (shift..sites.len())
                .chain(0..shift)
                .filter(|&i| {
                    let site = &sites[i];
                    let center = board.get(site.plot).unwrap();
                    distances[i] >= MIN_START_SPACING
                        && (!major || site.mainland)
                        && site.opening_plots >= preference.opening_plots
                        && (matches!(center.terrain, Terrain::Grassland | Terrain::Plains)
                            || (attempt == 0 && preference.prefers_terrain(center)))
                })
                .max_by_key(|&i| {
                    let site = &sites[i];
                    let bias = if attempt == 0 {
                        bias_score(board, site, preference, map_seed)
                    } else {
                        [0; TIER_COUNT]
                    };
                    (
                        site.wonder_distance > if major { 2 } else { 3 },
                        bias,
                        10 * distances[i] + site.quality,
                        Reverse(if i < shift { i + sites.len() } else { i }),
                    )
                });
            let Some(i) = best else { break };
            let start = sites[i].plot;
            starts[index] = Some(start);
            for (site, nearest) in sites.iter().zip(&mut distances) {
                *nearest = (*nearest).min(board.distance(start, site.plot).unwrap());
            }
        }
        if let Some(starts) = starts.iter().copied().collect::<Option<Vec<_>>>()
            && super::start_era::openings_fit(
                board,
                &starts,
                preferences.iter().map(|p| p.opening_plots.max(1)),
                wonders,
            )
        {
            return Ok(starts);
        }
        let placed_majors = starts[..major_count].iter().flatten().count();
        farthest = farthest.max(placed_majors);
    }
    Err(if mainland.is_some() && farthest < major_count {
        "unable to place separated Terra major starts on the largest landmass. Try a larger map, fewer major players, or a different seed."
    } else {
        "unable to place separated starts with workable land nearby. Try a larger map, fewer players, or a different seed."
    }
    .into())
}

fn workable_ring(
    board: &Board,
    start: PlotId,
    starts: &[PlotId],
    wonders: &BTreeMap<WonderId, WonderInstance>,
) -> Vec<PlotId> {
    let mut ring = board.neighbors(start);
    // Use the seeded start ID to rotate priorities without drawing RNG.
    let offset = start.0 as usize % ring.len();
    ring.rotate_left(offset);
    ring.retain(|&plot| {
        !starts.contains(&plot)
            && is_passable_land(board.get(plot).unwrap())
            && wonder_on_plot(wonders, plot).is_none()
    });
    ring
}

pub(super) fn balance_land_starts(
    board: &mut Board,
    rules: &Ruleset,
    starts: &[PlotId],
    wonders: &BTreeMap<WonderId, WonderInstance>,
) {
    for &start in starts {
        if rules.id != crate::content::STOCK_RULESET_ID {
            // Authored rules retain a clear, fertile City Center.
            let center = board.get_mut(start).unwrap();
            center.hills = false;
            center.feature = None;
            make_grassland(rules, center);
        }

        // Preserve the generated ring unless it needs more workable land
        // producing at least two Food before accounting for resources.
        let ring = workable_ring(board, start, starts, wonders);
        let mut fertile = 0;
        let mut deficient = Vec::new();
        for id in ring {
            let tile = board.get(id).unwrap();
            let food = terrain_feature_yields(tile).food;
            if food >= 200 {
                fertile += 1;
            } else if tile.feature != Some(Feature::Oasis) {
                deficient.push((Reverse(food), id));
            }
        }
        deficient.sort_unstable();
        for (_, id) in deficient
            .into_iter()
            .take(MIN_WORKABLE_LAND.saturating_sub(fertile))
        {
            make_grassland(rules, board.get_mut(id).unwrap());
        }
    }
}

fn make_grassland(rules: &Ruleset, plot: &mut Plot) {
    plot.terrain = Terrain::Grassland;
    if plot.resource.is_some()
        && (deposit(rules, plot).is_none_or(|r| !r.can_generate_on(plot))
            || opening_land_yields(rules, plot).food < 200)
    {
        plot.resource = None;
    }
}

fn opening_land_yields(rules: &Ruleset, plot: &Plot) -> Yields {
    terrain_feature_yields(plot) + visible_resource_yields(deposit(rules, plot))
}

fn deposit<'a>(rules: &'a Ruleset, plot: &Plot) -> Option<&'a ResourceDef> {
    plot.resource
        .as_deref()
        .and_then(|key| rules.resources.get(key))
}

fn visible_resource_yields(resource: Option<&ResourceDef>) -> Yields {
    resource
        .filter(|def| def.reveal_technology.is_none())
        .map_or(Yields::ZERO, |def| def.yields)
}

fn add_hills(board: &mut Board, rules: &Ruleset, ring: &[PlotId], target: usize) {
    let productive = ring
        .iter()
        .filter(|&&id| opening_land_yields(rules, board.get(id).unwrap()).production >= 100)
        .count();
    let mut needed = target.saturating_sub(productive);
    for &id in ring {
        if needed == 0 {
            break;
        }
        let plot = board.get_mut(id).unwrap();
        let resource = deposit(rules, plot);
        if plot.hills
            || matches!(
                plot.feature,
                Some(Feature::Floodplains | Feature::Marsh | Feature::Oasis)
            )
            || !(0..100).contains(&opening_land_yields(rules, plot).production)
        {
            continue;
        }
        plot.hills = true;
        if resource.is_some_and(|def| !def.can_generate_on(plot)) {
            plot.hills = false;
            continue;
        }
        needed -= 1;
    }
}

fn add_food(
    board: &mut Board,
    rules: &Ruleset,
    names: &Arc<ResourceTypeNames>,
    start: PlotId,
    ring: &[PlotId],
    target: usize,
    limit: usize,
    wonders: &BTreeMap<WonderId, WonderInstance>,
) {
    let occupied = board
        .neighbors(start)
        .into_iter()
        .filter(|&id| board.get(id).unwrap().resource.is_some())
        .count();
    let food_rich = ring
        .iter()
        .filter(|&&id| opening_land_yields(rules, board.get(id).unwrap()).food >= 300)
        .count();
    let mut needed = target
        .saturating_sub(food_rich)
        .min(limit.saturating_sub(occupied));
    for &id in ring {
        if needed == 0 {
            break;
        }
        if !wonder_allows_generated_resource(wonders, board, id) {
            continue;
        }
        let plot = board.get_mut(id).unwrap();
        if plot.resource.is_some()
            || plot.feature == Some(Feature::Floodplains)
            || stock_feature_blocks_deposit(rules, plot.feature)
        {
            continue;
        }
        let food = opening_land_yields(rules, plot).food;
        if food >= 300 {
            continue;
        }
        let eligible: Vec<_> = rules
            .resources
            .values()
            .enumerate()
            .filter(|(_, def)| {
                def.class == ResourceClass::Bonus
                    && def.reveal_technology.is_none()
                    && def.yields.food >= 300 - food
                    && def.yields.production >= 0
                    && def.can_generate_on(plot)
            })
            .map(|(index, _)| ResourceTypeId::from_index(index))
            .collect();
        if !eligible.is_empty() {
            plot.resource = Some(names.kind(eligible[id.0 as usize % eligible.len()]));
            needed -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_continents_composes_the_resource_board_handoff_atomically() {
        use crate::{
            model::MapSize,
            setup::{GameConfig, MapProfile, map_profiles::generate_stock_map_with_resources},
        };

        let config = GameConfig {
            map_size: MapSize::Standard,
            map_profile: MapProfile::Continents,
            width: 84,
            height: 54,
            seed: 591_941,
            map_seed: Some(917_431),
            major_players: 8,
            city_states: 12,
            ..GameConfig::default()
        };
        let rules = crate::content::stock_ruleset();
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let mut map_rand = Rng::stock_gameplay(config.map_seed.unwrap());
        let (map, stock_resources) =
            generate_stock_map_with_resources(&mut board, &config, true, None, &mut map_rand)
                .unwrap();
        assert!(stock_resources);
        assert_eq!(map_rand.state, 0x0a8c179f);
        let wonders = map.geography.unwrap().natural_wonders.unwrap();
        let continents = &map.continent_stamps;
        let volcanoes = &map.volcanoes;

        // Exercise both start stages from the verified resource handoff. These biases are
        // test inputs, and the expected outputs come from the individual placement stages.
        let mut majors = [StartPreference {
            opening_plots: 1,
            ..Default::default()
        }; 8];
        majors[1].biases = &rules.civilizations["japan"].start_biases;
        let city_state_keys = [
            "brussels",
            "geneva",
            "hattusa",
            "mogadishu",
            "nan_madol",
            "nazca",
            "cardiff",
            "rapa_nui",
            "fez",
            "bologna",
            "mexico_city",
            "zanzibar",
        ];
        let mut city_state_preferences = city_state_keys.map(|key| CityStateStartPreference {
            key,
            opening_plots: 1,
        });

        let regions = stock_regions::major_regions(
            &stock_candidates::StockMajorStartCandidates {
                board: &board,
                rules: &rules,
                wonders: &wonders,
            },
            continents,
            majors.len(),
        );
        let mut expected_board = board.clone();
        let mut expected_rng = map_rand.clone();
        let major_sites = stock_major_sites::select_major_sites(
            &mut expected_board,
            &rules,
            &wonders,
            &regions,
            majors.len(),
            true,
            StartPosition::Standard,
            &mut expected_rng,
        );
        let biases = majors.map(|major| major.biases);
        let expected_majors: Vec<_> =
            stock_major_bias::assign(&expected_board, &mut expected_rng, &major_sites, &biases)
                .into_iter()
                .collect::<Option<_>>()
                .unwrap();
        let city_state_sites = stock_city_state_sites::select_sites(
            &mut expected_board,
            &rules,
            &wonders,
            &regions,
            &major_sites,
            &expected_majors,
            city_state_preferences.len(),
        );
        assert_eq!(city_state_sites.len(), city_state_preferences.len());
        let expected_city_states: Vec<_> = stock_major_bias::assign_city_states(
            &expected_board,
            &mut expected_rng,
            &city_state_sites,
            &city_state_keys,
            volcanoes,
        )
        .into_iter()
        .collect::<Option<_>>()
        .unwrap();
        assert_ne!(expected_board.plots, board.plots);
        assert_ne!(expected_rng, map_rand);

        let mut board_after = board.clone();
        let mut rng_after = map_rand.clone();
        let starts = choose_stock_continents_land_starts(
            &mut board_after,
            &rules,
            &wonders,
            continents,
            volcanoes,
            &majors,
            &city_state_preferences,
            &mut rng_after,
        )
        .expect("the representative opening rosters fit");
        assert_eq!(starts.major_starts, expected_majors);
        assert_eq!(starts.city_state_starts, expected_city_states);
        assert_eq!(board_after.plots, expected_board.plots);
        assert_eq!(rng_after, expected_rng);

        let before = board.plots.clone();
        let rng_before = map_rand.clone();
        city_state_preferences[11].opening_plots = 20;
        assert!(
            choose_stock_continents_land_starts(
                &mut board,
                &rules,
                &wonders,
                continents,
                volcanoes,
                &majors,
                &city_state_preferences,
                &mut map_rand,
            )
            .is_none()
        );
        assert_eq!(board.plots, before);
        assert_eq!(map_rand, rng_before);
    }

    fn coastal() -> StartPreference<'static> {
        StartPreference {
            legacy_bias: Some(&StartBias::Coast),
            opening_plots: 1,
            ..Default::default()
        }
    }

    #[test]
    fn coast_preference_can_use_inland_sites() {
        let board = Board::new(12, 8, true, Plot::default());
        let inland = choose_land_starts(
            &board,
            &[StartPreference::default(); 2],
            2,
            None,
            37,
            0,
            None,
        )
        .unwrap();
        assert_eq!(
            choose_land_starts(&board, &[coastal(); 2], 2, None, 37, 0, None).unwrap(),
            inland,
        );
    }

    #[test]
    fn strongest_tier_gets_first_choice_and_placement_keeps_seat_order() {
        let mut board = Board::new(12, 8, false, Plot::default());
        let only_coast = PlotId(0);
        board.get_mut(only_coast).unwrap().terrain = Terrain::Coast;
        let river = PlotId(90);
        board.set_river(river, PlotId(91), true);
        let weak = [TieredStartBias {
            tier: StartBiasTier::Three,
            target: StartBias::Coast,
        }];
        let strong = [
            TieredStartBias {
                tier: StartBiasTier::One,
                target: StartBias::Coast,
            },
            TieredStartBias {
                tier: StartBiasTier::Two,
                target: StartBias::River,
            },
        ];
        let preferences = [&weak[..], &strong[..]].map(|biases| StartPreference {
            biases,
            ..Default::default()
        });
        let starts =
            choose_land_starts(&board, &preferences, preferences.len(), None, 0, 0, None).unwrap();
        assert!(!board.neighbors(starts[0]).contains(&only_coast));
        assert!(board.neighbors(starts[1]).contains(&only_coast));
        assert!(!board.has_river(starts[1]));
        assert!(board.distance(starts[0], starts[1]).unwrap() >= MIN_START_SPACING);
    }

    #[test]
    fn preference_uses_neighboring_resources_and_features() {
        let mut board = Board::new(15, 10, false, Plot::default());
        let horses = PlotId(40);
        board.get_mut(horses).unwrap().resource = Some("horses".into());
        let rainforest = PlotId(109);
        board.get_mut(rainforest).unwrap().feature = Some(Feature::Rainforest);
        let horse_bias = [TieredStartBias {
            tier: StartBiasTier::Two,
            target: StartBias::Resource("horses".into()),
        }];
        let rainforest_bias = [TieredStartBias {
            tier: StartBiasTier::Two,
            target: StartBias::Feature(Feature::Rainforest),
        }];
        let preferences = [&horse_bias[..], &rainforest_bias[..]].map(|biases| StartPreference {
            biases,
            ..Default::default()
        });
        let starts =
            choose_land_starts(&board, &preferences, preferences.len(), None, 0, 0, None).unwrap();
        assert_eq!(board.distance(starts[0], horses), Some(1));
        assert_eq!(board.distance(starts[1], rainforest), Some(1));
    }

    #[test]
    fn tundra_bias_favors_cold_land_and_preserves_the_center() {
        let mut rules = Ruleset::stock();
        let mut board = Board::new(12, 8, false, Plot::default());
        for index in 0..24 {
            board.get_mut(PlotId(index)).unwrap().terrain = Terrain::Tundra;
        }
        let tundra = [TieredStartBias {
            tier: StartBiasTier::One,
            target: StartBias::Terrain {
                terrain: Terrain::Tundra,
                hills: None,
            },
        }];
        let preference = StartPreference {
            biases: &tundra,
            ..Default::default()
        };
        let starts = choose_land_starts(&board, &[preference], 1, None, 48, 0, None).unwrap();
        balance_land_starts(&mut board, &rules, &starts, &BTreeMap::new());
        assert_eq!(board.get(starts[0]).unwrap().terrain, Terrain::Tundra);
        assert!(
            board
                .neighbors(starts[0])
                .iter()
                .any(|&id| { board.get(id).unwrap().terrain == Terrain::Tundra })
        );

        rules.id = "authored".into();
        balance_land_starts(&mut board, &rules, &starts, &BTreeMap::new());
        assert_eq!(board.get(starts[0]).unwrap().terrain, Terrain::Grassland);
    }

    #[test]
    fn desert_start_bias_excludes_an_oasis_center() {
        let mut board = Board::new(
            12,
            8,
            false,
            Plot {
                terrain: Terrain::Tundra,
                ..Plot::default()
            },
        );
        let oasis = PlotId(26);
        let fallback = PlotId(69);
        board.get_mut(fallback).unwrap().terrain = Terrain::Plains;
        let center = board.get_mut(oasis).unwrap();
        center.terrain = Terrain::Desert;
        center.feature = Some(Feature::Oasis);
        let desert_bias = [TieredStartBias {
            tier: StartBiasTier::One,
            target: StartBias::Terrain {
                terrain: Terrain::Desert,
                hills: Some(false),
            },
        }];
        let preference = StartPreference {
            biases: &desert_bias,
            ..Default::default()
        };

        let starts = choose_land_starts(&board, &[preference], 1, None, oasis.0, 0, None).unwrap();

        assert_eq!(starts, [fallback]);
    }

    #[test]
    fn start_balancing_and_enrichment_preserve_an_oasis() {
        let rules = Ruleset::stock();
        let mut board = Board::new(
            8,
            8,
            true,
            Plot {
                terrain: Terrain::Desert,
                ..Plot::default()
            },
        );
        let start = PlotId(30);
        board.get_mut(start).unwrap().terrain = Terrain::Plains;
        let oasis = board.neighbors(start)[0];
        board.get_mut(oasis).unwrap().feature = Some(Feature::Oasis);
        let baseline = board.get(oasis).unwrap().clone();
        let wonders = BTreeMap::new();

        balance_land_starts(&mut board, &rules, &[start], &wonders);
        assert_eq!(board.get(oasis).unwrap(), &baseline);
        StartPosition::Legendary.enrich(
            &mut board,
            &rules,
            &ResourceTypeNames::new(&rules),
            &[start],
            2,
            &wonders,
        );
        assert_eq!(board.get(oasis).unwrap(), &baseline);
    }

    #[test]
    fn stock_start_food_enrichment_skips_geothermal_fissures() {
        let rules = Ruleset::stock();
        let names = ResourceTypeNames::new(&rules);
        let mut board = Board::new(8, 8, true, Plot::default());
        let start = PlotId(30);
        let fissure = board.neighbors(start)[0];
        let ring = [fissure];
        let wonders = BTreeMap::new();
        board.get_mut(fissure).unwrap().feature = Some(Feature::Geothermal);

        add_food(&mut board, &rules, &names, start, &ring, 1, 1, &wonders);
        assert!(board.get(fissure).unwrap().resource.is_none());

        board.get_mut(fissure).unwrap().feature = None;
        add_food(&mut board, &rules, &names, start, &ring, 1, 1, &wonders);
        assert!(board.get(fissure).unwrap().resource.is_some());
    }

    #[test]
    fn stock_start_modes_preserve_featured_major_and_city_state_centers() {
        let rules = Ruleset::stock();
        let names = ResourceTypeNames::new(&rules);
        let preferences = [StartPreference::default(); 2];
        let centers = [PlotId(26), PlotId(69)];
        for features in [
            [Feature::Woods, Feature::Rainforest],
            [Feature::Rainforest, Feature::Floodplains],
            [Feature::Floodplains, Feature::Woods],
        ] {
            let mut board = Board::new(
                12,
                8,
                false,
                Plot {
                    terrain: Terrain::Tundra,
                    ..Plot::default()
                },
            );
            for (center, feature) in centers.into_iter().zip(features) {
                let plot = board.get_mut(center).unwrap();
                plot.terrain = Terrain::Plains;
                plot.hills = feature != Feature::Floodplains;
                plot.feature = Some(feature);
                if feature == Feature::Floodplains {
                    board.set_river(center, board.neighbors(center)[0], true);
                }
            }
            let starts = choose_land_starts(&board, &preferences, 1, None, 26, 0, None).unwrap();
            assert_eq!(starts, centers);
            for mode in [
                StartPosition::Standard,
                StartPosition::Balanced,
                StartPosition::Legendary,
            ] {
                let mut balanced = board.clone();
                balance_land_starts(&mut balanced, &rules, &starts, &BTreeMap::new());
                mode.enrich(
                    &mut balanced,
                    &rules,
                    &names,
                    &starts[..1],
                    2,
                    &BTreeMap::new(),
                );
                for start in centers {
                    assert_eq!(balanced.get(start), board.get(start), "{mode:?}");
                }
            }
        }
    }

    #[test]
    fn generated_ancient_starts_keep_vegetation_through_opening_placement() {
        use crate::{
            Simulator,
            engine::Command,
            model::PlayerKind,
            setup::{GameConfig, Rainfall, new_game},
        };
        use std::sync::Arc;

        let rules = Arc::new(Ruleset::stock());
        let mut major_has_vegetation = false;
        let mut city_state_has_vegetation = false;
        for seed in 0..16 {
            let game = new_game(
                &rules,
                GameConfig {
                    seed,
                    rainfall: Rainfall::Wet,
                    ..GameConfig::default()
                },
            )
            .unwrap();
            for (&owner, &start) in &game.systems.culture.people_effects.starting_plots {
                let player = game.players.get(owner).unwrap();
                if !matches!(
                    game.board.get(start).unwrap().feature,
                    Some(Feature::Woods | Feature::Rainforest)
                ) {
                    continue;
                }
                let settler = player
                    .units
                    .iter()
                    .copied()
                    .find(|&id| {
                        let unit = game.units.get(id).unwrap();
                        unit.kind == "settler" && unit.plot == start
                    })
                    .unwrap_or_else(|| panic!("no Settler on featured start for {owner:?}"));
                match player.kind {
                    PlayerKind::Major => major_has_vegetation = true,
                    PlayerKind::CityState => {
                        assert!(player.cities.is_empty());
                        assert_eq!(game.board.get(start).unwrap().city, None);
                        let mut sim = Simulator::new(Arc::clone(&rules), game.clone()).unwrap();
                        // Give the City-State the first action in this placement fixture.
                        sim.game.active_player = owner;
                        sim.execute(
                            owner,
                            Command::FoundCity {
                                settler,
                                name: player.name.clone(),
                            },
                        )
                        .unwrap();
                        let tile = sim.game.board.get(start).unwrap();
                        assert_eq!(
                            sim.game.cities.get(tile.city.unwrap()).unwrap().owner,
                            owner
                        );
                        assert_eq!(tile.feature, None);
                        city_state_has_vegetation = true;
                    }
                    _ => unreachable!("only land starts are recorded, got {owner:?}"),
                }
            }
            if major_has_vegetation && city_state_has_vegetation {
                break;
            }
        }
        assert!(major_has_vegetation);
        assert!(city_state_has_vegetation);
    }

    #[test]
    fn tight_coastal_ring_balances_two_food_tiles_without_filling_water() {
        let rules = Ruleset::stock();
        let mut board = Board::new(
            8,
            8,
            true,
            Plot {
                terrain: Terrain::Ocean,
                ..Plot::default()
            },
        );
        let start = PlotId(27);
        board.get_mut(start).unwrap().terrain = Terrain::Plains;
        let ring = board.neighbors(start);
        for &p in &ring[..2] {
            board.get_mut(p).unwrap().terrain = Terrain::Desert;
        }
        board.get_mut(ring[2]).unwrap().terrain = Terrain::Mountain;
        let reef = board.get_mut(ring[3]).unwrap();
        reef.terrain = Terrain::Coast;
        reef.feature = Some(Feature::Reef);
        let undisturbed = serde_json::to_value(&board.plots[ring[3].0 as usize]).unwrap();

        let starts = choose_land_starts(&board, &[coastal()], 1, None, 0, 0, None).unwrap();
        assert_eq!(starts, [start]);
        balance_land_starts(&mut board, &rules, &starts, &BTreeMap::new());
        StartPosition::Legendary.enrich(
            &mut board,
            &rules,
            &ResourceTypeNames::new(&rules),
            &starts,
            2,
            &BTreeMap::new(),
        );

        assert!(ring[..2].iter().all(|&id| {
            let plot = board.get(id).unwrap();
            is_passable_land(plot) && opening_land_yields(&rules, plot).food >= 200
        }));
        let mountain = board.get(ring[2]).unwrap();
        assert_eq!(mountain.terrain, Terrain::Mountain);
        assert!(!mountain.hills && mountain.resource.is_none());
        assert_eq!(
            serde_json::to_value(board.get(ring[3]).unwrap()).unwrap(),
            undisturbed
        );
        assert_eq!(board.get(ring[4]).unwrap().terrain, Terrain::Ocean);
        assert_eq!(board.get(ring[5]).unwrap().terrain, Terrain::Ocean);
    }

    #[test]
    fn generated_wonder_buffer_uses_wrapped_axial_corners_with_fallback() {
        let board = Board::new(12, 7, true, Plot::default());
        let wonder_plot = PlotId(12);
        let wonder = crate::geography::NaturalWonder::TsingyDeBemaraha;
        let wonders = BTreeMap::from([(
            WonderId(0),
            WonderInstance {
                kind: wonder,
                tiles: [wonder_plot].into(),
            },
        )]);
        let wonder_hex = board.hex(wonder_plot).unwrap();
        let corner = board
            .id_at(Hex {
                q: wonder_hex.q - 2,
                r: wonder_hex.r - 1,
            })
            .unwrap();
        assert_eq!(board.distance(wonder_plot, corner), Some(3));
        assert_eq!(wonder_buffer_distance(&board, &wonders, corner), 2);

        let board = Board::new(3, 3, true, Plot::default());
        let wonder_plot = PlotId(4);
        let wonders = BTreeMap::from([(
            WonderId(0),
            WonderInstance {
                kind: wonder,
                tiles: [wonder_plot].into(),
            },
        )]);
        let [start] = choose_land_starts(
            &board,
            &[StartPreference::default()],
            1,
            None,
            wonder_plot.0,
            0,
            Some((&wonders, StartPosition::Standard)),
        )
        .unwrap()[..] else {
            panic!("expected one start")
        };
        assert_ne!(start, wonder_plot);
        assert!(wonder_buffer_distance(&board, &wonders, start) <= 2);
    }

    #[test]
    fn wonder_buffer_prefers_clear_centers_and_legendary_keeps_adjacency_bonus() {
        let board = Board::new(12, 7, true, Plot::default());
        let wonder_plot = PlotId(38);
        let neighbor = PlotId(39);
        let wonders = BTreeMap::from([(
            WonderId(0),
            WonderInstance {
                kind: crate::geography::NaturalWonder::CliffsOfDover,
                tiles: [wonder_plot].into(),
            },
        )]);
        let choose = |position, major_count| {
            choose_land_starts(
                &board,
                &[StartPreference::default()],
                major_count,
                None,
                neighbor.0,
                0,
                Some((&wonders, position)),
            )
            .unwrap()[0]
        };
        assert!(wonder_buffer_distance(&board, &wonders, choose(StartPosition::Balanced, 1)) > 2);
        assert!(wonder_buffer_distance(&board, &wonders, choose(StartPosition::Standard, 0)) > 3);
        assert_eq!(choose(StartPosition::Legendary, 1), neighbor);
    }
}
