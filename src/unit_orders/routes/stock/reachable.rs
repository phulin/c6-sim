use super::{StockOpen, StockPriority, StockScore, Travel};
#[cfg(test)]
use crate::model::UnitKind;
#[cfg(test)]
use crate::research::{membership::CivicId, membership::TechnologyId};
use crate::{
    MovementPoints,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, PlayerKind, Plot},
    query::{
        self, Landing,
        movement::{self, observed::Facts},
    },
    rules::{Domain, Ruleset, StockUnitLocationLayer},
    unit_orders::{
        hold_placement,
        routes::{Candidate, Goal, PlotCache, RouteSearch, route_edges},
    },
};
#[cfg(test)]
use std::collections::BTreeMap;
use std::collections::VecDeque;

pub(super) const REACHABLE_TURNS: u32 = 2;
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
    if player.kind != PlayerKind::FreeCities {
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
        let occupants = search.occupants(plot);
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
    stock_operation_reachable_arrivals(rules, facts, id)
        .map(|arrival| arrival.plot)
        .collect()
}

/// The final travel label for each plot in the stock operation cache, in insertion order.
pub(crate) fn stock_operation_reachable_arrivals(
    rules: &Ruleset,
    facts: Facts<'_>,
    id: UnitId,
) -> impl Iterator<Item = StockOperationArrival> {
    let search = RouteSearch::new(rules, facts, false, id, Goal::OperationReachability, true);
    search
        .map_or_else(Vec::new, |mut search| reachable(&mut search, id))
        .into_iter()
        .map(|arrival| StockOperationArrival {
            plot: arrival.plot,
            turn: arrival.travel.turn,
            remaining: arrival.travel.remaining,
        })
}

pub(crate) struct StockOperationArrival {
    pub(crate) plot: PlotId,
    pub(crate) turn: u32,
    pub(crate) remaining: MovementPoints,
}

#[derive(Clone, Copy)]
pub(super) struct Arrival {
    pub(super) plot: PlotId,
    embarked: u8,
    pub(super) travel: Travel,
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

/// Whether any hostile combat in the mover's stock location layer is visible.
/// An empty result means there is no such unit at this plot.
fn hostile_combat_at(
    rules: &Ruleset,
    facts: Facts<'_>,
    layer: StockUnitLocationLayer,
    plot: PlotId,
) -> Option<bool> {
    let mut combat = None;
    for (id, unit) in facts.game.units.units_at(plot) {
        if unit.hp > 0
            && facts.at_war(unit.owner)
            && rules.stock_unit_location_layer(unit.kind) == Some(layer)
            && rules.units.get(unit.kind).is_some_and(|definition| {
                definition.melee > 0 || definition.ranged > 0 || definition.bombard > 0
            })
        {
            if crate::visibility::unit_visible(rules, facts.game, facts.actor(), id) {
                return Some(true);
            }
            combat = Some(false);
        }
    }
    combat
}

fn hostile_district(rules: &Ruleset, facts: Facts<'_>, tile: &Plot) -> bool {
    // City Center and Encampment have positive definition HitPoints. The
    // operation also pays for an Encampment that is pillaged or under construction.
    tile.owner.is_some_and(|owner| facts.at_war(owner))
        && (tile.city.is_some()
            || movement::defensible_district_on_tile(rules, facts.game, tile).is_some())
}

fn reachable(search: &mut RouteSearch<'_, '_>, id: UnitId) -> Vec<Arrival> {
    traverse(search, id, None)
}

/// Attack origins sample the actual start and every valid land step before
/// the search decides whether that step improves the child's movement label.
pub(super) fn visit_attack_steps(
    search: &mut RouteSearch<'_, '_>,
    id: UnitId,
    mut sample: impl FnMut(Option<PlotId>, Arrival),
) {
    traverse(search, id, Some(&mut sample));
}

type AttackSample<'a> = dyn FnMut(Option<PlotId>, Arrival) + 'a;

fn traverse(
    search: &mut RouteSearch<'_, '_>,
    id: UnitId,
    mut sample: Option<&mut AttackSample<'_>>,
) -> Vec<Arrival> {
    let operation = matches!(search.goal, Goal::OperationReachability);
    let attack_origins = sample.is_some();
    let facts = search.facts;
    let rules = search.rules;
    let game = facts.game;
    let origin = search.origin;
    let geometry = game.board.geometry();
    let land_formation = search
        .member_facts
        .iter()
        .all(|member| member.domain() == Domain::Land);
    if (!operation || attack_origins)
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
    let mut results = Vec::new();
    let mut insertion_order = Vec::new();
    if let Some(sample) = &mut sample {
        sample(None, start);
    } else if operation {
        insertion_order.push(origin.plot);
    } else {
        results.reserve(capacity);
    }
    // Operation reachability uses live combat for arrival cost and visible
    // combat for stopping expansion. Free City Wander uses disclosed landings.
    let location_layer = facts
        .owned_unit(id)
        .and_then(|unit| rules.stock_unit_location_layer(unit.kind));
    let mut hostile_combat_by_plot = PlotCache::new(game.board.plots.len());
    let mut hostile_combat = |plot| {
        *hostile_combat_by_plot.get_or_insert_with(plot, || {
            location_layer.and_then(|layer| hostile_combat_at(rules, facts, layer, plot))
        })
    };
    let mut labels = PlotCache::new(game.board.plots.len());
    labels.insert(start.plot, start);
    let mut open = StockOpen(VecDeque::from([(start.priority(), start.plot)]));
    while let Some((_, plot)) = open.pop() {
        let parent = labels[plot];
        if !operation {
            // Positive edge scores settle the plot's label before it is popped.
            results.push(parent);
            if results.len() == capacity {
                break;
            }
        }
        let parent_revealed = facts.player.discovered.contains(&plot);
        if parent.terminal
            || (plot != origin.plot && !parent_revealed)
            || (operation && hostile_combat(plot) == Some(true))
        {
            continue;
        }
        search.set_position(super::Position {
            plot,
            embarked: parent.embarked,
        });
        let controlled = plot != origin.plot
            && if operation {
                search.controller().is_some_and(|control| {
                    control.operation(rules, game, &search.members, plot, parent.embarked)
                })
            } else {
                search.controlled((plot, None), parent.embarked)
            };
        let mut surrounding = [crate::hex::MovementNeighbor::EMPTY; 6];
        let adjacent = geometry.movement_neighbors_into::<true>(plot, &mut surrounding);
        for edge in route_edges(adjacent, &[]) {
            let revealed = facts.player.discovered.contains(&edge.to);
            if operation && !revealed {
                continue;
            }
            if attack_origins && game.board.get(edge.to).is_none_or(query::is_water) {
                continue;
            }
            let Some(Candidate {
                position,
                landing,
                cost,
                ..
            }) = search.quote(edge, true, None)
            else {
                continue;
            };
            if attack_origins && position.embarked != 0 {
                continue;
            }
            let child = position.plot;
            let tile = game
                .board
                .get(child)
                .expect("reachable child is on the board");
            let hostile = if operation {
                hostile_district(rules, facts, tile) || hostile_combat(child).is_some()
            } else {
                landing == Landing::StopOnly
                    || search
                        .occupants(child)
                        .iter()
                        .any(|unit| facts.at_war(unit.owner))
            };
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
            let (mut travel, mut charged) = parent.travel.step(
                price,
                parent.travel.remaining.is_empty().then_some(full),
                None,
                false,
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
                terminal: !operation && hostile,
            };
            if let Some(sample) = &mut sample {
                sample(Some(plot), arrival);
            }
            if let Some(previous) = labels.get_mut(child) {
                if arrival.score < previous.score {
                    let previous_total = previous.score;
                    *previous = arrival;
                    open.decrease(previous_total, arrival.priority(), child);
                }
            } else {
                labels.insert(child, arrival);
                if operation && !attack_origins {
                    insertion_order.push(child);
                    open.insert_with_ties(arrival.priority(), child, true);
                } else {
                    open.insert(arrival.priority(), child);
                }
            }
        }
    }
    if operation {
        insertion_order
            .into_iter()
            .map(|plot| labels[plot])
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
        model::{Terrain, Unit},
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
        game.districts = Default::default();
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
                kind: UnitKind::Warrior,
                plot,
                hp: 100,
                movement: MovementPoints::from_whole(2),
                movement_start: Some(MovementPoints::from_whole(2)),
                attacks_remaining: 1,
                ..Default::default()
            },
        )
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

    fn defense_fixture(board: Board, origin: PlotId) -> (Ruleset, Game, UnitId) {
        let (rules, mut game, mover) = fixture(board, origin);
        game.players.get_mut(FREE_CITIES).unwrap().kind = PlayerKind::CityState;
        game.diplomacy.relation_mut(FREE_CITIES, RIVAL).at_war = true;
        (rules, game, mover)
    }

    fn operation_arrivals(rules: &Ruleset, game: &Game, id: UnitId) -> BTreeMap<PlotId, Arrival> {
        let facts = Facts {
            game,
            actor: FREE_CITIES,
            player: game.players.get(FREE_CITIES).unwrap(),
        };
        let mut search =
            RouteSearch::new(rules, facts, false, id, Goal::OperationReachability, true).unwrap();
        reachable(&mut search, id)
            .into_iter()
            .map(|arrival| (arrival.plot, arrival))
            .collect()
    }

    fn coastal_defense_fixture(terrains: &[Terrain]) -> (Ruleset, Game, UnitId) {
        let mut board = Board::new(terrains.len() as u32, 1, false, Plot::default());
        for (tile, &terrain) in board.plots.iter_mut().zip(terrains) {
            tile.terrain = terrain;
        }
        let (rules, mut game, mover) = defense_fixture(board, PlotId(0));
        let player = game.players.get_mut(FREE_CITIES).unwrap();
        player.known_cliff_edges.clear();
        player.technologies.insert(TechnologyId::Shipbuilding);
        (rules, game, mover)
    }

    #[test]
    fn operation_checks_live_open_borders_and_neutral_units_in_fog() {
        let target = PlotId(1);
        let (rules, mut game, mover) = coastal_defense_fixture(&[Terrain::Coast, Terrain::Coast]);
        game.units.get_mut(mover).unwrap().embarked = true;
        game.diplomacy.relation_mut(FREE_CITIES, RIVAL).at_war = false;
        game.players
            .get_mut(RIVAL)
            .unwrap()
            .civics
            .insert(CivicId::EarlyEmpire);
        game.players
            .get_mut(FREE_CITIES)
            .unwrap()
            .visible
            .remove(&target);
        game.board.get_mut(target).unwrap().owner = Some(RIVAL);
        assert!(!operation_plots(&rules, &game, mover).contains(&target));

        game.systems
            .diplomacy
            .treaties
            .push(crate::diplomacy::Treaty {
                agreement: 0,
                from: RIVAL,
                to: FREE_CITIES,
                until: game.turn + 15,
                terms: crate::diplomacy::Terms {
                    open_borders: true,
                    ..Default::default()
                },
            });
        assert!(operation_plots(&rules, &game, mover).contains(&target));

        let defender = add_warrior(&mut game, RIVAL, target);
        let neutral = game.units.get_mut(defender).unwrap();
        neutral.kind = UnitKind::Builder.into();
        neutral.embarked = true;
        assert!(!operation_plots(&rules, &game, mover).contains(&target));
        let neutral = game.units.get_mut(defender).unwrap();
        neutral.kind = UnitKind::Galley.into();
        neutral.embarked = false;
        let arrivals = operation_arrivals(&rules, &game, mover);
        assert!(arrivals[&target].travel.remaining > MovementPoints::ZERO);
    }

    #[test]
    fn operation_selects_strongest_foreign_occupant_and_breaks_ties_by_entry_order() {
        let target = PlotId(1);
        for embarked_first in [true, false] {
            let (rules, mut game, mover) =
                coastal_defense_fixture(&[Terrain::Coast, Terrain::Coast]);
            game.units.get_mut(mover).unwrap().embarked = true;
            game.diplomacy.relation_mut(FREE_CITIES, RIVAL).at_war = false;
            for embarked in [embarked_first, !embarked_first] {
                let id = add_warrior(&mut game, RIVAL, target);
                let unit = game.units.get_mut(id).unwrap();
                unit.embarked = embarked;
                if !embarked {
                    unit.kind = UnitKind::Galley.into();
                }
            }
            assert!(operation_plots(&rules, &game, mover).contains(&target));
            game.players.get_mut(RIVAL).unwrap().era = crate::model::Era::Renaissance;
            assert_eq!(
                operation_plots(&rules, &game, mover).contains(&target),
                !embarked_first
            );
        }
    }
}
