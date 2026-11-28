use super::{StockOpen, StockPriority, StockScore, Travel, stock_adjacent};
use crate::{
    MovementPoints,
    content::STOCK_RULESET_ID,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, PlayerKind},
    query::{
        self, Landing, OccupancyLayer,
        movement::{self, observed::Facts},
    },
    rules::{Domain, Ruleset},
    unit_orders::{
        hold_placement,
        routes::{Goal, RouteSearch, route_edges},
    },
};
use std::collections::{BTreeMap, VecDeque, btree_map::Entry};

const REACHABLE_TURNS: u32 = 2;
const WANDER_RANGE: u32 = 5;

/// Ordered destinations for the ordinary land case of Free City Wander Near Camp.
/// The engine draws from these and executes the resulting Move To using its live
/// movement budget. This projection never spends movement or draws randomness.
pub(crate) fn stock_free_city_wander_destinations(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
    home: CityId,
) -> Vec<PlotId> {
    let Some(player) = game.players.get(actor) else {
        return Vec::new();
    };
    let Some(home) = game.cities.get(home).filter(|city| city.owner == actor) else {
        return Vec::new();
    };
    if rules.id != STOCK_RULESET_ID || player.kind != PlayerKind::FreeCities {
        return Vec::new();
    }
    let facts = Facts {
        game,
        actor,
        player,
    };
    let Some(mut search) = RouteSearch::new(rules, facts, false, id, Goal::ReachableLand, true)
    else {
        return Vec::new();
    };
    let mut destinations = Vec::new();
    for arrival in reachable(&mut search, id) {
        let plot = arrival.plot;
        if arrival.travel.turn != 1
            || plot == search.origin.plot
            || !home.territory.contains(&plot)
            || game
                .board
                .get(plot)
                .is_none_or(|tile| tile.owner != Some(actor))
            || game
                .board
                .distance(home.plot, plot)
                .is_none_or(|distance| distance > WANDER_RANGE)
        {
            continue;
        }
        let occupants = &search.occupants[&plot];
        if !occupants.iter().any(|unit| facts.at_war(unit.owner))
            && !hold_placement::route_plot_full(rules, facts, &search.members, plot, occupants)
        {
            destinations.push(plot);
        }
    }
    destinations
}

/// The Operation Move To planner considers the first eligible plot in cache
/// insertion order, using two turns of projected full movement.
pub(crate) fn stock_operation_reachable_plots(
    rules: &Ruleset,
    facts: Facts<'_>,
    id: UnitId,
) -> Vec<PlotId> {
    let Some(mut search) =
        RouteSearch::new(rules, facts, false, id, Goal::OperationReachability, true)
    else {
        return Vec::new();
    };
    reachable(&mut search, id)
        .into_iter()
        .map(|arrival| arrival.plot)
        .collect()
}

#[derive(Clone, Copy)]
struct Arrival {
    plot: PlotId,
    embarked: u8,
    travel: Travel,
    score: StockScore,
    terminal: bool,
}

impl Arrival {
    fn priority(self) -> StockPriority {
        StockPriority {
            total: self.score,
            known: self.score,
        }
    }
}

fn reachable(search: &mut RouteSearch<'_, '_>, id: UnitId) -> Vec<Arrival> {
    let operation = matches!(search.goal, Goal::OperationReachability);
    let facts = search.facts;
    let rules = search.rules;
    let game = facts.game;
    let origin = search.origin;
    let geometry = game.board.geometry();
    let land_formation = search
        .member_facts
        .iter()
        .all(|member| member.domain() == Domain::Land);
    if !operation
        && (origin.embarked != 0
            || game.board.get(origin.plot).is_none_or(query::is_water)
            || !land_formation)
    {
        return Vec::new();
    }
    let (Some(formation), Some(unit)) = (
        query::unit_stats(rules, game, id),
        query::unescorted_unit_stats(rules, game, id),
    ) else {
        return Vec::new();
    };
    let full = MovementPoints::from_quarters(formation.movement.quarters() / 4 * 4);
    let radius = unit.movement.quarters() / 4 * u64::from(REACHABLE_TURNS);
    let capacity = radius
        .saturating_mul(radius + 1)
        .saturating_mul(3)
        .saturating_add(1)
        .min(game.board.plots.len() as u64) as usize;
    let start = Arrival {
        plot: origin.plot,
        embarked: origin.embarked,
        travel: Travel {
            turn: 1,
            remaining: full,
            exit_cost: MovementPoints::ZERO,
        },
        score: StockScore::default(),
        terminal: full.is_empty(),
    };
    let mut results = Vec::with_capacity(capacity);
    let mut insertion_order = Vec::new();
    if operation {
        insertion_order.push(origin.plot);
    }
    let mut labels = BTreeMap::from([(start.plot, start)]);
    let mut open = StockOpen(VecDeque::from([(start.priority(), start.plot)]));
    while let Some((_, plot)) = open.pop() {
        let parent = labels[&plot];
        if !operation {
            // Positive edge scores settle the plot's label before it is popped.
            results.push(parent);
            if results.len() == capacity {
                break;
            }
        }
        let parent_revealed = facts.player.discovered.contains(&plot);
        if parent.terminal || (plot != origin.plot && !parent_revealed) {
            continue;
        }
        search.set_position(super::Position {
            plot,
            embarked: parent.embarked,
        });
        let controlled = !operation
            && plot != origin.plot
            && movement::stock_route_controlled(
                rules,
                facts,
                false,
                &search.members,
                (plot, None),
                None,
            );
        let mut surrounding = [PlotId(0); 6];
        let adjacent = stock_adjacent(geometry, plot, &mut surrounding);
        for edge in route_edges(adjacent, &[]) {
            let revealed = facts.player.discovered.contains(&edge.to);
            if operation && !revealed {
                continue;
            }
            let Some((position, landing, cost)) = search.quote(edge, true) else {
                continue;
            };
            let child = position.plot;
            let hostile = landing == Landing::StopOnly
                || search.occupants[&child].iter().any(|unit| {
                    facts.at_war(unit.owner)
                        && (!operation
                            || search.members.iter().enumerate().any(|(i, (_, mover))| {
                                let layer = OccupancyLayer::for_unit(
                                    rules,
                                    &mover.kind,
                                    position.embarked & (1 << i) != 0,
                                );
                                layer.is_some_and(OccupancyLayer::is_surface_combat)
                                    && layer
                                        == OccupancyLayer::for_unit(rules, unit.kind, unit.embarked)
                            }))
                });
            if controlled && !hostile {
                continue;
            }
            let price = if revealed || parent_revealed {
                let Some(price) = movement::route_price(rules, facts, &search.members, cost) else {
                    continue;
                };
                price
            } else {
                MovementPoints::ONE
            };
            let slowed = operation
                && !hostile
                && movement::stock_route_controlled(
                    rules,
                    facts,
                    false,
                    &search.members,
                    (child, None),
                    None,
                );
            let (mut travel, mut charged) = parent.travel.step(
                price,
                parent.travel.remaining.is_empty().then_some(full),
                None,
                slowed,
                plot == origin.plot,
            );
            if travel.turn > REACHABLE_TURNS {
                continue;
            }
            if operation && hostile {
                charged =
                    MovementPoints::from_quarters(charged.quarters() + travel.remaining.quarters());
                travel.remaining = MovementPoints::ZERO;
            }
            let tile = game
                .board
                .get(child)
                .expect("reachable child is on the board");
            let adjustment = (if operation && revealed { 2 } else { 3 })
                + if travel.remaining.is_empty() {
                    let outside = revealed && tile.owner != Some(facts.actor());
                    4 + 3 * u64::from(outside)
                } else {
                    0
                }
                + if operation && revealed && land_formation && query::is_water(tile) {
                    1_000
                } else {
                    0
                };
            let arrival = Arrival {
                plot: child,
                embarked: position.embarked,
                travel,
                score: parent
                    .score
                    .plus(StockScore::movement(charged))
                    .plus(StockScore::points(adjustment)),
                terminal: hostile,
            };
            match labels.entry(child) {
                Entry::Vacant(entry) => {
                    entry.insert(arrival);
                    if operation {
                        insertion_order.push(child);
                    }
                    open.insert_with_ties(arrival.priority(), child, operation);
                }
                Entry::Occupied(mut entry) if arrival.score < entry.get().score => {
                    entry.insert(arrival);
                    open.decrease(arrival.priority(), child);
                }
                Entry::Occupied(_) => {}
            }
        }
    }
    if operation {
        insertion_order
            .into_iter()
            .map(|plot| labels[&plot])
            .collect()
    } else {
        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::Board,
        model::{City, Plot, Unit},
        setup::{GameConfig, new_game},
    };

    const FREE_CITIES: PlayerId = PlayerId(0);
    const RIVAL: PlayerId = PlayerId(1);

    fn fixture(board: Board, origin: PlotId) -> (Ruleset, Game, UnitId) {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        game.board = board;
        game.units = Default::default();
        game.cities = Default::default();
        game.systems.geography = Default::default();
        game.systems.entity_knowledge = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.cities.clear();
            player.known_plots.clear();
            player.discovered.clear();
            player.visible.clear();
        }
        let player = game.players.get_mut(FREE_CITIES).unwrap();
        player.kind = PlayerKind::FreeCities;
        for (index, tile) in game.board.plots.iter().enumerate() {
            let plot = PlotId(index as u32);
            player.known_plots.insert(plot, tile.clone());
            player.discovered.insert(plot);
            player.visible.insert(plot);
        }
        let mover = add_warrior(&mut game, FREE_CITIES, origin);
        (rules, game, mover)
    }

    fn add_warrior(game: &mut Game, owner: PlayerId, plot: PlotId) -> UnitId {
        crate::lifecycle::insert_unit(
            game,
            Unit {
                owner,
                kind: "warrior".into(),
                plot,
                hp: 100,
                movement: MovementPoints::from_whole(2),
                movement_start: Some(MovementPoints::from_whole(2)),
                attacks_remaining: 1,
                ..Default::default()
            },
        )
    }

    fn home(
        game: &mut Game,
        center: PlotId,
        territory: impl IntoIterator<Item = PlotId>,
    ) -> CityId {
        let territory: std::collections::BTreeSet<_> = territory.into_iter().collect();
        for &plot in &territory {
            game.board.get_mut(plot).unwrap().owner = Some(FREE_CITIES);
            let player = game.players.get_mut(FREE_CITIES).unwrap();
            player.known_plots.get_mut(&plot).unwrap().owner = Some(FREE_CITIES);
        }
        let id = game.cities.insert(City {
            owner: FREE_CITIES,
            plot: center,
            territory,
            ..Default::default()
        });
        game.board.get_mut(center).unwrap().city = Some(id);
        game.players.get_mut(FREE_CITIES).unwrap().cities.push(id);
        id
    }

    fn explore(rules: &Ruleset, game: &Game, id: UnitId) -> Vec<(u32, u64, u32, u64)> {
        let facts = Facts {
            game,
            actor: FREE_CITIES,
            player: game.players.get(FREE_CITIES).unwrap(),
        };
        let mut search =
            RouteSearch::new(rules, facts, false, id, Goal::ReachableLand, true).unwrap();
        reachable(&mut search, id)
            .into_iter()
            .map(|arrival| {
                (
                    arrival.plot.0,
                    arrival.score.0 / 256,
                    arrival.travel.turn,
                    arrival.travel.remaining.quarters(),
                )
            })
            .collect()
    }

    fn operation_plots(rules: &Ruleset, game: &Game, id: UnitId) -> Vec<PlotId> {
        stock_operation_reachable_plots(
            rules,
            Facts {
                game,
                actor: FREE_CITIES,
                player: game.players.get(FREE_CITIES).unwrap(),
            },
            id,
        )
    }

    #[test]
    fn operation_reachability_uses_insertion_order() {
        let (rules, game, mover) = fixture(Board::new(3, 3, false, Plot::default()), PlotId(4));
        assert_eq!(
            &operation_plots(&rules, &game, mover)[..7],
            &[4, 8, 5, 2, 1, 3, 7].map(PlotId)
        );
    }

    #[test]
    fn operation_reachability_projects_two_full_turns_on_revealed_tiles() {
        let (rules, mut game, mover) = fixture(Board::new(6, 1, false, Plot::default()), PlotId(0));
        game.units.get_mut(mover).unwrap().movement = MovementPoints::ONE;
        assert_eq!(
            operation_plots(&rules, &game, mover),
            [0, 1, 2, 3, 4].map(PlotId)
        );

        let player = game.players.get_mut(FREE_CITIES).unwrap();
        player.discovered.remove(&PlotId(3));
        player.known_plots.remove(&PlotId(3));
        player.visible.remove(&PlotId(3));
        assert_eq!(operation_plots(&rules, &game, mover), [0, 1, 2].map(PlotId));
    }

    #[test]
    fn free_city_reachability_uses_full_movement_through_friendly_stacks() {
        let (rules, mut game, mover) = fixture(Board::new(6, 1, false, Plot::default()), PlotId(0));
        add_warrior(&mut game, FREE_CITIES, PlotId(1));
        game.units.get_mut(mover).unwrap().movement = MovementPoints::ONE;
        assert_eq!(
            explore(&rules, &game, mover),
            [
                (0, 0, 1, 8),
                (1, 1003, 1, 4),
                (2, 2013, 1, 0),
                (3, 3016, 2, 4),
                (4, 4026, 2, 0),
            ]
        );
        let city = home(&mut game, PlotId(0), (0..=4).map(PlotId));
        assert_eq!(explore(&rules, &game, mover)[2], (2, 2010, 1, 0));
        assert_eq!(
            stock_free_city_wander_destinations(&rules, &game, FREE_CITIES, mover, city),
            [PlotId(2)]
        );
    }

    #[test]
    fn free_city_reachability_charges_full_overspend_on_a_hill() {
        let (rules, mut game, mover) = fixture(Board::new(5, 1, false, Plot::default()), PlotId(0));
        game.board.get_mut(PlotId(2)).unwrap().hills = true;
        assert_eq!(
            explore(&rules, &game, mover),
            [(0, 0, 1, 8), (1, 1003, 1, 4), (2, 3013, 2, 0)]
        );
        let player = game.players.get_mut(FREE_CITIES).unwrap();
        player.discovered.remove(&PlotId(2));
        player.known_plots.remove(&PlotId(2));
        player.visible.remove(&PlotId(2));
        assert_eq!(
            explore(&rules, &game, mover),
            [(0, 0, 1, 8), (1, 1003, 1, 4), (2, 3010, 2, 0)]
        );
    }

    #[test]
    fn free_city_reachability_records_hidden_frontier_without_growing_through_it() {
        let (rules, mut game, mover) = fixture(Board::new(5, 1, false, Plot::default()), PlotId(0));
        let player = game.players.get_mut(FREE_CITIES).unwrap();
        player.discovered.remove(&PlotId(1));
        player.known_plots.remove(&PlotId(1));
        player.visible.remove(&PlotId(1));
        assert_eq!(
            explore(&rules, &game, mover),
            [(0, 0, 1, 8), (1, 1003, 1, 4)]
        );
    }

    #[test]
    fn free_city_wander_filters_enemy_placement_after_recording_its_zoc() {
        let (rules, mut game, mover) = fixture(Board::new(5, 1, false, Plot::default()), PlotId(0));
        add_warrior(&mut game, RIVAL, PlotId(2));
        let city = home(&mut game, PlotId(0), (0..=4).map(PlotId));
        assert_eq!(
            explore(&rules, &game, mover),
            [(0, 0, 1, 8), (1, 1003, 1, 4), (2, 2010, 1, 0)]
        );
        assert_eq!(
            stock_free_city_wander_destinations(&rules, &game, FREE_CITIES, mover, city),
            [PlotId(1)]
        );
    }

    #[test]
    fn free_city_wander_preserves_native_tie_order_and_filters_by_home_city() {
        let board = Board::new(7, 7, false, Plot::default());
        let center = PlotId(24);
        let geometry = board.geometry();
        let hex = geometry.hex(center).unwrap();
        let by_direction = [0, 1, 2, 3, 4, 5].map(|dir| geometry.id_at(hex.neighbor(dir)).unwrap());
        let (rules, mut game, mover) = fixture(board, center);
        let city = home(
            &mut game,
            center,
            std::iter::once(center).chain(by_direction),
        );
        let expected = [4, 3, 2, 1, 0, 5].map(|dir| by_direction[dir]);
        assert_eq!(
            stock_free_city_wander_destinations(&rules, &game, FREE_CITIES, mover, city),
            expected
        );
        let away = by_direction[3];
        game.cities.get_mut(city).unwrap().territory.remove(&away);
        home(&mut game, away, [away]);
        assert_eq!(
            stock_free_city_wander_destinations(&rules, &game, FREE_CITIES, mover, city),
            expected
                .into_iter()
                .filter(|&plot| plot != away)
                .collect::<Vec<_>>()
        );
    }
}
