use super::{FoodBalance, city_state, focus_score, specialist_slots_for_district, specialists};
use crate::{
    ids::{CityId, DistrictId, PlotId},
    model::{CitizenFocus, Game},
    query::{
        CityYieldInputs, workable_plots_with_rules, worked_plot_yields_for_city,
        worked_plot_yields_with,
    },
    rules::Ruleset,
    yields::Yields,
};
use std::{cmp::Reverse, collections::BTreeMap};

// Tile ties keep the previous PlotId ordering. Equally ranked tiles precede
// districts, whose ties use DistrictId.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Job {
    Tile(PlotId),
    District { id: DistrictId, slots: u32 },
}

impl Job {
    fn slots(self) -> u32 {
        match self {
            Self::Tile(_) => 1,
            Self::District { slots, .. } => slots,
        }
    }
}

#[derive(Clone, Copy)]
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
    opening_jobs: Option<CityJobs>,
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

/// Work selected before Production and revalued after completion.
pub(crate) struct CityJobs {
    jobs: Vec<(Job, u32)>,
    unemployed: u32,
}

pub(crate) fn assigned_specialists(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> impl Iterator<Item = (DistrictId, u32)> {
    assess(
        rules,
        game,
        city,
        workable_plots_with_rules(rules, game, city),
        None,
        true,
    )
    .opening_jobs
    .into_iter()
    .flat_map(|jobs| jobs.jobs)
    .filter_map(|(job, count)| match job {
        Job::District { id, .. } => Some((id, count)),
        Job::Tile(_) => None,
    })
}

impl CityJobs {
    pub(crate) fn revalue(
        &self,
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        mut remaining: u32,
        inputs: &CityYieldInputs<'_>,
    ) -> Yields {
        let mut total = inputs.initial;
        let mut specialists = Yields::ZERO;
        // Preserve lock, explicit specialist and automatic rank priority if
        // training a Settler reduced the number of citizens before Growth.
        for &(job, opening_count) in &self.jobs {
            if remaining == 0 {
                break;
            }
            let count = opening_count.min(remaining);
            remaining -= count;
            match job {
                Job::Tile(plot) => {
                    total += worked_plot_yields_with(rules, game, city, plot, inputs.improvements)
                }
                Job::District { id, .. } => {
                    if let Some(district) = game.districts.get(id).filter(|d| d.city == city) {
                        let (slots, yields) = specialists::jobs(rules, district);
                        specialists += specialist_output(yields, count.min(slots));
                    }
                }
            }
        }
        total + specialists + unemployed_yields(self.unemployed.min(remaining))
    }
}

pub fn citizen_tiles(rules: &Ruleset, game: &Game, city: CityId) -> Vec<PlotId> {
    assess(
        rules,
        game,
        city,
        workable_plots_with_rules(rules, game, city),
        None,
        false,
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
        None,
        false,
    )
    .specialists
}

pub(crate) fn add_citizen_yields(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    inputs: &CityYieldInputs<'_>,
    total: &mut Yields,
    capture_jobs: bool,
) -> Option<CityJobs> {
    let assignments = assess(
        rules,
        game,
        city,
        workable_plots_with_rules(rules, game, city),
        Some(inputs),
        capture_jobs,
    );
    // Keep saturating addition in tile order, followed by the specialist component.
    for plot in assignments.locked {
        *total += worked_plot_yields_with(rules, game, city, plot, inputs.improvements);
    }
    for tile in assignments.ranked_tiles {
        *total += tile.yields;
    }
    *total += assignments.specialists;
    *total += unemployed_yields(assignments.unemployed);
    assignments.opening_jobs
}

fn unemployed_yields(count: u32) -> Yields {
    Yields {
        gold: (i64::from(count) * 100).min(i64::from(i32::MAX)) as i32,
        ..Yields::ZERO
    }
}

fn assess(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    workable: Vec<PlotId>,
    inputs: Option<&CityYieldInputs<'_>>,
    capture_jobs: bool,
) -> Assignments {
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
    let mut opening_jobs = capture_jobs.then(|| CityJobs {
        jobs: locked.iter().map(|&plot| (Job::Tile(plot), 1)).collect(),
        unemployed: 0,
    });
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
                if let Some(jobs) = &mut opening_jobs
                    && count > 0
                {
                    jobs.jobs.push((Job::District { id, slots }, count));
                }
                remaining -= count;
            }
        }
    }
    let improvements = inputs.and_then(|inputs| inputs.improvements);
    let mut ranked = Vec::new();
    if remaining > 0 {
        let plot_yields = worked_plot_yields_for_city(rules, game, city, c, improvements);
        ranked.extend(
            workable
                .into_iter()
                .filter(|p| *p != c.plot && !locked.contains(p))
                .map(|plot| {
                    let yields = plot_yields(plot);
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
    }

    // The existing score ordering supplies the best unconstrained assignment.
    let mut picks = Vec::new();
    let mut unemployed = remaining;
    for (index, job) in ranked.iter().enumerate() {
        let count = job.job.slots().min(unemployed);
        if count == 0 {
            break;
        }
        picks.push((index, Reverse(count)));
        unemployed -= count;
    }

    if c.focus == CitizenFocus::Balanced
        && remaining > 0
        && unemployed == 0
        && ranked
            .iter()
            .map(|work| u64::from(work.job.slots()))
            .sum::<u64>()
            > u64::from(remaining)
    {
        let standalone_inputs;
        let inputs = match inputs {
            Some(inputs) => inputs,
            None => {
                standalone_inputs = CityYieldInputs::for_food(rules, game, city, c);
                &standalone_inputs
            }
        };
        let locked_yields = locked.iter().fold(inputs.initial, |total, &plot| {
            total + worked_plot_yields_with(rules, game, city, plot, inputs.improvements)
        });
        let uses_production = inputs.converts_production_to_food();
        let initial = FoodOutput::new(locked_yields, specialist_yields, uses_production);
        let mut project_food = inputs.food_projection(rules, game, city);
        let mut food = |output: FoodOutput| {
            project_food(
                output.tiles[0].saturating_add(output.specialists[0]),
                output.tiles[1].saturating_add(output.specialists[1]),
            )
        };
        let meets_consumption = |food| !FoodBalance::new(c.population, food).is_starving();
        let output = picks
            .iter()
            .fold(initial, |output, &(index, Reverse(count))| {
                output.add(&ranked[index], count, uses_production)
            });
        if !meets_consumption(food(output)) {
            picks = best_food_jobs(
                &ranked,
                remaining,
                initial,
                uses_production,
                food,
                meets_consumption,
            );
        }
    }

    let ranked_tiles = picks
        .into_iter()
        .filter_map(|(index, Reverse(count))| {
            let work = ranked[index];
            if let Some(jobs) = &mut opening_jobs {
                jobs.jobs.push((work.job, count));
            }
            match work.job {
                Job::Tile(_) => Some(work),
                Job::District { .. } => {
                    specialist_yields += specialist_output(work.yields, count);
                    None
                }
            }
        })
        .collect();
    if let Some(jobs) = &mut opening_jobs {
        jobs.unemployed = unemployed;
    }
    Assignments {
        locked,
        ranked_tiles,
        specialists: specialist_yields,
        unemployed,
        opening_jobs,
    }
}

// Tile outputs accumulate on top of the City Center and locked plots. District
// outputs accumulate separately, preserving the normal yield addition order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct FoodOutput {
    tiles: [i32; 2],
    specialists: [i32; 2],
}

impl FoodOutput {
    fn new(tiles: Yields, specialists: Yields, uses_production: bool) -> Self {
        let output = |yields: Yields| {
            [
                yields.food,
                if uses_production {
                    yields.production
                } else {
                    0
                },
            ]
        };
        Self {
            tiles: output(tiles),
            specialists: output(specialists),
        }
    }

    fn add(mut self, work: &RankedJob, count: u32, uses_production: bool) -> Self {
        let (total, added) = match work.job {
            Job::Tile(_) => (&mut self.tiles, work.yields),
            Job::District { .. } => (&mut self.specialists, specialist_output(work.yields, count)),
        };
        total[0] = total[0].saturating_add(added.food);
        if uses_production {
            total[1] = total[1].saturating_add(added.production);
        }
        self
    }
}

#[derive(Clone, Default)]
struct JobPlan {
    score: i128,
    // A choice of more slots from an earlier ranked job wins a tied score.
    picks: Vec<JobPick>,
}

type JobPick = (usize, Reverse<u32>);

impl JobPlan {
    fn rank(&self) -> (i128, Reverse<&[JobPick]>) {
        (self.score, Reverse(&self.picks))
    }
}

fn best_food_jobs(
    ranked: &[RankedJob],
    workers: u32,
    initial: FoodOutput,
    uses_production: bool,
    mut food: impl FnMut(FoodOutput) -> i32,
    meets_consumption: impl Fn(i32) -> bool,
) -> Vec<JobPick> {
    // At the same worker count and yield state, only the best score and tie
    // break can matter to any later choice. A district can contribute any
    // number of citizens up to its current capacity.
    let mut plans = BTreeMap::from([((0, initial), JobPlan::default())]);
    let mut unused_slots = ranked
        .iter()
        .map(|work| u64::from(work.job.slots()))
        .sum::<u64>();
    for (index, work) in ranked.iter().enumerate() {
        let slots = work.job.slots();
        unused_slots -= u64::from(slots);
        let mut next = BTreeMap::<_, JobPlan>::new();
        for ((assigned, output), plan) in plans {
            let left = workers - assigned;
            let minimum = u64::from(left).saturating_sub(unused_slots) as u32;
            for count in minimum..=left.min(slots) {
                let output = if count > 0 {
                    output.add(work, count, uses_production)
                } else {
                    output
                };
                let score = plan.score + i128::from(work.score) * i128::from(count);
                let entry = next.entry((assigned + count, output)).or_default();
                if entry.picks.is_empty() || score >= entry.score {
                    let mut picks = plan.picks.clone();
                    if count > 0 {
                        picks.push((index, Reverse(count)));
                    }
                    let candidate = JobPlan { score, picks };
                    if entry.picks.is_empty() || candidate.rank() > entry.rank() {
                        *entry = candidate;
                    }
                }
            }
        }
        plans = next;
    }
    // If every assignment starves, reduce the deficit as far as possible,
    // then apply the same score and tie break to equally productive options.
    plans
        .into_iter()
        .map(|((_, output), plan)| {
            let food = food(output);
            let feasible = meets_consumption(food);
            let priority = if feasible { i32::MAX } else { food };
            (priority, plan)
        })
        .max_by(|(a_food, a), (b_food, b)| (a_food, a.rank()).cmp(&(b_food, b.rank())))
        .expect("the unconstrained job assignment supplies enough slots")
        .1
        .picks
}

pub fn assign_citizens(rules: &Ruleset, game: &mut Game, city: CityId) {
    let workable = workable_plots_with_rules(rules, game, city);
    normalize(rules, game, city, &workable);
    let plots = assess(rules, game, city, workable, None, false)
        .plots()
        .collect();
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
