use super::{FoodBalance, Workforce, city_state, specialist_slots_for_district, specialists};
use crate::{
    hex::{Board, Hex},
    ids::{CityId, DistrictId, PlotId},
    model::{CitizenFocus, CitizenYieldPreferences, City, Game, YieldPreference},
    modifier::YieldChannel,
    query::{
        CityYieldInputs, WorkedPlotYieldSnapshot, workable_plots_with_rules,
        worked_plot_yields_for_city,
    },
    rules::Ruleset,
    yields::Yields,
};
use std::{cell::OnceCell, cmp::Ordering, collections::BTreeMap};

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
    plot_order: usize,
    job: Job,
    yields: Yields,
}

#[derive(Default)]
pub(crate) struct AssignedCityFood<'r> {
    ranked: Vec<RankedJob>,
    inputs: Option<CityYieldInputs<'r>>,
}

impl AssignedCityFood<'_> {
    pub(crate) fn read(self, rules: &Ruleset, game: &Game, id: CityId, city: &City) -> FoodBalance {
        let compose = worked_plot_yields_for_city(rules, game, id, city, None);
        let plot_yields = |plot| {
            self.ranked
                .iter()
                .find(|job| job.job == Job::Tile(plot))
                .map_or_else(|| compose(plot), |job| job.yields)
        };
        let inputs = self
            .inputs
            .unwrap_or_else(|| CityYieldInputs::for_food(rules, game, id, city, &plot_yields));
        let food = inputs.food_from_workforce(rules, game, id, &plot_yields);
        FoodBalance::new(city.population, food)
    }
}

enum AssessmentFood<'a, 'r> {
    Compute,
    Project(&'a CityYieldInputs<'r>),
    Capture(&'a mut AssignedCityFood<'r>),
}

#[derive(Default)]
struct CityJobs {
    jobs: Vec<(Job, u32)>,
    unemployed: u32,
}

#[derive(Clone, Copy)]
struct StoredJobs<'a> {
    city: &'a City,
    state: Option<&'a super::CityState>,
    workforce: &'a Workforce,
}

impl<'a> StoredJobs<'a> {
    fn read(_rules: &Ruleset, game: &'a Game, id: CityId) -> Option<Self> {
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

    fn add_yields(
        &self,
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        plot_yields: &impl Fn(PlotId) -> Yields,
        total: &mut Yields,
    ) {
        let mut specialist_yields = Yields::ZERO;
        for &(job, opening_count) in &self.jobs {
            let count = { opening_count };
            if count == 0 {
                break;
            }
            match job {
                Job::Tile(plot) => {
                    *total += plot_yields(plot);
                }
                Job::District { id, .. } => {
                    specialist_yields += district_output(rules, game, city, id, count);
                }
            }
        }
        let idle = { self.unemployed };
        *total += specialist_yields;
        *total += unemployed_yields(idle);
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
    specialist_output(specialists::stock_worker_yields(rules, district), count)
}

fn projected_jobs(rules: &Ruleset, game: &Game, city: CityId) -> CityJobs {
    let Some(c) = game.cities.get(city) else {
        return CityJobs::default();
    };
    let plot_yields = worked_plot_yields_for_city(rules, game, city, c, None);
    let workable = workable_plots_with_rules(rules, game, city);
    assess(
        rules,
        game,
        city,
        &workable,
        AssessmentFood::Compute,
        None,
        &plot_yields,
    )
}

pub(crate) fn assigned_specialists<'a>(
    rules: &Ruleset,
    game: &'a Game,
    city: CityId,
) -> impl Iterator<Item = (DistrictId, u32)> + 'a {
    let stored = StoredJobs::read(rules, game, city);
    let projected = stored.is_none().then(|| {
        let mut counts = BTreeMap::new();
        for (id, count) in projected_jobs(rules, game, city).specialists() {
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
        projected_jobs(rules, game, city).plots().collect()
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
    plot_yields: &impl Fn(PlotId) -> Yields,
    total: &mut Yields,
) {
    if let Some(jobs) = StoredJobs::read(rules, game, city) {
        for plot in jobs.plots() {
            *total += plot_yields(plot);
        }
        *total += district_yields(rules, game, city, jobs.specialists());
        *total += unemployed_yields(jobs.workforce.unassigned);
        return;
    }
    let workable = workable_plots_with_rules(rules, game, city);
    let jobs = assess(
        rules,
        game,
        city,
        &workable,
        AssessmentFood::Project(inputs),
        None,
        plot_yields,
    );
    jobs.add_yields(rules, game, city, plot_yields, total);
}

fn unemployed_yields(count: u32) -> Yields {
    Yields {
        gold: (i64::from(count) * { 50 }).min(i64::from(i32::MAX)) as i32,
        ..Yields::ZERO
    }
}

fn assess<'r>(
    rules: &'r Ruleset,
    game: &Game,
    city: CityId,
    workable: &[PlotId],
    food: AssessmentFood<'_, 'r>,
    retained: Option<(StoredJobs<'_>, u32)>,
    plot_yields: &impl Fn(PlotId) -> Yields,
) -> CityJobs {
    let Some(c) = game.cities.get(city) else {
        return CityJobs::default();
    };

    let state = city_state(game, city);
    let (mut jobs, remaining, taken) = match retained {
        Some((stored, openings)) => (stored.snapshot(), openings, Some(&stored.city.worked_plots)),
        None => {
            let mut remaining = c.population;
            let mut jobs = CityJobs::default();
            if let Some(state) = state {
                for &plot in &state.locked_tiles {
                    if plot != c.plot && workable.contains(&plot) {
                        jobs.jobs.push((Job::Tile(plot), 1));
                        remaining = remaining.saturating_sub(1);
                    }
                }
                for (&id, &requested) in &state.specialists {
                    if let Some(district) = game.districts.get(id).filter(|d| d.city == city) {
                        let slots = specialist_slots_for_district(rules, district);
                        let limit = { slots };
                        let count = requested.min(limit);
                        if count > 0 {
                            jobs.jobs.push((Job::District { id, slots }, count));
                            remaining = remaining.saturating_sub(count);
                        }
                    }
                }
            }
            (jobs, remaining, state.map(|state| &state.locked_tiles))
        }
    };
    let mut ranked = Vec::with_capacity(if remaining > 0 { workable.len() } else { 0 });
    if remaining > 0 {
        let plot_order = stock_plot_order(&game.board, c.plot);
        // Within the workable, non-center candidates, fixed tiles are the
        // stored worked plots on growth and the locked tiles on fresh assignment.
        ranked.extend(
            workable
                .iter()
                .copied()
                .filter(|p| *p != c.plot && taken.is_none_or(|taken| !taken.contains(p)))
                .map(|plot| {
                    let yields = plot_yields(plot);
                    RankedJob {
                        plot_order: plot_order(plot),
                        job: Job::Tile(plot),
                        yields,
                    }
                }),
        );
        for &id in &c.districts {
            let forced = state.and_then(|s| s.specialists.get(&id)).copied();
            if forced.is_some_and(|count| count == 0) {
                continue;
            }
            if let Some(district) = game.districts.get(id) {
                let capacity = specialist_slots_for_district(rules, district);
                if capacity == 0 {
                    continue;
                }
                let already_assigned = jobs
                    .specialists()
                    .filter(|&(d, _)| d == id)
                    .fold(0_u32, |total, (_, count)| total.saturating_add(count));
                let slots = capacity
                    .saturating_sub(already_assigned)
                    .saturating_sub(forced.unwrap_or(0));
                if slots > 0 {
                    ranked.push(RankedJob {
                        plot_order: plot_order(district.plot),
                        job: Job::District { id, slots },
                        yields: specialists::stock_worker_yields(rules, district),
                    });
                }
            }
        }
    }

    let standalone = OnceCell::new();
    {
        ranked.sort_unstable_by_key(|work| (work.plot_order, work.job));
        if ranked.is_empty() {
            jobs.unemployed = remaining;
        } else {
            let needed = OnceCell::new();
            let food_needed = |fixed: &CityJobs| {
                *needed.get_or_init(|| {
                    let inputs = match &food {
                        AssessmentFood::Project(inputs) => inputs,
                        _ => standalone.get_or_init(|| {
                            CityYieldInputs::for_food(rules, game, city, c, plot_yields)
                        }),
                    };
                    let initial = fixed_food_output(rules, game, city, fixed, inputs, plot_yields);
                    let food = initial.project(&mut inputs.food_projection(rules, game, city));
                    FoodBalance::new(c.population, food).whole_food_needed()
                })
            };
            let preferences = c.focus.preferences();
            if remaining == 1 {
                let best = best_stock_job(&ranked, preferences, || food_needed(&jobs));
                jobs.jobs.extend(best.map(|job| (job, 1)));
                jobs.unemployed = u32::from(best.is_none());
            } else {
                jobs.unemployed =
                    best_stock_jobs(&ranked, remaining, preferences, food_needed, &mut jobs);
            }
        }
    }
    if let AssessmentFood::Capture(output) = food {
        output.ranked = ranked;
        output.inputs = standalone.into_inner();
    }
    jobs
}

fn fixed_food_output(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    jobs: &CityJobs,
    inputs: &CityYieldInputs<'_>,
    plot_yields: &impl Fn(PlotId) -> Yields,
) -> FoodOutput {
    let locked_yields = jobs
        .plots()
        .fold(inputs.initial, |total, plot| total + plot_yields(plot));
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

    fn project(self, food: &mut impl FnMut(i32, i32) -> i32) -> i32 {
        food(
            self.tiles[0].saturating_add(self.specialists[0]),
            self.tiles[1].saturating_add(self.specialists[1]),
        )
    }
}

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
        if preferences == CitizenYieldPreferences::default() {
            let neutral = 2
                * (food
                    + whole(yields.production)
                    + whole(yields.science)
                    + whole(yields.culture)
                    + whole(yields.faith))
                + whole(yields.gold);
            return Self {
                food,
                score: [0, neutral],
            };
        }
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
        // Each slot draws from six i32 yields divided by 100 and weighted by at
        // most two. Even u32::MAX workers cannot overflow these i64 totals.
        Self {
            food: self.food + work.food,
            score: [self.score[0] + work.score[0], self.score[1] + work.score[1]],
        }
    }

    fn takes_precedence(self, skipped: Self, food_needed: &impl Fn() -> i64) -> bool {
        self.score > skipped.score
            || (self.food >= 0 && self.food > skipped.food && {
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
    food_needed: impl Fn(&CityJobs) -> i64,
    picks: &mut CityJobs,
) -> u32 {
    let capacity = ranked
        .iter()
        .map(|work| u64::from(work.job.slots().min(workers)))
        .sum::<u64>();
    let workers_to_place = capacity.min(u64::from(workers)) as usize;
    if workers_to_place == 0 {
        return workers;
    }

    // Each position records the chosen portfolio for at most that many workers.
    // Process one slot at a time so each take competes with the preceding skip.
    let mut plans = vec![StockJobValue::default(); workers_to_place + 1];
    let slots = usize::try_from(capacity).expect("job slots fit in memory");
    let decision_count = slots
        .checked_mul(workers_to_place)
        .expect("job decisions fit in memory");
    let mut choices = vec![false; decision_count];
    let mut rows = choices.chunks_exact_mut(workers_to_place);
    let mut active = 0;
    let mut remaining_slots = slots;
    for work in ranked {
        let weight = StockJobValue::from_yields(preferences, work.yields);
        for _ in 0..(work.job.slots() as usize).min(workers_to_place) {
            let row = rows.next().expect("each job slot has a decision row");
            remaining_slots -= 1;
            // Counts above the number of processed slots have identical plans
            // and decisions. Keep just the first entry for those counts.
            if active < workers_to_place {
                plans[active + 1] = plans[active];
                active += 1;
            }
            // Each later slot can reduce the count by at most one during
            // reconstruction. Lower columns cannot affect the final plan.
            let first = workers_to_place.saturating_sub(remaining_slots).max(1);
            for count in (first..=active).rev() {
                let taken = plans[count - 1].add(weight);
                if taken.takes_precedence(plans[count], &|| food_needed(picks)) {
                    plans[count] = taken;
                    row[count - 1] = true;
                }
            }
        }
    }

    let start = picks.jobs.len();
    let mut left = workers_to_place;
    let mut remaining_slots = slots;
    let mut decisions = choices.rchunks_exact(workers_to_place);
    for work in ranked.iter().rev() {
        let mut picked = 0;
        for _ in 0..(work.job.slots() as usize).min(workers_to_place) {
            let row = decisions.next().expect("each job slot has a decision row");
            if left > 0 && row[left.min(remaining_slots) - 1] {
                left -= 1;
                picked += 1;
            }
            remaining_slots -= 1;
        }
        if picked > 0 {
            picks.jobs.push((work.job, picked));
        }
    }
    picks.jobs[start..].reverse();
    workers - (workers_to_place - left) as u32
}

pub fn assign_citizens(rules: &Ruleset, game: &mut Game, city: CityId) {
    assign_citizens_with_snapshot(rules, game, city, None);
}

pub(crate) fn assign_citizens_with_snapshot(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    snapshot: Option<&WorkedPlotYieldSnapshot>,
) {
    assign_citizens_inner(rules, game, city, snapshot, AssessmentFood::Compute);
}

/// Keep the live inputs read while ranking jobs for the final growth focus.
pub(crate) fn assign_citizens_for_growth_focus<'r>(
    rules: &'r Ruleset,
    game: &mut Game,
    city: CityId,
) -> AssignedCityFood<'r> {
    let mut food = AssignedCityFood::default();
    assign_citizens_inner(rules, game, city, None, AssessmentFood::Capture(&mut food));
    food
}

fn assign_citizens_inner<'r>(
    rules: &'r Ruleset,
    game: &mut Game,
    city: CityId,
    snapshot: Option<&WorkedPlotYieldSnapshot>,
    food: AssessmentFood<'_, 'r>,
) {
    let workable = workable_plots_with_rules(rules, game, city);
    normalize(rules, game, city, &workable);
    let Some(c) = game.cities.get(city) else {
        return;
    };
    let jobs = {
        let compose = worked_plot_yields_for_city(rules, game, city, c, None);
        let snapshot = snapshot.and_then(WorkedPlotYieldSnapshot::populated);
        let plot_yields = |plot| {
            snapshot
                .and_then(|snapshot| snapshot.get(plot))
                .unwrap_or_else(|| compose(plot))
        };
        assess(rules, game, city, &workable, food, None, &plot_yields)
    };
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
        let jobs = {
            let plot_yields = worked_plot_yields_for_city(rules, game, city, c, None);
            assess(
                rules,
                game,
                city,
                &workable,
                AssessmentFood::Compute,
                Some((jobs, openings)),
                &plot_yields,
            )
        };
        store_jobs(rules, game, city, jobs);
    } else {
        assign_citizens(rules, game, city);
    }
    {
        crate::religion::on_population_changed(game, city, previous);
        crate::research_boosts::city_population_changed(rules, game, city);
    }
}

fn store_jobs(_rules: &Ruleset, game: &mut Game, city: CityId, jobs: CityJobs) {
    let Some(c) = game.cities.get(city) else {
        return;
    };
    let workforce = {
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
    };
    if c.workforce.as_ref().is_some_and(|existing| {
        existing.unassigned == workforce.unassigned
            && existing.ordinary_specialists == workforce.ordinary_specialists
    }) {
        let mut count = 0;
        let same_plots = jobs.plots().all(|plot| {
            count += 1;
            c.worked_plots.contains(&plot)
        });
        if same_plots && count == c.worked_plots.len() {
            return;
        }
    }
    let c = game.cities.get_mut(city).expect("city still exists");
    c.worked_plots = jobs.plots().collect();
    c.workforce = Some(workforce);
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

    let mut remaining = c.population.saturating_sub(state.locked_tiles.len() as u32);
    state.specialists.retain(|id, count| {
        let Some(district) = game.districts.get(*id).filter(|d| d.city == city) else {
            return false;
        };
        let slots = specialist_slots_for_district(rules, district);
        let previously_forced = *count > 0;
        *count = (*count).min(slots);
        remaining = remaining.saturating_sub(*count);
        !previously_forced || *count > 0
    });

    {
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

fn stock_plot_order(board: &Board, center: PlotId) -> impl Fn(PlotId) -> usize {
    const OUTSIDE: usize = STOCK_CITY_OFFSETS.len();
    const ORDERS: [[usize; 7]; 7] = {
        let mut orders = [[OUTSIDE; 7]; 7];
        let mut index = 0;
        while index < STOCK_CITY_OFFSETS.len() {
            let offset = STOCK_CITY_OFFSETS[index];
            orders[(offset.r + 3) as usize][(offset.q + 3) as usize] = index;
            index += 1;
        }
        orders
    };
    let geometry = board.geometry();
    let center = geometry.hex(center);
    let width = i64::from(board.width);
    let wraps = board.wrap_x;
    move |plot| {
        let (Some(center), Some(plot)) = (center, geometry.hex(plot)) else {
            return OUTSIDE;
        };
        let row = i64::from(plot.r) - i64::from(center.r) + 3;
        let Some(row) = ORDERS.get(row as usize) else {
            return OUTSIDE;
        };
        let column = i64::from(plot.q) - i64::from(center.q) + 3;
        if wraps && width < 7 {
            // Multiple offsets can wrap to the same plot. Use the first in
            // the stock ring walk, even when the shortest offset comes later.
            return (column.rem_euclid(width)..7)
                .step_by(width as usize)
                .map(|column| row[column as usize])
                .min()
                .unwrap_or(OUTSIDE);
        }
        let column = if wraps && !(0..7).contains(&column) {
            column.rem_euclid(width)
        } else {
            column
        };
        row.get(column as usize).copied().unwrap_or(OUTSIDE)
    }
}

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
    use std::collections::BTreeSet;

    #[test]
    fn candidate_tiles_follow_fresh_locks_or_retained_work() {
        use crate::setup::{GameConfig, new_game};

        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                width: 20,
                height: 14,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let center = PlotId(0);
        let ordinary = PlotId(1);
        let lock = PlotId(2);
        let outside = PlotId(20);
        let city = game.cities.insert(City {
            plot: center,
            population: 2,
            worked_plots: [ordinary, outside].into(),
            workforce: Some(Workforce::default()),
            ..City::default()
        });
        game.systems
            .city_economy
            .cities
            .entry(city)
            .or_default()
            .locked_tiles = [center, lock, outside].into();

        let workable = [center, ordinary, lock];
        let plot_yields = |plot| Yields {
            production: if plot == center { 1000 } else { 100 },
            ..Yields::ZERO
        };
        let fresh = assess(
            &rules,
            &game,
            city,
            &workable,
            AssessmentFood::Compute,
            None,
            &plot_yields,
        );
        assert_eq!(fresh.plots().collect::<Vec<_>>(), [lock, ordinary]);
        assert_eq!(fresh.unemployed, 0);

        let stored = StoredJobs::read(&rules, &game, city).unwrap();
        let grown = assess(
            &rules,
            &game,
            city,
            &workable,
            AssessmentFood::Compute,
            Some((stored, 1)),
            &plot_yields,
        );
        assert_eq!(grown.plots().collect::<Vec<_>>(), [outside, ordinary, lock]);
        assert_eq!(grown.unemployed, 0);
    }

    #[test]
    fn assigned_food_uses_the_published_workforce_after_starvation_ranking() {
        use crate::{
            model::{Improvement, ImprovementKind, PlayerKind, Plot, Terrain},
            setup::{GameConfig, new_game},
        };

        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                width: 20,
                height: 14,
                major_players: 2,
                city_states: 1,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let owner = game
            .players
            .iter()
            .find(|(_, player)| player.kind == PlayerKind::CityState)
            .map(|(id, _)| id)
            .unwrap();
        let center = PlotId(7 * game.board.width + 10);
        let [mine, grass, lock] = {
            let mut tiles = stock_city_plots(&game.board, center);
            std::array::from_fn(|_| tiles.next().unwrap())
        };
        for (id, terrain) in [
            (center, Terrain::Grassland),
            (mine, Terrain::Desert),
            (grass, Terrain::Grassland),
            (lock, Terrain::Desert),
        ] {
            *game.board.get_mut(id).unwrap() = Plot {
                terrain,
                owner: Some(owner),
                ..Plot::default()
            };
        }
        let mine_tile = game.board.get_mut(mine).unwrap();
        mine_tile.hills = true;
        mine_tile.improvement = Some(Improvement {
            kind: ImprovementKind::Mine,
            pillaged: false,
        });
        let city = game.cities.insert(City {
            owner,
            plot: center,
            population: 2,
            focus: CitizenFocus::Production,
            territory: [center, mine, grass, lock].into(),
            worked_plots: [mine, lock].into(),
            workforce: Some(Workforce::default()),
            ..City::default()
        });
        game.cities.get_mut(city).unwrap().set_loyalty(100);
        game.board.get_mut(center).unwrap().city = Some(city);
        game.systems
            .city_economy
            .cities
            .entry(city)
            .or_default()
            .locked_tiles
            .insert(lock);
        let before = crate::query::city_food(&rules, &game, city);
        let assigned_food = assign_citizens_for_growth_focus(&rules, &mut game, city);
        let state = game.cities.get(city).unwrap();
        assert!(assigned_food.inputs.is_some());
        assert_eq!(state.worked_plots, [grass, lock].into());
        let final_food = crate::query::city_food(&rules, &game, city);
        assert!(final_food > before);
        assert_eq!(
            assigned_food.read(&rules, &game, city, state).raw_q8(),
            FoodBalance::new(state.population, final_food).raw_q8(),
        );
    }

    #[test]
    fn stock_plot_order_matches_ring_walk_at_edges_and_wrapped_aliases() {
        for width in 1..=12 {
            for wraps in [false, true] {
                let board = Board::new(width, 8, wraps, Default::default());
                for center in (0..width * 8).map(PlotId) {
                    let mut seen = BTreeSet::new();
                    let mut ordered = stock_city_plots(&board, center)
                        .filter(|&plot| seen.insert(plot))
                        .collect::<Vec<_>>();
                    ordered.extend(
                        (0..width * 8)
                            .map(PlotId)
                            .filter(|plot| !seen.contains(plot)),
                    );
                    let order = stock_plot_order(&board, center);
                    let mut actual = (0..width * 8).map(PlotId).collect::<Vec<_>>();
                    actual.sort_by_key(|&plot| (order(plot), plot));
                    assert_eq!(actual, ordered);
                }
            }
        }
    }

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
                    let mut picks = CityJobs::default();
                    let unemployed =
                        best_stock_jobs(choices, 1, focus.preferences(), |_| food, &mut picks);
                    let picked = best_stock_job(choices, focus.preferences(), || food);
                    assert!(picked == picks.jobs.first().map(|&(job, _)| job));
                    assert_eq!(u32::from(picked.is_none()), unemployed);
                }
            }
        }
    }

    #[test]
    fn restricted_portfolio_matches_full_rows() {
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
            (Job::Tile(PlotId(7)), 250, 125),
            (
                Job::District {
                    id: DistrictId(3),
                    slots: 2,
                },
                300,
                -1,
            ),
            (Job::Tile(PlotId(1)), 300, 0),
        ]
        .map(|(job, food, production)| RankedJob {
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
            let preferences = focus.preferences();
            for workers in 0..=9 {
                for food in 0..=24 {
                    // Evaluate the full recurrence and track actual selections
                    // in every column so this oracle needs no reconstruction.
                    let mut plans = vec![(StockJobValue::default(), Vec::new()); workers + 1];
                    for work in &ranked {
                        let weight = StockJobValue::from_yields(preferences, work.yields);
                        for _ in 0..work.job.slots().min(workers as u32) {
                            for n in (1..=workers).rev() {
                                let taken = plans[n - 1].0.add(weight);
                                if taken.takes_precedence(plans[n].0, &|| food) {
                                    let mut jobs = plans[n - 1].1.clone();
                                    jobs.push(work.job);
                                    plans[n] = (taken, jobs);
                                }
                            }
                        }
                    }
                    let locked = Job::Tile(PlotId(77));
                    let mut picks = CityJobs {
                        jobs: vec![(locked, 1)],
                        unemployed: 0,
                    };
                    let unemployed =
                        best_stock_jobs(&ranked, workers as u32, preferences, |_| food, &mut picks);
                    let expected = &plans[workers].1;
                    assert_eq!(unemployed as usize, workers - expected.len());
                    assert!(picks.jobs.first() == Some(&(locked, 1)));
                    assert!(
                        picks.jobs[1..]
                            .iter()
                            .flat_map(|&(job, count)| std::iter::repeat_n(job, count as usize))
                            .eq(expected.iter().copied())
                    );
                }
            }
        }
    }
}
