use super::{city_state, focus_score, specialist_slots_for_district, specialists};
use crate::{
    ids::{CityId, DistrictId, PlotId},
    model::Game,
    query::{workable_plots_with_rules, worked_plot_yields},
    rules::Ruleset,
    yields::Yields,
};
use std::cmp::Reverse;

// Tile ties keep the previous PlotId ordering. Equally ranked tiles precede
// districts, whose ties use DistrictId.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Job {
    Tile(PlotId),
    District { id: DistrictId, slots: u32 },
}

struct RankedJob {
    score: i64,
    job: Job,
    yields: Yields,
}

#[derive(Default)]
struct Assignments {
    locked: Vec<PlotId>,
    ranked_tiles: Vec<RankedJob>,
    specialists: Yields,
    unemployed: u32,
}

impl Assignments {
    fn plots(self) -> impl Iterator<Item = PlotId> {
        self.locked
            .into_iter()
            .chain(
                self.ranked_tiles
                    .into_iter()
                    .filter_map(|work| match work.job {
                        Job::Tile(plot) => Some(plot),
                        Job::District { .. } => None,
                    }),
            )
    }
}

pub fn citizen_tiles(rules: &Ruleset, game: &Game, city: CityId) -> Vec<PlotId> {
    assess(
        rules,
        game,
        city,
        workable_plots_with_rules(rules, game, city),
    )
    .plots()
    .collect()
}

pub fn specialist_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    assess(
        rules,
        game,
        city,
        workable_plots_with_rules(rules, game, city),
    )
    .specialists
}

pub(crate) fn add_citizen_yields(rules: &Ruleset, game: &Game, city: CityId, total: &mut Yields) {
    let assignments = assess(
        rules,
        game,
        city,
        workable_plots_with_rules(rules, game, city),
    );
    // Keep saturating addition in tile order, followed by the specialist component.
    for plot in assignments.locked {
        *total += worked_plot_yields(rules, game, city, plot);
    }
    for tile in assignments.ranked_tiles {
        *total += tile.yields;
    }
    *total += assignments.specialists;
    *total += Yields {
        gold: (i64::from(assignments.unemployed) * 100).min(i64::from(i32::MAX)) as i32,
        ..Yields::ZERO
    };
}

fn assess(rules: &Ruleset, game: &Game, city: CityId, workable: Vec<PlotId>) -> Assignments {
    let Some(c) = game.cities.get(city) else {
        return Assignments::default();
    };
    let state = city_state(game, city);
    let locked: Vec<_> = state
        .into_iter()
        .flat_map(|s| s.locked_tiles.iter())
        .copied()
        .filter(|p| *p != c.plot && workable.contains(p))
        .take(c.population as usize)
        .collect();
    let mut remaining = c.population - locked.len() as u32;
    let mut specialist_yields = Yields::ZERO;
    if let Some(state) = state {
        for (&id, &requested) in &state.specialists {
            if remaining == 0 {
                break;
            }
            if requested > 0
                && let Some(district) = game.districts.get(id).filter(|d| d.city == city)
            {
                let (slots, yields) = specialists::jobs(rules, district);
                let count = requested.min(slots).min(remaining);
                specialist_yields += specialist_output(yields, count);
                remaining -= count;
            }
        }
    }
    let mut ranked = Vec::new();
    if remaining > 0 {
        ranked.extend(
            workable
                .into_iter()
                .filter(|p| *p != c.plot && !locked.contains(p))
                .map(|plot| {
                    let yields = worked_plot_yields(rules, game, city, plot);
                    RankedJob {
                        score: focus_score(c.focus, yields),
                        job: Job::Tile(plot),
                        yields,
                    }
                }),
        );
        for &id in &c.districts {
            if state.is_some_and(|s| s.specialists.contains_key(&id)) {
                continue;
            }
            if let Some(district) = game.districts.get(id) {
                let (slots, yields) = specialists::jobs(rules, district);
                if slots > 0 {
                    ranked.push(RankedJob {
                        score: focus_score(c.focus, yields),
                        job: Job::District { id, slots },
                        yields,
                    });
                }
            }
        }
        ranked.sort_unstable_by_key(|work| (Reverse(work.score), work.job));
        ranked.retain(|work| {
            if remaining == 0 {
                return false;
            }
            match work.job {
                Job::Tile(_) => {
                    remaining -= 1;
                    true
                }
                Job::District { slots, .. } => {
                    let count = slots.min(remaining);
                    specialist_yields += specialist_output(work.yields, count);
                    remaining -= count;
                    false
                }
            }
        });
    }
    Assignments {
        locked,
        ranked_tiles: ranked,
        specialists: specialist_yields,
        unemployed: remaining,
    }
}

pub fn assign_citizens(rules: &Ruleset, game: &mut Game, city: CityId) {
    let workable = workable_plots_with_rules(rules, game, city);
    normalize(rules, game, city, &workable);
    let plots = assess(rules, game, city, workable).plots().collect();
    if let Some(c) = game.cities.get_mut(city) {
        c.worked_plots = plots;
    }
}

fn normalize(rules: &Ruleset, game: &mut Game, city: CityId, workable: &[PlotId]) {
    let Some(c) = game.cities.get(city) else {
        return;
    };
    let Some(state) = game.systems.city_economy.cities.get_mut(&city) else {
        return;
    };
    state
        .locked_tiles
        .retain(|p| *p != c.plot && workable.contains(p));
    while state.locked_tiles.len() > c.population as usize {
        state.locked_tiles.pop_last();
    }
    let mut remaining = c.population - state.locked_tiles.len() as u32;
    state.specialists.retain(|id, count| {
        let Some(district) = game.districts.get(*id).filter(|_| c.districts.contains(id)) else {
            return false;
        };
        if *count > 0 {
            *count = (*count)
                .min(specialist_slots_for_district(rules, district))
                .min(remaining);
            remaining -= *count;
        }
        true
    });
}

fn specialist_output(yields: Yields, count: u32) -> Yields {
    let scale = |value: i32| {
        (i64::from(value) * i64::from(count)).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    };
    Yields {
        food: scale(yields.food),
        production: scale(yields.production),
        gold: scale(yields.gold),
        science: scale(yields.science),
        culture: scale(yields.culture),
        faith: scale(yields.faith),
    }
}
