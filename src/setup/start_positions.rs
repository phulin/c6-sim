use crate::{
    civilization::StartBias,
    hex::Board,
    ids::PlotId,
    model::{Feature, Plot, Terrain},
    query::{is_navigable_water, is_passable_land},
    rules::{ResourceClass, ResourceDef, Ruleset},
    yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, str::FromStr};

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
        starts: &[PlotId],
        deposit_limit: usize,
    ) {
        if self.is_standard() {
            return;
        }
        for &start in starts {
            let ring = workable_ring(board, start);
            add_hills(board, rules, &ring, 2);
            add_food(board, rules, &ring, 1, deposit_limit);
            if self == Self::Legendary {
                add_hills(board, rules, &ring, 4);
                add_food(board, rules, &ring, 2, deposit_limit + 1);
            }
        }
    }
}

const MIN_START_SPACING: u32 = 4;
const MIN_WORKABLE_LAND: usize = 2;
const COAST_PREFERENCE: u32 = 24;

#[derive(Clone, Copy, Default)]
pub(super) struct StartPreference {
    pub bias: Option<StartBias>,
    pub opening_plots: usize,
}

struct StartSite {
    plot: PlotId,
    mainland: bool,
    coast: bool,
    quality: u32,
    opening_plots: usize,
}

pub(super) fn choose_land_starts(
    board: &Board,
    preferences: &[StartPreference],
    count: usize,
    mainland: Option<&[bool]>,
    offset: u32,
) -> Result<Vec<PlotId>, String> {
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
            if !matches!(center.terrain, Terrain::Grassland | Terrain::Plains) {
                return None;
            }
            let mut land = 0;
            let mut food = 0;
            let mut production = 0;
            let mut coast = false;
            for id in board.neighbors(plot) {
                let tile = board.get(id)?;
                if is_passable_land(tile) {
                    let yields = generated_land_yields(tile);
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
                super::start_era::reachable_opening_land(board, plot).len()
            } else {
                land + 1
            };
            Some(StartSite {
                plot,
                mainland: mainland.is_none_or(|land| land[plot.0 as usize]),
                coast,
                // Keep the score comparable across water and land profiles. A
                // full ring of land contributes little over four workable plots.
                quality: land.min(4) as u32 + 2 * food.min(3) + production.min(2),
                opening_plots,
            })
        })
        .collect();

    let mut farthest = 0;
    // Greedy placement normally finishes in one pass. On tight maps try other
    // seeded starting points and let spacing take precedence over the bias.
    for attempt in 0..4 {
        let coast_preference = if attempt == 0 { COAST_PREFERENCE } else { 0 };
        let shift = sites.len() * attempt / 4;
        let mut distances = vec![board.width + board.height; sites.len()];
        let mut starts = Vec::with_capacity(count);
        for index in 0..count {
            let major = index < preferences.len();
            let preference = preferences.get(index).copied().unwrap_or_default();
            let best = (shift..sites.len())
                .chain(0..shift)
                .filter(|&i| {
                    distances[i] >= MIN_START_SPACING
                        && (!major || sites[i].mainland)
                        && sites[i].opening_plots >= preference.opening_plots
                })
                .max_by_key(|&i| {
                    let site = &sites[i];
                    let coast = preference.bias == Some(StartBias::Coast) && site.coast;
                    let bias = u32::from(coast) * coast_preference;
                    (
                        10 * distances[i] + site.quality + bias,
                        Reverse(if i < shift { i + sites.len() } else { i }),
                    )
                });
            let Some(i) = best else { break };
            let start = sites[i].plot;
            starts.push(start);
            for (site, nearest) in sites.iter().zip(&mut distances) {
                *nearest = (*nearest).min(board.distance(start, site.plot).unwrap());
            }
        }
        if starts.len() == count
            && super::start_era::openings_fit(
                board,
                &starts,
                preferences.iter().map(|p| p.opening_plots),
            )
        {
            return Ok(starts);
        }
        farthest = farthest.max(starts.len());
    }
    Err(if mainland.is_some() && farthest < preferences.len() {
        "unable to place separated Terra major starts on the largest landmass. Try a larger map, fewer major players, or a different seed."
    } else {
        "unable to place separated starts with workable land nearby. Try a larger map, fewer players, or a different seed."
    }
    .into())
}

fn workable_ring(board: &Board, start: PlotId) -> Vec<PlotId> {
    let mut ring = board.neighbors(start);
    // Use the seeded start ID to rotate priorities without drawing RNG.
    let offset = start.0 as usize % ring.len();
    ring.rotate_left(offset);
    ring.retain(|&p| is_passable_land(board.get(p).unwrap()));
    ring
}

pub(super) fn balance_land_starts(board: &mut Board, rules: &Ruleset, starts: &[PlotId]) {
    for &start in starts {
        // Keep a clear, fertile city center. Preserve the generated ring
        // unless it needs more workable land producing at least two Food.
        let center = board.get_mut(start).unwrap();
        center.hills = false;
        center.feature = None;
        make_grassland(rules, center);

        let ring = workable_ring(board, start);
        let mut fertile = 0;
        let mut deficient = Vec::new();
        for id in ring {
            let tile = board.get(id).unwrap();
            let food = generated_land_yields(tile).food;
            if food >= 200 {
                fertile += 1;
            } else {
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
    generated_land_yields(plot) + visible_resource_yields(deposit(rules, plot))
}

// Use only terrain, relief and vegetation during placement and baseline terrain
// balancing so choosing a Resources setting cannot move starts or their rivers.
fn generated_land_yields(plot: &Plot) -> Yields {
    let food = match plot.terrain {
        Terrain::Grassland => 200,
        Terrain::Plains | Terrain::Tundra => 100,
        _ => 0,
    } + match plot.feature {
        Some(Feature::Rainforest | Feature::Marsh | Feature::Floodplains | Feature::Oasis) => 100,
        _ => 0,
    };
    let production = 100
        * (i32::from(plot.terrain == Terrain::Plains)
            + i32::from(plot.hills)
            + i32::from(plot.feature == Some(Feature::Woods)));
    Yields {
        food,
        production,
        ..Yields::ZERO
    }
}

fn deposit<'a>(rules: &'a Ruleset, plot: &Plot) -> Option<&'a ResourceDef> {
    plot.resource
        .as_ref()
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
            || matches!(plot.feature, Some(Feature::Floodplains | Feature::Marsh))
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

fn add_food(board: &mut Board, rules: &Ruleset, ring: &[PlotId], target: usize, limit: usize) {
    let mut occupied = 0;
    let mut food_rich = 0;
    for &id in ring {
        let plot = board.get(id).unwrap();
        occupied += usize::from(plot.resource.is_some());
        food_rich += usize::from(opening_land_yields(rules, plot).food >= 300);
    }
    let mut needed = target
        .saturating_sub(food_rich)
        .min(limit.saturating_sub(occupied));
    for &id in ring {
        if needed == 0 {
            break;
        }
        let plot = board.get_mut(id).unwrap();
        if plot.resource.is_some() || plot.feature == Some(Feature::Floodplains) {
            continue;
        }
        let food = opening_land_yields(rules, plot).food;
        if food >= 300 {
            continue;
        }
        let eligible: Vec<_> = rules
            .resources
            .iter()
            .filter(|(_, def)| {
                def.class == ResourceClass::Bonus
                    && def.reveal_technology.is_none()
                    && def.yields.food >= 300 - food
                    && def.yields.production >= 0
                    && def.can_generate_on(plot)
            })
            .map(|(key, _)| key)
            .collect();
        if !eligible.is_empty() {
            plot.resource = Some(eligible[id.0 as usize % eligible.len()].clone());
            needed -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coastal() -> StartPreference {
        StartPreference {
            bias: Some(StartBias::Coast),
            opening_plots: 1,
        }
    }

    #[test]
    fn coast_preference_can_use_inland_sites() {
        let board = Board::new(12, 8, true, Plot::default());
        let inland =
            choose_land_starts(&board, &[StartPreference::default(); 2], 2, None, 37).unwrap();
        assert_eq!(
            choose_land_starts(&board, &[coastal(); 2], 2, None, 37).unwrap(),
            inland,
        );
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

        let starts = choose_land_starts(&board, &[coastal()], 1, None, 0).unwrap();
        assert_eq!(starts, [start]);
        balance_land_starts(&mut board, &rules, &starts);
        StartPosition::Legendary.enrich(&mut board, &rules, &starts, 2);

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
}
