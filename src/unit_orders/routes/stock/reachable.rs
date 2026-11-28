use super::{StockOpen, StockPriority, StockScore, Travel, stock_adjacent};
use crate::{
    MovementPoints,
    content::STOCK_RULESET_ID,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, PlayerKind, Plot},
    query::{
        self, Landing,
        movement::{self, observed::Facts},
    },
    rules::{Domain, Ruleset},
    unit_orders::{
        hold_placement,
        routes::{Goal, RouteSearch, route_edges},
    },
};
use std::collections::{BTreeMap, VecDeque, btree_map::Entry};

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

/// Plots with hostile combat in the mover's stock location layer and whether it is visible.
fn hostile_combat_by_plot(
    rules: &Ruleset,
    facts: Facts<'_>,
    mover: UnitId,
) -> BTreeMap<PlotId, bool> {
    let Some(layer) = facts
        .owned_unit(mover)
        .and_then(|unit| rules.stock_unit_location_layer(&unit.kind))
    else {
        return BTreeMap::new();
    };
    let mut combat = BTreeMap::new();
    for (id, unit) in facts.game.units.iter() {
        if unit.hp > 0
            && facts.at_war(unit.owner)
            && rules.stock_unit_location_layer(&unit.kind) == Some(layer)
            && rules.units.get_kind(&unit.kind).is_some_and(|definition| {
                definition.melee > 0 || definition.ranged > 0 || definition.bombard > 0
            })
        {
            let visible = combat.entry(unit.plot).or_insert(false);
            *visible =
                *visible || crate::visibility::unit_visible(rules, facts.game, facts.actor(), id);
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
    let hostile_combat = operation.then(|| hostile_combat_by_plot(rules, facts, id));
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
        if parent.terminal
            || (plot != origin.plot && !parent_revealed)
            || hostile_combat
                .as_ref()
                .and_then(|combat| combat.get(&plot))
                .copied()
                .unwrap_or(false)
        {
            continue;
        }
        search.set_position(super::Position {
            plot,
            embarked: parent.embarked,
        });
        let controlled = plot != origin.plot
            && if operation {
                movement::stock_operation_route_controlled(rules, game, &search.members, plot)
            } else {
                movement::stock_route_controlled(
                    rules,
                    facts,
                    false,
                    &search.members,
                    (plot, None),
                    None,
                )
            };
        let mut surrounding = [PlotId(0); 6];
        let adjacent = stock_adjacent(geometry, plot, &mut surrounding);
        for edge in route_edges(adjacent, &[]) {
            let revealed = facts.player.discovered.contains(&edge.to);
            if operation && !revealed {
                continue;
            }
            if attack_origins && game.board.get(edge.to).is_none_or(query::is_water) {
                continue;
            }
            let Some((position, landing, cost)) = search.quote(edge, true) else {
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
            let hostile = if let Some(combat) = &hostile_combat {
                hostile_district(rules, facts, tile) || combat.contains_key(&child)
            } else {
                landing == Landing::StopOnly
                    || search.occupants[&child]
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
            match labels.entry(child) {
                Entry::Vacant(entry) => {
                    entry.insert(arrival);
                    if operation && !attack_origins {
                        insertion_order.push(child);
                        open.insert_with_ties(arrival.priority(), child, true);
                    } else {
                        open.insert(arrival.priority(), child);
                    }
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
    use crate::model::DistrictKind;
    use crate::{
        hex::Board,
        model::{City, District, Terrain, Unit},
        production::ConstructionStatus,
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

    fn defense_fixture(board: Board, origin: PlotId) -> (Ruleset, Game, UnitId) {
        let (rules, mut game, mover) = fixture(board, origin);
        game.players.get_mut(FREE_CITIES).unwrap().kind = PlayerKind::CityState;
        game.diplomacy.relation_mut(FREE_CITIES, RIVAL).at_war = true;
        (rules, game, mover)
    }

    fn enemy_district(
        game: &mut Game,
        kind: DistrictKind,
        plot: PlotId,
        center: PlotId,
        construction: ConstructionStatus,
        pillaged: bool,
    ) -> CityId {
        let city = crate::lifecycle::insert_city(
            game,
            City {
                owner: RIVAL,
                plot: center,
                hp: 200,
                territory: [center, plot].into_iter().collect(),
                ..Default::default()
            },
        );
        let center_tile = game.board.get_mut(center).unwrap();
        center_tile.city = Some(city);
        center_tile.owner = Some(RIVAL);
        let id = game.insert_district(District {
            city,
            kind,
            plot,
            construction,
            pillaged,
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(id);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(RIVAL);
        tile.district = Some(id);
        game.players
            .get_mut(FREE_CITIES)
            .unwrap()
            .known_plots
            .insert(plot, tile.clone());
        city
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

    #[test]
    fn operation_can_continue_from_empty_hostile_district_on_the_next_turn() {
        let [a, b, c, wall, rival_city] = [0, 1, 2, 3, 4].map(PlotId);
        for (kind, center, construction, pillaged, visible) in [
            (
                DistrictKind::CityCenter,
                b,
                ConstructionStatus::Complete,
                false,
                true,
            ),
            (
                DistrictKind::Encampment,
                rival_city,
                ConstructionStatus::Complete,
                false,
                true,
            ),
            (
                DistrictKind::Encampment,
                rival_city,
                ConstructionStatus::Complete,
                true,
                true,
            ),
            (
                DistrictKind::Encampment,
                rival_city,
                ConstructionStatus::Placed,
                false,
                true,
            ),
            (
                DistrictKind::Encampment,
                rival_city,
                ConstructionStatus::Complete,
                false,
                false,
            ),
        ] {
            let mut board = Board::new(5, 1, false, Plot::default());
            board.get_mut(wall).unwrap().terrain = Terrain::Mountain;
            let (rules, mut game, mover) = defense_fixture(board, a);
            enemy_district(&mut game, kind, b, center, construction, pillaged);
            if !visible {
                let player = game.players.get_mut(FREE_CITIES).unwrap();
                player.visible.remove(&b);
                let remembered = player.known_plots.get_mut(&b).unwrap();
                remembered.owner = None;
                remembered.district = None;
            }
            let arrivals = operation_arrivals(&rules, &game, mover);
            assert_eq!(arrivals[&b].travel.turn, 1);
            assert_eq!(arrivals[&b].travel.remaining, MovementPoints::ZERO);
            assert_eq!(arrivals[&b].score.0 / 256, 2009);
            assert_eq!(arrivals[&c].travel.turn, 2);
        }
    }

    #[test]
    fn operation_spends_movement_on_hidden_hostile_combat_but_stops_at_visible_combat() {
        let [a, b, c] = [0, 1, 2].map(PlotId);
        let (rules, mut game, mover) = defense_fixture(Board::new(3, 1, false, Plot::default()), a);
        add_warrior(&mut game, RIVAL, b);
        let arrivals = operation_arrivals(&rules, &game, mover);
        assert_eq!(arrivals[&b].travel.remaining, MovementPoints::ZERO);
        assert!(!arrivals.contains_key(&c));

        game.players
            .get_mut(FREE_CITIES)
            .unwrap()
            .visible
            .remove(&b);
        let arrivals = operation_arrivals(&rules, &game, mover);
        assert_eq!(arrivals[&b].travel.remaining, MovementPoints::ZERO);
        assert_eq!(arrivals[&c].travel.turn, 2);
    }

    fn coastal_defense_fixture(terrains: &[Terrain]) -> (Ruleset, Game, UnitId) {
        let mut board = Board::new(terrains.len() as u32, 1, false, Plot::default());
        for (tile, &terrain) in board.plots.iter_mut().zip(terrains) {
            tile.terrain = terrain;
        }
        let (rules, mut game, mover) = defense_fixture(board, PlotId(0));
        let player = game.players.get_mut(FREE_CITIES).unwrap();
        player.known_cliff_edges.clear();
        player.technologies.insert("shipbuilding".into());
        (rules, game, mover)
    }

    #[test]
    fn operation_applies_actual_embarkation_to_hostile_coast_placement() {
        let [origin, target] = [0, 1].map(PlotId);
        for (mover_kind, source, mover_embarked, defender_kind, defender_embarked, reachable) in [
            ("warrior", Terrain::Grassland, false, "warrior", true, true),
            ("warrior", Terrain::Grassland, false, "galley", false, true),
            ("warrior", Terrain::Coast, true, "warrior", true, false),
            ("galley", Terrain::Coast, false, "warrior", true, true),
        ] {
            let (rules, mut game, mover) = coastal_defense_fixture(&[source, Terrain::Coast]);
            let moving = game.units.get_mut(mover).unwrap();
            moving.kind = mover_kind.into();
            moving.embarked = mover_embarked;
            let defender = add_warrior(&mut game, RIVAL, target);
            let defending = game.units.get_mut(defender).unwrap();
            defending.kind = defender_kind.into();
            defending.embarked = defender_embarked;
            for visible in [true, false] {
                let arrivals = operation_arrivals(&rules, &game, mover);
                assert_eq!(arrivals.contains_key(&target), reachable);
                if reachable {
                    assert_eq!(arrivals[&target].travel.remaining, MovementPoints::ZERO);
                }
                if visible && source == Terrain::Grassland && defender_embarked {
                    let attack = crate::tactics::combat_assessment::Assessment::actor(
                        &rules,
                        &game,
                        FREE_CITIES,
                        mover,
                    )
                    .unwrap()
                    .attack(
                        crate::engine::AttackMode::Melee,
                        crate::engine::AttackTarget::Plot(target),
                    );
                    assert_eq!(attack.err(), Some("land melee cannot attack onto water"));
                    let facts = Facts {
                        game: &game,
                        actor: FREE_CITIES,
                        player: game.players.get(FREE_CITIES).unwrap(),
                    };
                    for (published, allow_attack) in [(false, false), (false, true), (true, true)] {
                        assert!(
                            crate::unit_orders::plan_move_to_route(
                                &rules,
                                facts,
                                published,
                                mover,
                                target,
                                allow_attack,
                            )
                            .is_none()
                        );
                    }
                }
                game.players
                    .get_mut(FREE_CITIES)
                    .unwrap()
                    .visible
                    .remove(&target);
            }
            if source == Terrain::Grassland {
                game.board.get_mut(origin).unwrap().hills = true;
                game.board.set_cliff(origin, target, true);
                assert!(!operation_plots(&rules, &game, mover).contains(&target));
            }
        }
        let (rules, mut game, mover) =
            coastal_defense_fixture(&[Terrain::Grassland, Terrain::Coast]);
        let defender = add_warrior(&mut game, RIVAL, target);
        game.units.get_mut(defender).unwrap().embarked = true;
        game.players
            .get_mut(FREE_CITIES)
            .unwrap()
            .technologies
            .clear();
        assert!(!operation_plots(&rules, &game, mover).contains(&target));
    }

    #[test]
    fn operation_uses_actual_mover_embarkation_after_projecting_an_embark_edge() {
        let [shore, coast, target] = [0, 1, 2].map(PlotId);
        let (rules, mut game, mover) =
            coastal_defense_fixture(&[Terrain::Grassland, Terrain::Coast, Terrain::Coast]);
        let defender = add_warrior(&mut game, RIVAL, target);
        game.units.get_mut(defender).unwrap().embarked = true;
        let arrivals = operation_arrivals(&rules, &game, mover);
        assert_ne!(arrivals[&coast].embarked, 0);
        assert_eq!(arrivals[&target].travel.turn, 2);

        game.board.get_mut(shore).unwrap().terrain = Terrain::Coast;
        game.board.get_mut(coast).unwrap().terrain = Terrain::Grassland;
        game.units.get_mut(mover).unwrap().embarked = true;
        let arrivals = operation_arrivals(&rules, &game, mover);
        assert_eq!(arrivals[&coast].embarked, 0);
        assert!(!arrivals.contains_key(&target));
    }

    #[test]
    fn operation_checks_dry_hostile_coast_landings_and_city_naval_access() {
        let target = PlotId(1);
        for (kind, embarked) in [("warrior", true), ("galley", false)] {
            let (rules, mut game, mover) =
                coastal_defense_fixture(&[Terrain::Coast, Terrain::Grassland]);
            let unit = game.units.get_mut(mover).unwrap();
            unit.kind = kind.into();
            unit.embarked = embarked;
            add_warrior(&mut game, RIVAL, target);
            game.players
                .get_mut(FREE_CITIES)
                .unwrap()
                .visible
                .remove(&target);
            assert_eq!(
                operation_plots(&rules, &game, mover).contains(&target),
                embarked
            );

            let city = enemy_district(
                &mut game,
                DistrictKind::CityCenter,
                target,
                target,
                ConstructionStatus::Complete,
                false,
            );
            assert!(operation_plots(&rules, &game, mover).contains(&target));

            game.cities.get_mut(city).unwrap().naval_access = Some(false);
            assert_eq!(
                operation_plots(&rules, &game, mover).contains(&target),
                embarked
            );
        }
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
            .insert("early_empire".into());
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
        neutral.kind = "builder".into();
        neutral.embarked = true;
        assert!(!operation_plots(&rules, &game, mover).contains(&target));
        let neutral = game.units.get_mut(defender).unwrap();
        neutral.kind = "galley".into();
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
                    unit.kind = "galley".into();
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

    #[test]
    fn operation_does_not_spend_extra_movement_on_an_enemy_builder() {
        let [a, b, c] = [0, 1, 2].map(PlotId);
        let (rules, mut game, mover) = defense_fixture(Board::new(3, 1, false, Plot::default()), a);
        crate::lifecycle::insert_unit(
            &mut game,
            Unit {
                owner: RIVAL,
                kind: "builder".into(),
                plot: b,
                hp: 100,
                ..Default::default()
            },
        );
        let arrivals = operation_arrivals(&rules, &game, mover);
        assert_eq!(arrivals[&b].travel.remaining, MovementPoints::ONE);
        assert_eq!(arrivals[&c].travel.turn, 1);
    }

    #[test]
    fn operation_stops_at_visible_aircraft_in_the_same_stock_layer() {
        let [a, b, c] = [0, 1, 2].map(PlotId);
        let (rules, mut game, mover) = defense_fixture(Board::new(3, 1, false, Plot::default()), a);
        let city = enemy_district(
            &mut game,
            DistrictKind::CityCenter,
            b,
            b,
            ConstructionStatus::Complete,
            false,
        );
        let aircraft = crate::lifecycle::insert_unit(
            &mut game,
            Unit {
                owner: RIVAL,
                kind: "fighter".into(),
                plot: b,
                hp: 100,
                ..Default::default()
            },
        );
        game.systems.air.pair_aircraft(
            &rules,
            aircraft,
            crate::air::Aircraft {
                base: crate::air::Base::City(city),
                patrol: None,
            },
        );
        let arrivals = operation_arrivals(&rules, &game, mover);
        assert_eq!(arrivals[&b].travel.remaining, MovementPoints::ZERO);
        assert!(!arrivals.contains_key(&c));
    }

    fn controlled_corridor(a: PlotId, b: PlotId, c: PlotId) -> (Board, PlotId) {
        let mut board = Board::new(
            5,
            3,
            false,
            Plot {
                terrain: Terrain::Mountain,
                ..Default::default()
            },
        );
        let source = *board
            .neighbors(b)
            .iter()
            .find(|&&plot| {
                board.distance(a, plot).is_some_and(|distance| distance > 1)
                    && board.distance(c, plot).is_some_and(|distance| distance > 1)
            })
            .unwrap();
        for plot in [a, b, c, source] {
            board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        (board, source)
    }

    #[test]
    fn operation_keeps_movement_on_entering_control_and_only_expands_toward_hostiles() {
        let [a, b, c] = [6, 7, 13].map(PlotId);
        let (board, source) = controlled_corridor(a, b, c);
        let (rules, mut game, mover) = defense_fixture(board, a);
        add_warrior(&mut game, RIVAL, source);
        let arrivals = operation_arrivals(&rules, &game, mover);
        assert_eq!(arrivals[&b].travel.remaining, MovementPoints::ONE);
        assert_eq!(arrivals[&source].travel.remaining, MovementPoints::ZERO);
        assert!(!arrivals.contains_key(&c));

        game.board.get_mut(b).unwrap().hills = true;
        let arrivals = operation_arrivals(&rules, &game, mover);
        assert_eq!(arrivals[&b].travel.remaining, MovementPoints::ZERO);
        assert_eq!(arrivals[&source].travel.turn, 2);
        assert!(!arrivals.contains_key(&c));

        enemy_district(
            &mut game,
            DistrictKind::Encampment,
            c,
            PlotId(14),
            ConstructionStatus::Placed,
            false,
        );
        let arrivals = operation_arrivals(&rules, &game, mover);
        assert_eq!(arrivals[&c].travel.turn, 2);
        assert_eq!(arrivals[&c].travel.remaining, MovementPoints::ZERO);
    }

    #[test]
    fn operation_applies_control_from_an_adjacent_fogged_defensive_district() {
        let [a, b, c, rival_city] = [6, 7, 13, 14].map(PlotId);
        let (board, source) = controlled_corridor(a, b, c);
        let (rules, mut game, mover) = defense_fixture(board, a);
        enemy_district(
            &mut game,
            DistrictKind::Encampment,
            source,
            rival_city,
            ConstructionStatus::Complete,
            false,
        );
        game.players
            .get_mut(FREE_CITIES)
            .unwrap()
            .visible
            .remove(&source);
        let arrivals = operation_arrivals(&rules, &game, mover);
        assert_eq!(arrivals[&b].travel.remaining, MovementPoints::ONE);
        assert_eq!(arrivals[&source].travel.remaining, MovementPoints::ZERO);
        assert!(!arrivals.contains_key(&c));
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
