use super::assign_citizens;
use crate::{
    ids::{CityId, PlayerId, PlotId},
    model::{CitizenFocus, City, Game, Production},
    rules::{ProjectProcess, ResourceClass, Ruleset},
};
use std::collections::BTreeSet;

/// Assignment inputs changed during one action and its semantic effects.
#[derive(Default)]
pub(crate) struct CitizenChanges {
    all: bool,
    cities: BTreeSet<CityId>,
    city_outputs: BTreeSet<CityId>,
    plots: BTreeSet<PlotId>,
    players: BTreeSet<PlayerId>,
    luxuries: bool,
}

impl CitizenChanges {
    /// Unclassified changes require the canonical full pass.
    pub(crate) fn all(&mut self) {
        *self = Self {
            all: true,
            ..Self::default()
        };
    }

    /// A change confined to this city's assignments, such as a focus or lock.
    pub(crate) fn city(&mut self, city: CityId) {
        if !self.all {
            self.cities.insert(city);
        }
    }

    /// Local city conditions, including population and garrison status.
    pub(crate) fn city_outputs(&mut self, city: CityId) {
        if !self.all {
            self.city_outputs.insert(city);
        }
    }

    /// A physical change to a tile, including an improvement or a reservation.
    /// Report previous owners, lost deposits, and removed renewable
    /// installations separately when they change.
    pub(crate) fn plot(&mut self, plot: PlotId) {
        if !self.all {
            self.plots.insert(plot);
        }
    }

    /// Empire-wide and regional inputs such as research, policies and Power.
    /// A changed district or Wonder site also needs its physical plot marked.
    pub(crate) fn player(&mut self, player: PlayerId) {
        if !self.all {
            self.players.insert(player);
        }
    }

    /// Luxury copies can cross borders through leases and City-State access.
    pub(crate) fn luxuries(&mut self) {
        if !self.all {
            self.luxuries = true;
        }
    }

    fn affected_cities(mut self, rules: &Ruleset, game: &Game) -> BTreeSet<CityId> {
        let mut amenity_owners = BTreeSet::new();
        if !self.plots.is_empty() {
            let mut nearby = BTreeSet::new();
            let mut changed_luxuries = false;
            let geometry = game.board.geometry();
            for &plot in &self.plots {
                nearby.insert(plot);
                let mut neighbors = [PlotId(0); 6];
                nearby.extend(geometry.neighbors_into(plot, &mut neighbors));
                if let Some(tile) = game.board.get(plot) {
                    amenity_owners.extend(tile.owner);
                    let resource = tile
                        .resource
                        .as_deref()
                        .and_then(|key| rules.resources.get(key))
                        .map(|resource| resource.class);
                    changed_luxuries |= resource == Some(ResourceClass::Luxury);
                    if resource == Some(ResourceClass::Strategic)
                        || tile.improvement.as_ref().is_some_and(|improvement| {
                            crate::environment::improvement_power(&improvement.kind).is_some()
                        })
                    {
                        self.players.extend(tile.owner);
                    }
                }
            }
            if changed_luxuries {
                self.luxuries();
            }
            // Check only the changed footprint. An unworked or currently
            // unworkable lot can affect rankings, adjacency or city yields.
            self.city_outputs
                .extend(game.cities.iter().filter_map(|(id, city)| {
                    (nearby.contains(&city.plot) || !nearby.is_disjoint(&city.territory))
                        .then_some(id)
                }));
        }

        for &id in &self.city_outputs {
            if let Some(city) = game.cities.get(id) {
                // Local amenities can change where each luxury is allocated.
                amenity_owners.insert(city.owner);
            }
        }
        self.cities.extend(&self.city_outputs);
        for &player in &self.players {
            self.cities.extend(owner_cities(game, player));
        }
        if self.luxuries {
            self.cities.extend(
                game.cities
                    .iter()
                    .filter_map(|(id, city)| uses_food_process(rules, city).then_some(id)),
            );
        } else {
            for owner in amenity_owners.difference(&self.players) {
                self.cities.extend(owner_cities(game, *owner).filter(|id| {
                    game.cities
                        .get(*id)
                        .is_some_and(|city| uses_food_process(rules, city))
                }));
            }
        }

        if !self.city_outputs.is_empty() || !self.plots.is_empty() || !self.players.is_empty() {
            for (_, route) in game.trade_routes.iter() {
                let endpoints = [route.origin, route.destination];
                if self.players.contains(&route.owner)
                    || endpoints.iter().any(|id| {
                        self.city_outputs.contains(id)
                            || game
                                .cities
                                .get(*id)
                                .is_some_and(|city| self.players.contains(&city.owner))
                    })
                    || (!self.plots.is_empty()
                        && route.path.iter().any(|plot| self.plots.contains(plot)))
                {
                    self.cities.extend(endpoints.into_iter().filter(|id| {
                        game.cities
                            .get(*id)
                            .is_some_and(|city| city.focus == CitizenFocus::Balanced)
                    }));
                }
            }
        }
        self.cities
    }
}

fn owner_cities(game: &Game, owner: PlayerId) -> impl Iterator<Item = CityId> + '_ {
    game.players
        .get(owner)
        .into_iter()
        .flat_map(|player| player.cities.iter().copied())
}

fn uses_food_process(rules: &Ruleset, city: &City) -> bool {
    let Some(Production::Project(key)) = &city.production else {
        return false;
    };
    city.focus == CitizenFocus::Balanced
        && rules
            .projects
            .get(key.as_str())
            .is_some_and(|project| project.process == Some(ProjectProcess::Food))
}

pub(crate) fn reconcile_changes(
    rules: &Ruleset,
    game: &mut Game,
    changes: &mut CitizenChanges,
) -> Vec<String> {
    let changes = std::mem::take(changes);
    if changes.all {
        return reconcile(rules, game);
    }
    for id in changes.affected_cities(rules, game) {
        if game.cities.contains(id) {
            assign_citizens(rules, game, id);
        } else {
            game.systems.city_economy.cities.remove(&id);
        }
    }
    Vec::new()
}

/// Rebuild every citizen assignment and discard orphaned city economy state.
pub fn reconcile(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let live: BTreeSet<_> = game.cities.ids().collect();
    game.systems
        .city_economy
        .cities
        .retain(|id, _| live.contains(id));
    for id in live {
        assign_citizens(rules, game, id);
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::Board,
        ids::UnitId,
        model::{District, Feature, Improvement, Plot, Terrain, Unit},
        rules::{ImprovementAdjacencyEffect, ImprovementAdjacencySource},
        setup::{GameConfig, new_game},
        trade::TradeRoute,
        yields::Yields,
    };

    fn add_city(game: &mut Game, owner: PlayerId, center: PlotId, plots: &[PlotId]) -> CityId {
        let id = game.cities.insert(City {
            owner,
            plot: center,
            territory: [center].into_iter().chain(plots.iter().copied()).collect(),
            population: 1,
            loyalty: 100,
            ..City::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(id);
        game.board.get_mut(center).unwrap().city = Some(id);
        for plot in [center].into_iter().chain(plots.iter().copied()) {
            game.board.get_mut(plot).unwrap().owner = Some(owner);
        }
        id
    }

    fn fixture(rules: &Ruleset) -> Game {
        let mut game = new_game(
            rules,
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
        game.board = Board::new(
            12,
            1,
            true,
            Plot {
                terrain: Terrain::Grassland,
                ..Plot::default()
            },
        );
        game.systems.geography = Default::default();
        for (owner, civilization, leader) in [
            (PlayerId(0), "rome", "trajan"),
            (PlayerId(1), "greece", "pericles"),
        ] {
            let player = game.players.get_mut(owner).unwrap();
            player.civilization = civilization.into();
            player.leader = leader.into();
        }
        game
    }

    fn assert_matches_full(rules: &Ruleset, game: &mut Game, changes: &mut CitizenChanges) {
        let mut full = game.clone();
        reconcile(rules, &mut full);
        reconcile_changes(rules, game, changes);
        assert_eq!(
            serde_json::to_value(&*game).unwrap(),
            serde_json::to_value(&full).unwrap(),
        );
    }

    #[test]
    fn physical_change_can_promote_unworked_foreign_neighbor_across_wrap() {
        let mut rules = Ruleset::stock();
        rules
            .improvements
            .get_mut("farm")
            .unwrap()
            .adjacency_effects = vec![ImprovementAdjacencyEffect {
            source: ImprovementAdjacencySource::Feature(Feature::Woods),
            yields: Yields {
                food: 500,
                ..Yields::ZERO
            },
            tourism: 0,
        }];
        let mut game = fixture(&rules);
        let candidate = PlotId(11);
        let source = PlotId(0);
        let old_best = PlotId(9);
        let city = add_city(&mut game, PlayerId(0), PlotId(10), &[old_best, candidate]);
        add_city(&mut game, PlayerId(1), PlotId(1), &[source]);
        game.cities.get_mut(city).unwrap().focus = CitizenFocus::Food;
        game.board.get_mut(candidate).unwrap().improvement = Some(Improvement {
            kind: "farm".into(),
            pillaged: false,
        });
        game.board.get_mut(old_best).unwrap().feature = Some(Feature::Oasis);
        reconcile(&rules, &mut game);
        assert_eq!(
            game.cities.get(city).unwrap().worked_plots,
            [old_best].into()
        );

        game.board.get_mut(source).unwrap().feature = Some(Feature::Woods);
        let mut changes = CitizenChanges::default();
        changes.plot(source);
        assert_matches_full(&rules, &mut game, &mut changes);
        assert_eq!(
            game.cities.get(city).unwrap().worked_plots,
            [candidate].into()
        );

        game.systems
            .city_economy
            .cities
            .entry(city)
            .or_default()
            .locked_tiles
            .insert(candidate);
        game.board.get_mut(candidate).unwrap().feature = Some(Feature::Ice);
        changes.plot(candidate);
        assert_matches_full(&rules, &mut game, &mut changes);
        assert!(
            game.systems.city_economy.cities[&city]
                .locked_tiles
                .is_empty()
        );
        assert_eq!(
            game.cities.get(city).unwrap().worked_plots,
            [old_best].into()
        );
    }

    #[test]
    fn scope_includes_regional_owner_and_foreign_food_dependencies() {
        let rules = Ruleset::stock();
        let mut game = fixture(&rules);
        let source = add_city(&mut game, PlayerId(0), PlotId(0), &[]);
        let regional = add_city(&mut game, PlayerId(0), PlotId(6), &[]);
        let foreign_route = add_city(&mut game, PlayerId(1), PlotId(3), &[]);
        let foreign_process = add_city(&mut game, PlayerId(1), PlotId(9), &[]);
        for city in [regional, foreign_process] {
            let city = game.cities.get_mut(city).unwrap();
            city.focus = CitizenFocus::Balanced;
            city.production = Some(Production::Project("lijia_food".into()));
        }
        game.cities.get_mut(foreign_route).unwrap().focus = CitizenFocus::Balanced;
        game.trade_routes.insert(TradeRoute {
            owner: PlayerId(1),
            origin: foreign_route,
            destination: source,
            trader: UnitId(0),
            path: vec![PlotId(3), PlotId(2), PlotId(1), PlotId(0)],
            path_domains: Vec::new(),
            path_index: 0,
            returning: false,
            elapsed_turns: 0,
        });

        let mut changes = CitizenChanges::default();
        changes.city(source);
        assert_eq!(changes.affected_cities(&rules, &game), [source].into());
        let mut changes = CitizenChanges::default();
        changes.city_outputs(source);
        assert_eq!(
            changes.affected_cities(&rules, &game),
            [source, regional, foreign_route].into()
        );
        let mut changes = CitizenChanges::default();
        changes.player(PlayerId(0));
        assert_eq!(
            changes.affected_cities(&rules, &game),
            [source, regional, foreign_route].into()
        );
        let mut changes = CitizenChanges::default();
        changes.luxuries();
        assert_eq!(
            changes.affected_cities(&rules, &game),
            [regional, foreign_process].into()
        );
    }

    #[test]
    fn operating_district_can_change_foreign_trade_origins_food_assignment() {
        let mut rules = Ruleset::stock();
        rules
            .improvements
            .get_mut("mine")
            .unwrap()
            .yields
            .production = 500;
        let mut game = fixture(&rules);
        let destination_plot = PlotId(3);
        let destination = add_city(&mut game, PlayerId(0), destination_plot, &[PlotId(4)]);
        let origin_plot = PlotId(9);
        let food_tile = PlotId(8);
        let plains_mine = PlotId(10);
        let desert_mine = PlotId(11);
        let origin = add_city(
            &mut game,
            PlayerId(1),
            origin_plot,
            &[food_tile, plains_mine, desert_mine],
        );
        game.cities.get_mut(origin).unwrap().population = 2;
        for (plot, terrain) in [
            (plains_mine, Terrain::Plains),
            (desert_mine, Terrain::Desert),
        ] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.terrain = terrain;
            tile.hills = true;
            tile.improvement = Some(Improvement {
                kind: "mine".into(),
                pillaged: false,
            });
        }
        let trader = game.units.insert(Unit {
            owner: PlayerId(1),
            plot: origin_plot,
            kind: "trader".into(),
            hp: 100,
            ..Unit::default()
        });
        game.trade_routes.insert(TradeRoute {
            owner: PlayerId(1),
            origin,
            destination,
            trader,
            path: vec![
                origin_plot,
                PlotId(8),
                PlotId(7),
                PlotId(6),
                PlotId(5),
                PlotId(4),
                destination_plot,
            ],
            path_domains: Vec::new(),
            path_index: 0,
            returning: false,
            elapsed_turns: 0,
        });
        reconcile(&rules, &mut game);
        assert_eq!(
            game.cities.get(origin).unwrap().worked_plots,
            [food_tile, plains_mine].into()
        );

        let plot = PlotId(4);
        let district = game.districts.insert(District {
            city: destination,
            kind: "entertainment_complex".into(),
            plot,
            ..District::default()
        });
        game.cities
            .get_mut(destination)
            .unwrap()
            .districts
            .push(district);
        game.board.get_mut(plot).unwrap().district = Some(district);
        let mut changes = CitizenChanges::default();
        changes.plot(plot);
        changes.player(PlayerId(0));
        assert_matches_full(&rules, &mut game, &mut changes);
        assert_eq!(
            game.cities.get(origin).unwrap().worked_plots,
            [plains_mine, desert_mine].into()
        );
    }

    #[test]
    fn full_fallback_removes_orphaned_city_state() {
        let rules = Ruleset::stock();
        let mut game = fixture(&rules);
        game.systems
            .city_economy
            .cities
            .insert(CityId(5), Default::default());
        let mut changes = CitizenChanges::default();
        changes.all();
        assert_matches_full(&rules, &mut game, &mut changes);
        assert!(game.systems.city_economy.cities.is_empty());
    }
}
