use super::*;

const NEIGHBOR_ORDER: [usize; 6] = [5, 0, 1, 2, 3, 4];
const DOMAIN_CHANGE_COST: i32 = 10_000;

#[derive(Clone, Copy)]
struct Label {
    cost: i32,
    parent: Option<PlotId>,
    sea: bool,
    remaining: u8,
}

#[derive(Default)]
struct OpenList(BTreeMap<i32, VecDeque<PlotId>>);

impl OpenList {
    fn pop(&mut self) -> Option<PlotId> {
        let mut first = self.0.first_entry()?;
        let plot = first.get_mut().pop_front();
        if first.get().is_empty() {
            first.remove();
        }
        plot
    }

    fn insert(&mut self, plot: PlotId, cost: i32) {
        // Native insertion scans from the closer end of the open list.
        let near_head = self.0.first_key_value().is_none_or(|(&head, _)| {
            let tail = *self.0.last_key_value().unwrap().0;
            q8_distance(cost, head) <= q8_distance(cost, tail)
        });
        let plots = self.0.entry(cost).or_default();
        if near_head {
            plots.push_front(plot);
        } else {
            plots.push_back(plot);
        }
    }

    fn decrease(&mut self, plot: PlotId, old_cost: i32, cost: i32) {
        let plots = self.0.get_mut(&old_cost).unwrap();
        // With nonnegative edge costs, a closed label cannot decrease.
        let index = plots.iter().position(|&pending| pending == plot).unwrap();
        plots.remove(index);
        if plots.is_empty() {
            self.0.remove(&old_cost);
        }
        // A decreased label keeps every equal-cost predecessor.
        self.0.entry(cost).or_default().push_back(plot);
    }
}

fn q8_distance(a: i32, b: i32) -> f32 {
    let raw = a - b;
    ((raw >> 8) as f32 + (raw & 255) as f32 / 256.0).abs()
}

#[derive(Clone, Copy)]
enum Departure {
    Ordinary,
    Refill,
    Terminal(CityId),
}

struct Search<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    origin: CityId,
    path_use: PathUse,
    capacities: [u8; 2],
    labels: Vec<Option<Label>>,
    pending: OpenList,
}

impl<'a> Search<'a> {
    fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        origin: CityId,
        path_use: PathUse,
    ) -> Option<Self> {
        let player = game.players.get(actor)?;
        let start = game.cities.get(origin)?.plot;
        game.board.get(start)?;
        let capacities = range_capacity(rules, game, actor, player);
        let mut search = Self {
            rules,
            game,
            actor,
            player,
            origin,
            path_use,
            capacities,
            labels: vec![None; game.board.plots.len()],
            pending: OpenList::default(),
        };
        search.labels[start.0 as usize] = Some(Label {
            cost: 0,
            parent: None,
            sea: false,
            remaining: capacities[0],
        });
        search.pending.insert(start, 0);
        Some(search)
    }

    fn departure(&self, plot: PlotId) -> Departure {
        let observer = (self.path_use == PathUse::TraderSearch).then_some(self.player);
        let Some(city) = stock_trade_embark_city(self.game, plot, observer) else {
            return Departure::Ordinary;
        };
        if city == self.origin
            || has_post(self.game, city, self.actor)
                && self.game.cities.get(city).is_some_and(|host| {
                    !crate::systems::is_at_war(self.game, self.actor, host.owner)
                })
        {
            Departure::Refill
        } else {
            Departure::Terminal(city)
        }
    }

    fn price(&self, plot: PlotId, tile: &crate::model::Plot, domain: Option<bool>) -> i32 {
        if tile.city.is_some()
            || domain.is_none()
            || crate::movement::portals::legacy_tunnel_plot(tile)
        {
            return 100;
        }
        if tile.road == crate::RouteTier::Railroad {
            return 110;
        }
        if tile.road.exists() || matches!(tile.terrain, Terrain::Coast | Terrain::Ocean) {
            return 150;
        }
        let terrain = 1 + i32::from(tile.hills);
        let feature = i32::from(tile.feature.is_some_and(|feature| {
            matches!(
                feature,
                Feature::Woods | Feature::Rainforest | Feature::Marsh
            ) || feature.is_fire_affected()
        }));
        let wonder = crate::geography::terrain_movement_cost(self.game, plot);
        100 + 100 * (terrain + feature.max(wonder)).max(0)
    }

    // Coastal City Centers and naval passages can carry both domains for range.
    fn domain(&self, plot: PlotId, sea: bool) -> Option<bool> {
        let known_center = self
            .game
            .board
            .get(plot)
            .and_then(|tile| tile.city)
            .is_some_and(|city| {
                self.path_use == PathUse::CityStateSearch
                    || self.player.visible.contains(&plot)
                    || self.player.cities.contains(&city)
                    || is_charted_destination(self.player, city, plot)
            });
        let coastal_center = known_center
            && self
                .game
                .board
                .neighbors_into(plot, &mut [PlotId(0); 6])
                .iter()
                .any(|&neighbor| {
                    if self.path_use == PathUse::CityStateSearch
                        || self.player.visible.contains(&neighbor)
                    {
                        water(self.game, neighbor)
                    } else {
                        self.player
                            .known_plots
                            .get(&neighbor)
                            .is_some_and(crate::query::is_water)
                    }
                });
        if coastal_center || stock_dual_surface(self.rules, self.game, plot) {
            None
        } else {
            Some(sea)
        }
    }

    fn step(
        &self,
        current: PlotId,
        label: Label,
        departure: Departure,
        destination: Option<CityId>,
        next: PlotId,
        portal: bool,
    ) -> Option<Label> {
        if portal
            && (label.sea
                || [current, next].into_iter().any(|plot| {
                    (self.path_use == PathUse::CityStateSearch
                        || self.player.visible.contains(&plot))
                        && !crate::geography::passable(self.game, plot)
                }))
        {
            return None;
        }
        let tile = self.game.board.get(next)?;
        if self.path_use == PathUse::CityStateSearch
            && let Some(city) = tile.city.and_then(|id| self.game.cities.get(id))
            && crate::systems::is_at_war(self.game, self.actor, city.owner)
        {
            return None;
        }
        let modes = modes(self.rules, self.game, next);
        // For a plot that supports both domains, preserve the incoming travel mode
        // when the edge admits it. The persisted itinerary needs one mode per plot.
        let sea = [label.sea, !label.sea].into_iter().find(|&sea| {
            (!portal || !sea)
                && modes.contains(&sea)
                && (self.path_use == PathUse::CityStateSearch
                    || !cliff_blocked(
                        self.rules,
                        self.game,
                        self.actor,
                        (current, label.sea),
                        (next, sea),
                        true,
                    ))
                && matches!(
                    step_access(
                        self.rules,
                        self.game,
                        self.actor,
                        self.origin,
                        (current, label.sea),
                        (next, sea),
                        self.path_use,
                    ),
                    Some(StepAccess::Open)
                )
        })?;
        let domain = self.domain(next, sea);
        let hard_transition = self
            .domain(current, label.sea)
            .zip(domain)
            .is_some_and(|(from, to)| from != to);
        let (available, penalty) = match departure {
            Departure::Refill => (
                domain.map_or(self.capacities[0].max(self.capacities[1]), |sea| {
                    self.capacities[usize::from(sea)]
                }),
                0,
            ),
            Departure::Terminal(city) if destination == Some(city) => (3, 0),
            _ if hard_transition => (label.remaining.min(1), DOMAIN_CHANGE_COST),
            _ => (label.remaining, 0),
        };
        let remaining = available.checked_sub(1)?;
        let step = (self.price(next, tile, domain) + penalty) << 8;
        Some(Label {
            cost: label.cost.saturating_add(step),
            parent: Some(current),
            sea,
            remaining,
        })
    }

    fn relax(&mut self, plot: PlotId, next: Label) {
        let label = &mut self.labels[plot.0 as usize];
        if let Some(old) = *label {
            if old.cost <= next.cost {
                return;
            }
            self.pending.decrease(plot, old.cost, next.cost);
        } else {
            self.pending.insert(plot, next.cost);
        }
        *label = Some(next);
    }

    fn run(
        &mut self,
        goal: Option<(CityId, PlotId)>,
        undiscovered_goals: &BTreeSet<PlotId>,
    ) -> (BTreeSet<CityId>, BTreeSet<PlotId>) {
        let geometry = self.game.board.geometry();
        let destination = goal.map(|(city, _)| city);
        let target = goal.map(|(_, plot)| plot);
        let mut ports = BTreeSet::new();
        let mut undiscovered_reached = BTreeSet::new();
        while let Some(plot) = self.pending.pop() {
            let label = self.labels[plot.0 as usize].unwrap();
            let departure = self.departure(plot);
            if goal.is_none()
                && let Departure::Terminal(city) = departure
                && self
                    .game
                    .cities
                    .get(city)
                    .is_some_and(|city| city.plot != plot)
            {
                ports.insert(city);
            }
            if let Some(hex) = geometry.hex(plot) {
                let portals = if self.path_use == PathUse::CityStateSearch {
                    crate::movement::portals::truth_exits(self.rules, self.game, plot)
                } else {
                    crate::movement::portals::known_exits(
                        self.rules,
                        self.game,
                        self.actor,
                        plot,
                        |id| {
                            if self.player.visible.contains(&id) {
                                self.game.board.get(id)
                            } else {
                                self.player.known_plots.get(&id)
                            }
                        },
                    )
                };
                let adjacent = NEIGHBOR_ORDER
                    .into_iter()
                    .filter_map(|direction| geometry.id_at(hex.neighbor(direction)))
                    .filter(|&next| next != plot)
                    .map(|next| (next, false));
                let jumps = portals
                    .into_iter()
                    .filter(|&next| geometry.distance(plot, next) != Some(1))
                    .map(|next| (next, true));
                for (next, portal) in adjacent.chain(jumps) {
                    let traversable = self.path_use == PathUse::CityStateSearch
                        || self.player.discovered.contains(&next)
                        || Some(next) == target;
                    if !traversable && !undiscovered_goals.contains(&next) {
                        continue;
                    }
                    if let Some(candidate) =
                        self.step(plot, label, departure, destination, next, portal)
                    {
                        if traversable {
                            self.relax(next, candidate);
                        } else {
                            // The city can enter its own search as a goal.
                            // In other searches this plot remains undiscovered.
                            undiscovered_reached.insert(next);
                        }
                    }
                }
            }
            if Some(plot) == target {
                break;
            }
        }
        (ports, undiscovered_reached)
    }

    fn label(&self, plot: PlotId) -> Option<Label> {
        self.labels.get(plot.0 as usize).copied().flatten()
    }

    fn itinerary(&self, mut plot: PlotId) -> Option<Itinerary> {
        let mut path = Vec::new();
        let mut domains = Vec::new();
        loop {
            let label = self.label(plot)?;
            path.push(plot);
            domains.push(RouteDomain::from_sea(label.sea));
            let Some(parent) = label.parent else {
                break;
            };
            plot = parent;
        }
        path.reverse();
        domains.reverse();
        Some(Itinerary { path, domains })
    }
}

pub(super) fn find_itinerary(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    to: CityId,
) -> Option<Itinerary> {
    let target = game.cities.get(to)?.plot;
    let search = search_to(
        rules,
        game,
        actor,
        from,
        (to, target),
        PathUse::TraderSearch,
    )?;
    search.itinerary(target)
}

pub(crate) fn city_state_has_path(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    to: CityId,
) -> bool {
    let Some(target) = game.cities.get(to).map(|city| city.plot) else {
        return false;
    };
    search_to(
        rules,
        game,
        actor,
        from,
        (to, target),
        PathUse::CityStateSearch,
    )
    .is_some_and(|search| search.label(target).is_some())
}

fn search_to<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    from: CityId,
    goal: (CityId, PlotId),
    path_use: PathUse,
) -> Option<Search<'a>> {
    let mut search = Search::new(rules, game, actor, from, path_use)?;
    search.run(Some(goal), &BTreeSet::new());
    Some(search)
}

pub(super) fn reachable_destinations(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    destinations: &[CityId],
) -> BTreeSet<CityId> {
    let Some(mut search) = Search::new(rules, game, actor, from, PathUse::TraderSearch) else {
        return BTreeSet::new();
    };
    let goals: BTreeMap<_, _> = destinations
        .iter()
        .filter_map(|&to| game.cities.get(to).map(|city| (to, city.plot)))
        .collect();
    let hidden: BTreeSet<_> = goals
        .values()
        .copied()
        .filter(|p| !search.player.discovered.contains(p))
        .collect();
    let (ports, hidden_reached) = search.run(None, &hidden);
    goals
        .into_iter()
        .filter_map(|(city, plot)| {
            // Reaching the city ends its own search. Only a departure from a
            // different plot of that city can change the common search.
            let reachable = if ports.contains(&city) {
                find_itinerary(rules, game, actor, from, city).is_some()
            } else {
                search.label(plot).is_some() || hidden_reached.contains(&plot)
            };
            reachable.then_some(city)
        })
        .collect()
}
