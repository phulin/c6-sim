use crate::{
    content::STOCK_RULESET_ID,
    ids::{CityId, PlayerId},
    model::{City, Game, PlayerKind},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const ROUTE_TESTS_WITH_PRIOR_SUCCESS: usize = 2;

/// Successful AI Trade connections used by City Assault target selection.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CityStateTradeConnections(BTreeMap<CityId, OriginConnections>);

#[derive(Clone, Debug, Serialize, Deserialize)]
struct OriginConnections {
    owner: PlayerId,
    /// Old destination registrations still count towards the stock test budget.
    has_succeeded: bool,
    targets: BTreeSet<CityId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    failures: BTreeSet<CityId>,
}

impl CityStateTradeConnections {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn forget_city(&mut self, city: CityId) {
        self.0.remove(&city);
        for connections in self.0.values_mut() {
            connections.targets.remove(&city);
            connections.failures.remove(&city);
        }
    }
}

fn live_center(game: &Game, id: CityId) -> Option<&City> {
    let city = game.cities.get(id)?;
    (game.board.get(city.plot)?.city == Some(id) && game.players.get(city.owner)?.alive)
        .then_some(city)
}

fn is_live_origin(game: &Game, origin: CityId, owner: PlayerId) -> bool {
    live_center(game, origin).is_some_and(|city| city.owner == owner)
        && game
            .players
            .get(owner)
            .is_some_and(|player| player.kind == PlayerKind::CityState)
}

fn is_live_foreign_center(game: &Game, origin_owner: PlayerId, target: CityId) -> bool {
    live_center(game, target).is_some_and(|city| city.owner != origin_owner)
}

pub(crate) fn has_connection(game: &Game, origin: CityId, target: CityId) -> bool {
    game.systems
        .npc
        .city_state_trade_connections
        .0
        .get(&origin)
        .is_some_and(|connections| {
            connections.targets.contains(&target)
                && is_live_origin(game, origin, connections.owner)
                && is_live_foreign_center(game, connections.owner, target)
        })
}

/// Publish after Military's off-turn evaluation, using City Knowledge insertion order.
pub(crate) fn refresh(rules: &Ruleset, game: &mut Game, actor: PlayerId, known_cities: &[CityId]) {
    if rules.id != STOCK_RULESET_ID {
        return;
    }
    let Some(player) = game
        .players
        .get(actor)
        .filter(|player| player.alive && player.kind == PlayerKind::CityState)
    else {
        return;
    };
    let mut cache = std::mem::take(&mut game.systems.npc.city_state_trade_connections.0);
    cache.retain(|&origin, connections| {
        if !is_live_origin(game, origin, connections.owner) {
            return false;
        }
        connections
            .targets
            .retain(|&target| is_live_foreign_center(game, connections.owner, target));
        connections
            .failures
            .retain(|&target| is_live_foreign_center(game, connections.owner, target));
        true
    });

    // AI Targets refreshes the city registration on revealed plots even under fog.
    let candidates: Vec<_> = known_cities
        .iter()
        .copied()
        .filter(|&id| {
            live_center(game, id)
                .is_some_and(|city| city.owner != actor && player.discovered.contains(&city.plot))
        })
        .collect();

    for &origin in &player.cities {
        if !is_live_origin(game, origin, actor) {
            continue;
        }
        let connections = cache.entry(origin).or_insert_with(|| OriginConnections {
            owner: actor,
            has_succeeded: false,
            targets: BTreeSet::new(),
            failures: BTreeSet::new(),
        });
        let started_with_success = connections.has_succeeded;
        let mut attempts = 0;
        for &target in &candidates {
            if started_with_success && attempts == ROUTE_TESTS_WITH_PRIOR_SUCCESS {
                break;
            }
            if connections.targets.contains(&target) || connections.failures.contains(&target) {
                continue;
            }
            attempts += 1;
            if crate::trade::city_state_has_path(rules, game, actor, origin, target) {
                connections.has_succeeded = true;
                connections.targets.insert(target);
            } else if started_with_success {
                connections.failures.insert(target);
            }
        }
        if attempts == 0 {
            connections.failures.clear();
        }
    }
    cache.retain(|_, connections| connections.has_succeeded);

    game.systems.npc.city_state_trade_connections.0 = cache;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DistrictKind;
    use crate::{
        hex::Board,
        ids::PlotId,
        model::{District, Player, Plot, Terrain},
        setup::{GameConfig, new_game},
    };

    const MAJOR: PlayerId = PlayerId(0);
    const OTHER_MAJOR: PlayerId = PlayerId(1);

    struct Fixture {
        rules: Ruleset,
        game: Game,
        actor: PlayerId,
        origin: CityId,
        known_cities: Vec<CityId>,
    }

    impl Fixture {
        fn new(width: u32) -> Self {
            let rules = Ruleset::stock();
            let mut game = new_game(
                &rules,
                GameConfig {
                    major_players: 2,
                    city_states: 0,
                    barbarians: false,
                    tribal_villages: false,
                    ..GameConfig::default()
                },
            )
            .unwrap();
            game.board = Board::new(width, 1, false, Plot::default());
            let actor = game.players.insert(Player {
                kind: PlayerKind::CityState,
                alive: true,
                met: [MAJOR, OTHER_MAJOR].into(),
                ..Player::default()
            });
            let origin = place_city(&mut game, actor, PlotId(0));
            Self {
                rules,
                game,
                actor,
                origin,
                known_cities: Vec::new(),
            }
        }

        fn city(&mut self, owner: PlayerId, x: u32) -> CityId {
            place_city(&mut self.game, owner, PlotId(x))
        }

        fn remember_city(&mut self, city: CityId) {
            let plot = self.game.cities.get(city).unwrap().plot;
            let tile = self.game.board.get(plot).unwrap().clone();
            self.game
                .players
                .get_mut(self.actor)
                .unwrap()
                .known_plots
                .insert(plot, tile);
            if !self.known_cities.contains(&city) {
                self.known_cities.push(city);
            }
        }

        fn reveal(&mut self, city: CityId) {
            let plot = self.game.cities.get(city).unwrap().plot;
            self.game
                .players
                .get_mut(self.actor)
                .unwrap()
                .discovered
                .insert(plot);
            self.remember_city(city);
        }

        fn war(&mut self, enemy: PlayerId, at_war: bool) {
            self.game.diplomacy.relation_mut(self.actor, enemy).at_war = at_war;
        }

        fn refresh(&mut self) {
            refresh(&self.rules, &mut self.game, self.actor, &self.known_cities);
        }

        fn connected(&self, city: CityId) -> bool {
            has_connection(&self.game, self.origin, city)
        }
    }

    fn place_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            hp: 200,
            ..City::default()
        });
        let district = game.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        game.players.get_mut(owner).unwrap().cities.push(city);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.city = Some(city);
        tile.district = Some(district);
        city
    }

    #[test]
    fn revealed_center_can_connect_through_unexplored_land_and_stays_cached_at_war() {
        let mut f = Fixture::new(24);
        let target = f.city(MAJOR, 3);
        let other_origin = f.city(f.actor, 23);
        f.remember_city(target);
        f.refresh();
        assert!(!f.connected(target));

        f.reveal(target);
        assert!(!f.connected(target));
        assert!(
            crate::trade::find_itinerary(&f.rules, &f.game, f.actor, f.origin, target).is_none()
        );
        f.refresh();
        assert!(f.connected(target));
        assert!(!has_connection(&f.game, other_origin, target));

        f.war(MAJOR, true);
        f.game.board.get_mut(PlotId(1)).unwrap().terrain = Terrain::Mountain;
        f.refresh();
        assert!(f.connected(target));
        let saved = serde_json::to_string(&f.game).unwrap();
        f.game = serde_json::from_str(&saved).unwrap();
        assert!(f.connected(target));
    }

    #[test]
    fn fresh_routes_cannot_enter_an_enemy_city_center_or_cross_it_to_a_neutral_destination() {
        let mut f = Fixture::new(6);
        let enemy = f.city(MAJOR, 2);
        let neutral = f.city(OTHER_MAJOR, 5);
        f.war(MAJOR, true);
        f.reveal(enemy);
        f.reveal(neutral);
        f.refresh();
        assert!(!f.connected(enemy));
        assert!(!f.connected(neutral));

        f.war(MAJOR, false);
        f.refresh();
        assert!(f.connected(enemy));
        assert!(f.connected(neutral));
    }

    #[test]
    fn fresh_connections_require_a_path_and_obey_trade_range() {
        let mut f = Fixture::new(17);
        let in_range = f.city(MAJOR, 15);
        let out_of_range = f.city(OTHER_MAJOR, 16);
        f.reveal(in_range);
        f.reveal(out_of_range);
        f.game.board.get_mut(PlotId(1)).unwrap().terrain = Terrain::Mountain;
        f.refresh();
        assert!(!f.connected(in_range));
        assert!(!f.connected(out_of_range));

        f.game.board.get_mut(PlotId(1)).unwrap().terrain = Terrain::Grassland;
        f.refresh();
        assert!(f.connected(in_range));
        assert!(!f.connected(out_of_range));
    }

    #[test]
    fn city_state_search_uses_an_unseen_harbor_and_ignores_cliffs_after_embarkation_unlocks() {
        let mut f = Fixture::new(8);
        let target = f.city(MAJOR, 7);
        f.reveal(target);
        for x in 1..=4 {
            f.game.board.get_mut(PlotId(x)).unwrap().terrain = Terrain::Coast;
        }
        let plot = PlotId(4);
        let harbor = f.game.districts.insert(District {
            city: target,
            kind: DistrictKind::Harbor,
            plot,
            ..District::default()
        });
        f.game.board.get_mut(plot).unwrap().district = Some(harbor);
        f.game.board.get_mut(PlotId(0)).unwrap().hills = true;
        assert!(f.game.board.set_cliff(PlotId(0), PlotId(1), true));
        f.game
            .players
            .get_mut(f.actor)
            .unwrap()
            .known_cliff_edges
            .insert((PlotId(0), PlotId(1)), true);
        f.refresh();
        assert!(!f.connected(target));

        f.game
            .players
            .get_mut(f.actor)
            .unwrap()
            .technologies
            .insert("celestial_navigation".into());
        f.refresh();
        assert!(f.connected(target));
    }

    #[test]
    fn stale_targets_and_transferred_origins_do_not_supply_connections() {
        let mut f = Fixture::new(5);
        let target = f.city(MAJOR, 4);
        f.reveal(target);
        f.refresh();
        assert!(f.connected(target));

        crate::trade::city_removed(&mut f.game, target);
        f.game.cities.remove(target);
        let replacement = f.city(MAJOR, 4);
        f.known_cities.push(replacement);
        f.war(MAJOR, true);
        f.refresh();
        assert!(!f.connected(target));
        assert!(!f.connected(replacement));

        f.war(MAJOR, false);
        f.refresh();
        assert!(!f.connected(replacement));
        f.refresh();
        assert!(f.connected(replacement));

        crate::trade::city_owner_changed(&mut f.game, f.origin);
        assert!(!f.connected(replacement));
        f.war(MAJOR, true);
        f.refresh();
        assert!(!f.connected(replacement));
    }

    #[test]
    fn hidden_capture_and_recapture_each_require_a_fresh_connection() {
        let mut f = Fixture::new(5);
        let target = f.city(MAJOR, 4);
        f.reveal(target);
        f.refresh();
        assert!(f.connected(target));

        crate::trade::city_owner_changed(&mut f.game, target);
        let city = f.game.cities.get_mut(target).unwrap();
        city.owner = OTHER_MAJOR;
        f.game.board.get_mut(city.plot).unwrap().owner = Some(OTHER_MAJOR);
        f.war(MAJOR, true);
        assert!(!f.connected(target));
        f.refresh();
        assert!(f.connected(target));

        crate::trade::city_owner_changed(&mut f.game, target);
        let city = f.game.cities.get_mut(target).unwrap();
        city.owner = MAJOR;
        f.game.board.get_mut(city.plot).unwrap().owner = Some(MAJOR);
        f.refresh();
        assert!(!f.connected(target));
    }

    #[test]
    fn a_stale_success_preserves_the_test_budget_and_failures_clear_after_an_idle_sweep() {
        let mut f = Fixture::new(12);
        let old = f.city(OTHER_MAJOR, 1);
        f.reveal(old);
        f.refresh();
        assert!(f.connected(old));
        crate::trade::city_removed(&mut f.game, old);
        f.game.cities.remove(old);
        f.game.board.get_mut(PlotId(1)).unwrap().city = None;

        let neutral_two = f.city(OTHER_MAJOR, 3);
        let neutral_one = f.city(OTHER_MAJOR, 2);
        let enemy = f.city(MAJOR, 9);
        for target in [enemy, neutral_one, neutral_two] {
            f.reveal(target);
        }
        f.war(MAJOR, true);
        f.refresh();
        assert!(!f.connected(enemy));
        assert!(f.connected(neutral_one));
        assert!(!f.connected(neutral_two));

        let saved = serde_json::to_string(&f.game).unwrap();
        f.game = serde_json::from_str(&saved).unwrap();
        f.war(MAJOR, false);
        f.refresh();
        assert!(f.connected(neutral_two));
        assert!(!f.connected(enemy));
        f.refresh();
        assert!(!f.connected(enemy));
        f.refresh();
        assert!(f.connected(enemy));
    }

    #[test]
    fn older_saves_default_to_no_trade_connections() {
        let empty = crate::npc::State::default();
        let wire = serde_json::to_value(empty).unwrap();
        assert!(wire.get("city_state_trade_connections").is_none());
        let loaded: crate::npc::State = serde_json::from_value(wire).unwrap();
        assert!(loaded.city_state_trade_connections.is_empty());
    }
}
