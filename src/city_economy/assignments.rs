use super::{
    FoodBalance, Workforce, authored_focus_score, city_state, specialist_slots_for_district,
    specialists,
};
use crate::{
    hex::{Board, Hex},
    ids::{CityId, DistrictId, PlotId},
    model::{CitizenFocus, CitizenYieldPreferences, City, Game, YieldPreference},
    modifier::YieldChannel,
    query::{
        CityYieldInputs, workable_plots_with_rules, worked_plot_yields_for_city,
        worked_plot_yields_with,
    },
    rules::Ruleset,
    yields::Yields,
};
use std::{
    cell::LazyCell,
    cmp::{Ordering, Reverse},
    collections::{BTreeMap, BTreeSet},
};

// Authored tie breaks use PlotId for terrain and DistrictId for districts.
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
    plot_order: usize,
    job: Job,
    yields: Yields,
}

/// Work selected for opening yields and retained for authored city settlement.
#[derive(Default)]
pub(crate) struct CityJobs {
    jobs: Vec<(Job, u32)>,
    unemployed: u32,
}

pub(crate) fn uses_stored_workforce(rules: &Ruleset) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
}

#[derive(Clone, Copy)]
struct StoredJobs<'a> {
    city: &'a City,
    state: Option<&'a super::CityState>,
    workforce: &'a Workforce,
}

impl<'a> StoredJobs<'a> {
    fn read(rules: &Ruleset, game: &'a Game, id: CityId) -> Option<Self> {
        if !uses_stored_workforce(rules) {
            return None;
        }
        let city = game.cities.get(id)?;
        Some(Self {
            city,
            state: city_state(game, id),
            workforce: city.workforce.as_ref()?,
        })
    }

    fn plots(self) -> impl Iterator<Item = PlotId> + 'a {
        let locked = self.state.into_iter().flat_map(|s| s.locked_tiles.iter());
        let unlocked = self.city.worked_plots.iter().filter(move |p| {
            **p != self.city.plot && self.state.is_none_or(|s| !s.locked_tiles.contains(p))
        });
        locked
            .filter(move |p| **p != self.city.plot && self.city.worked_plots.contains(p))
            .chain(unlocked)
            .copied()
    }

    fn specialists(self) -> impl Iterator<Item = (DistrictId, u32)> + 'a {
        let mut forced = self
            .state
            .into_iter()
            .flat_map(|s| s.specialists.iter())
            .peekable();
        let mut ordinary = self.workforce.ordinary_specialists.iter().peekable();
        // Merge by DistrictId and value each plot's combined workers together.
        std::iter::from_fn(move || {
            let next = match (forced.peek(), ordinary.peek()) {
                (Some((forced_id, _)), Some((ordinary_id, _))) => forced_id.cmp(ordinary_id),
                (None, Some(_)) => Ordering::Greater,
                _ => Ordering::Less,
            };
            match next {
                Ordering::Less => forced.next().map(|(&id, &count)| (id, count)),
                Ordering::Greater => ordinary.next().map(|(&id, &count)| (id, count)),
                Ordering::Equal => {
                    let (&id, &forced) = forced.next().expect("next forced specialist");
                    let (_, &ordinary) = ordinary.next().expect("next ordinary specialist");
                    Some((id, forced.saturating_add(ordinary)))
                }
            }
        })
        .filter(|&(_, count)| count > 0)
    }

    fn snapshot(self) -> CityJobs {
        CityJobs {
            jobs: self
                .plots()
                .map(|plot| (Job::Tile(plot), 1))
                .chain(
                    self.specialists()
                        .map(|(id, count)| (Job::District { id, slots: count }, count)),
                )
                .collect(),
            unemployed: self.workforce.unassigned,
        }
    }
}

impl CityJobs {
    fn plots(&self) -> impl Iterator<Item = PlotId> + '_ {
        self.jobs.iter().filter_map(|&(job, _)| match job {
            Job::Tile(plot) => Some(plot),
            Job::District { .. } => None,
        })
    }

    fn specialists(&self) -> impl Iterator<Item = (DistrictId, u32)> + '_ {
        self.jobs.iter().filter_map(|&(job, count)| match job {
            Job::District { id, .. } => Some((id, count)),
            Job::Tile(_) => None,
        })
    }

    pub(crate) fn revalue(
        &self,
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        population: u32,
        inputs: &CityYieldInputs<'_>,
    ) -> Yields {
        let mut total = inputs.initial;
        self.add_yields(rules, game, city, population, inputs, &mut total);
        total
    }

    fn add_yields(
        &self,
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        population: u32,
        inputs: &CityYieldInputs<'_>,
        total: &mut Yields,
    ) {
        let stock = uses_stored_workforce(rules);
        let mut remaining = population;
        let mut specialist_yields = Yields::ZERO;
        // Authored settlement may reuse its opening jobs after a Settler completed.
        for &(job, opening_count) in &self.jobs {
            let count = if stock {
                opening_count
            } else {
                opening_count.min(remaining)
            };
            if count == 0 {
                break;
            }
            remaining = remaining.saturating_sub(count);
            match job {
                Job::Tile(plot) => {
                    *total += worked_plot_yields_with(rules, game, city, plot, inputs.improvements);
                }
                Job::District { id, .. } => {
                    specialist_yields += district_output(rules, game, city, id, count);
                }
            }
        }
        let idle = if stock {
            self.unemployed
        } else {
            self.unemployed.min(remaining)
        };
        *total += specialist_yields;
        *total += unemployed_yields(idle, stock);
    }
}

fn district_output(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    id: DistrictId,
    count: u32,
) -> Yields {
    let Some(district) = game.districts.get(id).filter(|d| d.city == city) else {
        return Yields::ZERO;
    };
    if uses_stored_workforce(rules) {
        specialist_output(specialists::stock_worker_yields(rules, district), count)
    } else {
        let (slots, yields) = specialists::jobs(rules, district);
        specialist_output(yields, count.min(slots))
    }
}

fn projected_jobs(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    inputs: Option<&CityYieldInputs<'_>>,
) -> CityJobs {
    let workable = workable_plots_with_rules(rules, game, city);
    assess(rules, game, city, &workable, inputs, None)
}

pub(crate) fn assigned_specialists<'a>(
    rules: &Ruleset,
    game: &'a Game,
    city: CityId,
) -> impl Iterator<Item = (DistrictId, u32)> + 'a {
    let stored = StoredJobs::read(rules, game, city);
    let projected = stored.is_none().then(|| {
        let mut counts = BTreeMap::new();
        for (id, count) in projected_jobs(rules, game, city, None).specialists() {
            let assigned = counts.entry(id).or_insert(0_u32);
            *assigned = assigned.saturating_add(count);
        }
        counts.into_iter()
    });
    stored
        .into_iter()
        .flat_map(StoredJobs::specialists)
        .chain(projected.into_iter().flatten())
}

pub fn citizen_tiles(rules: &Ruleset, game: &Game, city: CityId) -> Vec<PlotId> {
    if let Some(jobs) = StoredJobs::read(rules, game, city) {
        jobs.plots().collect()
    } else {
        projected_jobs(rules, game, city, None).plots().collect()
    }
}

pub fn specialist_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    district_yields(rules, game, city, assigned_specialists(rules, game, city))
}

fn district_yields(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    jobs: impl Iterator<Item = (DistrictId, u32)>,
) -> Yields {
    jobs.fold(Yields::ZERO, |total, (id, count)| {
        total + district_output(rules, game, city, id, count)
    })
}

pub(crate) fn add_citizen_yields(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    inputs: &CityYieldInputs<'_>,
    total: &mut Yields,
    capture_jobs: bool,
) -> Option<CityJobs> {
    if let Some(jobs) = StoredJobs::read(rules, game, city) {
        for plot in jobs.plots() {
            *total += worked_plot_yields_with(rules, game, city, plot, inputs.improvements);
        }
        *total += district_yields(rules, game, city, jobs.specialists());
        *total += unemployed_yields(jobs.workforce.unassigned, true);
        return capture_jobs.then(|| jobs.snapshot());
    }
    let jobs = projected_jobs(rules, game, city, Some(inputs));
    let population = game.cities.get(city).map_or(0, |c| c.population);
    jobs.add_yields(rules, game, city, population, inputs, total);
    capture_jobs.then_some(jobs)
}

fn unemployed_yields(count: u32, stock: bool) -> Yields {
    Yields {
        gold: (i64::from(count) * if stock { 50 } else { 100 }).min(i64::from(i32::MAX)) as i32,
        ..Yields::ZERO
    }
}

fn assess(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    workable: &[PlotId],
    inputs: Option<&CityYieldInputs<'_>>,
    retained: Option<(CityJobs, u32)>,
) -> CityJobs {
    let Some(c) = game.cities.get(city) else {
        return CityJobs::default();
    };
    let stock = uses_stored_workforce(rules);
    let state = city_state(game, city);
    let (mut jobs, remaining) = retained.unwrap_or_else(|| {
        let mut remaining = c.population;
        let mut jobs = CityJobs::default();
        if let Some(state) = state {
            for &plot in &state.locked_tiles {
                if (stock || remaining > 0) && plot != c.plot && workable.contains(&plot) {
                    jobs.jobs.push((Job::Tile(plot), 1));
                    remaining = remaining.saturating_sub(1);
                }
            }
            for (&id, &requested) in &state.specialists {
                if let Some(district) = game.districts.get(id).filter(|d| d.city == city) {
                    let slots = specialist_slots_for_district(rules, district);
                    let limit = if stock { slots } else { slots.min(remaining) };
                    let count = requested.min(limit);
                    if count > 0 {
                        jobs.jobs.push((Job::District { id, slots }, count));
                        remaining = remaining.saturating_sub(count);
                    }
                }
            }
        }
        (jobs, remaining)
    });
    let improvements = inputs.and_then(|inputs| inputs.improvements);
    let mut ranked = Vec::new();
    if remaining > 0 {
        let order = LazyCell::new(|| {
            let mut plots = [PlotId(0); STOCK_CITY_OFFSETS.len()];
            let mut len = 0;
            for plot in stock_city_plots(&game.board, c.plot) {
                plots[len] = plot;
                len += 1;
            }
            (plots, len)
        });
        let plot_order = |plot| {
            if stock {
                // On narrow wrapped maps, the first occurrence wins.
                let (plots, len) = &*order;
                plots[..*len]
                    .iter()
                    .position(|p| *p == plot)
                    .unwrap_or(*len)
            } else {
                0
            }
        };
        let taken: BTreeSet<_> = jobs.plots().collect();
        let plot_yields = worked_plot_yields_for_city(rules, game, city, c, improvements);
        ranked.extend(
            workable
                .iter()
                .copied()
                .filter(|p| *p != c.plot && !taken.contains(p))
                .map(|plot| {
                    let yields = plot_yields(plot);
                    RankedJob {
                        score: if stock {
                            0
                        } else {
                            authored_focus_score(c.focus, yields)
                        },
                        plot_order: plot_order(plot),
                        job: Job::Tile(plot),
                        yields,
                    }
                }),
        );
        for &id in &c.districts {
            let forced = state.and_then(|s| s.specialists.get(&id)).copied();
            if forced.is_some_and(|count| !stock || count == 0) {
                continue;
            }
            if let Some(district) = game.districts.get(id) {
                let (capacity, mut yields) = specialists::jobs(rules, district);
                let already_assigned = jobs
                    .specialists()
                    .filter(|&(d, _)| d == id)
                    .fold(0_u32, |total, (_, count)| total.saturating_add(count));
                let slots = capacity
                    .saturating_sub(already_assigned)
                    .saturating_sub(forced.unwrap_or(0));
                if slots > 0 {
                    if stock {
                        yields = specialists::stock_worker_yields(rules, district);
                    }
                    ranked.push(RankedJob {
                        score: if stock {
                            0
                        } else {
                            authored_focus_score(c.focus, yields)
                        },
                        plot_order: plot_order(district.plot),
                        job: Job::District { id, slots },
                        yields,
                    });
                }
            }
        }
    }

    if stock {
        ranked.sort_unstable_by_key(|work| (work.plot_order, work.job));
        if ranked.is_empty() {
            jobs.unemployed = remaining;
        } else {
            let food_needed = LazyCell::new(|| {
                let standalone_inputs;
                let inputs = match inputs {
                    Some(inputs) => inputs,
                    None => {
                        standalone_inputs = CityYieldInputs::for_food(rules, game, city, c);
                        &standalone_inputs
                    }
                };
                let initial = fixed_food_output(rules, game, city, &jobs, inputs);
                let food = initial.project(&mut inputs.food_projection(rules, game, city));
                FoodBalance::new(c.population, food).whole_food_needed()
            });
            let preferences = c.focus.preferences();
            if remaining == 1 {
                let best = best_stock_job(&ranked, preferences, || *food_needed);
                jobs.jobs.extend(best.map(|job| (job, 1)));
                jobs.unemployed = u32::from(best.is_none());
            } else {
                let (picks, unemployed) =
                    best_stock_jobs(&ranked, remaining, preferences, || *food_needed);
                jobs.jobs.extend(
                    picks
                        .into_iter()
                        .map(|(index, Reverse(count))| (ranked[index].job, count)),
                );
                jobs.unemployed = unemployed;
            }
        }
        return jobs;
    }

    ranked.sort_unstable_by_key(|work| (Reverse(work.score), work.plot_order, work.job));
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
        let uses_production = inputs.converts_production_to_food();
        let initial = fixed_food_output(rules, game, city, &jobs, inputs);
        let mut project_food = inputs.food_projection(rules, game, city);
        let mut food = |output: FoodOutput| output.project(&mut project_food);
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

    jobs.jobs.extend(
        picks
            .into_iter()
            .map(|(index, Reverse(count))| (ranked[index].job, count)),
    );
    jobs.unemployed = unemployed;
    jobs
}

fn fixed_food_output(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    jobs: &CityJobs,
    inputs: &CityYieldInputs<'_>,
) -> FoodOutput {
    let locked_yields = jobs.plots().fold(inputs.initial, |total, plot| {
        total + worked_plot_yields_with(rules, game, city, plot, inputs.improvements)
    });
    let specialist_yields = jobs.specialists().fold(Yields::ZERO, |total, (id, count)| {
        total + district_output(rules, game, city, id, count)
    });
    FoodOutput::new(
        locked_yields,
        specialist_yields,
        inputs.converts_production_to_food(),
    )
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

    fn project(self, food: &mut impl FnMut(i32, i32) -> i32) -> i32 {
        food(
            self.tiles[0].saturating_add(self.specialists[0]),
            self.tiles[1].saturating_add(self.specialists[1]),
        )
    }
}

#[derive(Clone, Default)]
struct JobPlan {
    score: i128,
    // A choice of more slots from an earlier ranked job wins a tied score.
    picks: Vec<JobPick>,
}

type JobPick = (usize, Reverse<u32>);

#[derive(Clone, Copy, Default)]
struct StockJobValue {
    food: i64,
    // An emphasis outranks the combined score of neutral yields.
    score: [i64; 2],
}

impl StockJobValue {
    fn from_yields(preferences: CitizenYieldPreferences, yields: Yields) -> Self {
        let whole = |value: i32| i64::from(value.div_euclid(100));
        let food = whole(yields.food);
        let mut score = [0, 0];
        for (channel, _) in CitizenFocus::YIELD_PRESETS {
            let tier = match preferences.preference(channel) {
                YieldPreference::Favored => 0,
                YieldPreference::Neutral => 1,
                YieldPreference::Ignored => continue,
            };
            let weight = if channel == YieldChannel::Gold { 1 } else { 2 };
            score[tier] += whole(channel.amount(yields)) * weight;
        }
        Self { food, score }
    }

    fn add(self, work: Self) -> Self {
        Self {
            food: self.food.saturating_add(work.food),
            score: [
                self.score[0].saturating_add(work.score[0]),
                self.score[1].saturating_add(work.score[1]),
            ],
        }
    }

    fn takes_precedence(self, skipped: Self, food_needed: &impl Fn() -> i64) -> bool {
        self.score > skipped.score
            || (self.food > skipped.food && {
                let needed = food_needed();
                self.food >= needed && skipped.food < needed
            })
    }
}

fn best_stock_job(
    ranked: &[RankedJob],
    preferences: CitizenYieldPreferences,
    food_needed: impl Fn() -> i64,
) -> Option<Job> {
    let mut best_value = StockJobValue::default();
    let mut best = None;
    for work in ranked {
        let value = StockJobValue::from_yields(preferences, work.yields);
        if value.takes_precedence(best_value, &food_needed) {
            best_value = value;
            best = Some(work.job);
        }
    }
    best
}

fn best_stock_jobs(
    ranked: &[RankedJob],
    workers: u32,
    preferences: CitizenYieldPreferences,
    food_needed: impl Fn() -> i64,
) -> (Vec<JobPick>, u32) {
    let capacity = ranked
        .iter()
        .map(|work| u64::from(work.job.slots()))
        .sum::<u64>();
    let workers_to_place = capacity.min(u64::from(workers)) as usize;
    if workers_to_place == 0 {
        return (Vec::new(), workers);
    }

    // Each position records the chosen portfolio for at most that many workers.
    // Process one slot at a time so each take competes with the preceding skip.
    let mut plans = vec![StockJobValue::default(); workers_to_place + 1];
    let mut choices = Vec::new();
    for work in ranked {
        let weight = StockJobValue::from_yields(preferences, work.yields);
        for _ in 0..(work.job.slots() as usize).min(workers_to_place) {
            let offset = choices.len();
            choices.resize(offset + workers_to_place, false);
            for count in (1..=workers_to_place).rev() {
                let taken = plans[count - 1].add(weight);
                if taken.takes_precedence(plans[count], &food_needed) {
                    plans[count] = taken;
                    choices[offset + count - 1] = true;
                }
            }
        }
    }

    let mut picks = Vec::new();
    let mut left = workers_to_place;
    let mut decisions = choices.rchunks_exact(workers_to_place);
    for (index, work) in ranked.iter().enumerate().rev() {
        let mut picked = 0;
        for _ in 0..(work.job.slots() as usize).min(workers_to_place) {
            let row = decisions.next().expect("each job slot has a decision row");
            if left > 0 && row[left - 1] {
                left -= 1;
                picked += 1;
            }
        }
        if picked > 0 {
            picks.push((index, Reverse(picked)));
        }
    }
    picks.reverse();
    (picks, workers - (workers_to_place - left) as u32)
}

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
    let jobs = assess(rules, game, city, &workable, None, None);
    store_jobs(rules, game, city, jobs);
}

pub(crate) fn population_changed(rules: &Ruleset, game: &mut Game, city: CityId, previous: u32) {
    let Some(c) = game.cities.get(city).filter(|c| c.population != previous) else {
        return;
    };
    let delta = i64::from(c.population) - i64::from(previous);
    if let Some(jobs) = StoredJobs::read(rules, game, city)
        && let Ok(openings) = u32::try_from(i64::from(jobs.workforce.unassigned) + delta)
    {
        let workable = workable_plots_with_rules(rules, game, city);
        let jobs = assess(
            rules,
            game,
            city,
            &workable,
            None,
            Some((jobs.snapshot(), openings)),
        );
        store_jobs(rules, game, city, jobs);
    } else {
        assign_citizens(rules, game, city);
    }
    if uses_stored_workforce(rules) {
        crate::religion::on_population_changed(game, city, previous);
        crate::research_boosts::city_population_changed(rules, game, city);
    }
}

fn store_jobs(rules: &Ruleset, game: &mut Game, city: CityId, jobs: CityJobs) {
    let workforce = uses_stored_workforce(rules).then(|| {
        let mut ordinary_specialists = BTreeMap::new();
        for (id, count) in jobs.specialists() {
            let assigned = ordinary_specialists.entry(id).or_insert(0_u32);
            *assigned = assigned.saturating_add(count);
        }
        if let Some(state) = city_state(game, city) {
            ordinary_specialists.retain(|id, count| {
                *count = count.saturating_sub(state.specialists.get(id).copied().unwrap_or(0));
                *count > 0
            });
        }
        Workforce {
            ordinary_specialists,
            unassigned: jobs.unemployed,
        }
    });
    if let Some(c) = game.cities.get_mut(city) {
        c.worked_plots = jobs.plots().collect();
        c.workforce = workforce;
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

    if !uses_stored_workforce(rules) {
        while state.locked_tiles.len() > c.population as usize {
            state.locked_tiles.pop_last();
        }
    }
    let stock = uses_stored_workforce(rules);
    let mut remaining = c.population.saturating_sub(state.locked_tiles.len() as u32);
    state.specialists.retain(|id, count| {
        let Some(district) = game.districts.get(*id).filter(|d| d.city == city) else {
            return false;
        };
        let slots = specialist_slots_for_district(rules, district);
        let previously_forced = *count > 0;
        *count = (*count).min(if stock { slots } else { slots.min(remaining) });
        remaining = remaining.saturating_sub(*count);
        !stock || !previously_forced || *count > 0
    });

    if stock {
        let total = state.locked_tiles.len() as u64
            + state
                .specialists
                .values()
                .map(|&count| u64::from(count))
                .sum::<u64>();
        let deficit = total.saturating_sub(u64::from(c.population));
        if deficit > 0 {
            // The stock pass releases only the first occupied lock, even if
            // the unpaid deficit is larger than that plot's locked count.
            for plot in stock_city_plots(&game.board, c.plot) {
                if state.locked_tiles.remove(&plot) {
                    break;
                }
                if let Some(district) = game.board.get(plot).and_then(|p| p.district)
                    && let Some(count) = state.specialists.get_mut(&district).filter(|n| **n > 0)
                {
                    *count -= u64::from(*count).min(deficit) as u32;
                    if *count == 0 {
                        state.specialists.remove(&district);
                    }
                    break;
                }
            }
        }
    }
}

// The City Center is free. Visit each of the three rings from its positive r corner.
const STOCK_CITY_OFFSETS: [Hex; 36] = {
    let mut offsets = [Hex { q: 0, r: 0 }; 36];
    let mut radius = 1;
    let mut index = 0;
    while radius <= 3 {
        let mut offset = Hex { q: 0, r: radius };
        let mut direction = 1;
        while direction <= 6 {
            let delta = Hex::DIRECTIONS[direction % 6];
            let mut step = 0;
            while step < radius {
                offsets[index] = offset;
                index += 1;
                offset.q += delta.q;
                offset.r += delta.r;
                step += 1;
            }
            direction += 1;
        }
        radius += 1;
    }
    offsets
};

// Translate each offset separately so wrapping retains the ring order.
pub(crate) fn stock_city_plots(board: &Board, center: PlotId) -> impl Iterator<Item = PlotId> {
    let geometry = board.geometry();
    let center = geometry.hex(center);
    STOCK_CITY_OFFSETS.iter().filter_map(move |offset| {
        let center = center?;
        geometry.id_at(Hex {
            q: center.q.checked_add(offset.q)?,
            r: center.r.checked_add(offset.r)?,
        })
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_worker_matches_the_stock_portfolio_pass() {
        let ranked = [
            (Job::Tile(PlotId(9)), -200, 200),
            (
                Job::District {
                    id: DistrictId(2),
                    slots: 3,
                },
                0,
                400,
            ),
            (Job::Tile(PlotId(7)), 200, 100),
            (Job::Tile(PlotId(3)), 300, 0),
            (Job::Tile(PlotId(1)), 300, 0),
        ]
        .map(|(job, food, production)| RankedJob {
            score: 0,
            plot_order: 0,
            job,
            yields: Yields {
                food,
                production,
                ..Yields::ZERO
            },
        });
        for focus in [
            CitizenFocus::Balanced,
            CitizenFocus::Food,
            CitizenFocus::Production,
            CitizenFocus::Preferences(CitizenYieldPreferences {
                food: YieldPreference::Ignored,
                production: YieldPreference::Ignored,
                ..CitizenYieldPreferences::default()
            }),
        ] {
            for food in [0, 1, 2, 3, 4] {
                for end in 0..=ranked.len() {
                    let choices = &ranked[..end];
                    let (picks, unemployed) =
                        best_stock_jobs(choices, 1, focus.preferences(), || food);
                    let picked = best_stock_job(choices, focus.preferences(), || food);
                    assert!(picked == picks.first().map(|&(index, _)| choices[index].job));
                    assert_eq!(u32::from(picked.is_none()), unemployed);
                }
            }
        }
    }
}
