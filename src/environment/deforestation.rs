use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Deforestation {
    initial_removable_features: Option<u32>,
    first_polluter_turn: Option<u32>,
    points: i64,
    modifier: i32,
    observed: BTreeMap<PlayerId, BTreeMap<PlayerId, FeatureChanges>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct FeatureChanges {
    removals: u64,
    woods_placements: u64,
}

impl Deforestation {
    pub(super) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub(super) fn save_initial_features(&mut self, plots: &[Plot]) {
        self.initial_removable_features.get_or_insert_with(|| {
            plots
                .iter()
                .filter(|plot| {
                    matches!(
                        plot.feature,
                        Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
                    )
                })
                .count() as u32
        });
    }

    fn next_points(&self, observed: Option<&BTreeMap<PlayerId, FeatureChanges>>) -> i64 {
        let baseline = self.initial_removable_features.unwrap_or_default();
        if baseline == 0 {
            return 0;
        }
        let net: i128 = observed
            .into_iter()
            .flat_map(BTreeMap::values)
            .map(|changes| i128::from(changes.removals) - i128::from(changes.woods_placements))
            .sum();
        points_for_percent(100 * net / i128::from(baseline))
    }

    pub(super) fn validate(&self, game: &Game) -> Result<(), String> {
        let valid_observers = self.observed.iter().all(|(&observer, owners)| {
            game.players
                .get(observer)
                .is_some_and(|p| p.kind == PlayerKind::Barbarian)
                && owners
                    .keys()
                    .all(|&owner| owner != observer && game.players.contains(owner))
        });
        if !valid_observers
            || self
                .first_polluter_turn
                .is_some_and(|turn| turn >= game.turn)
            || ![-20, 0, 10, 30, 50].contains(&self.modifier)
        {
            return Err("invalid cumulative deforestation accounting".into());
        }
        Ok(())
    }

    pub(super) fn record_removed_feature(
        &mut self,
        players: &crate::store::Store<PlayerId, Player>,
        owner: Option<PlayerId>,
    ) {
        // The generic setter sends a feature index as the placement payload.
        self.record_feature_notifications(players, owner, 1, None);
    }

    fn record_feature_notifications(
        &mut self,
        players: &crate::store::Store<PlayerId, Player>,
        owner: Option<PlayerId>,
        removals: u64,
        placement: Option<Feature>,
    ) {
        let Some(owner) = owner else {
            return;
        };
        for (id, player) in players.iter() {
            if player.kind == PlayerKind::Barbarian && id != owner && player.met.contains(&owner) {
                let changes = self
                    .observed
                    .entry(id)
                    .or_default()
                    .entry(owner)
                    .or_default();
                changes.removals = changes.removals.saturating_add(removals);
                if placement == Some(Feature::Woods) {
                    changes.woods_placements = changes.woods_placements.saturating_add(1);
                }
            }
        }
    }
}

fn points_for_percent(percent: i128) -> i64 {
    [(10, -1), (25, 1), (40, 3), (100, 5)]
        .into_iter()
        .find(|&(upper, _)| percent < upper)
        .map_or(0, |(_, points)| points)
}

fn modifier_for_average(average: f32) -> Option<i32> {
    [(0.0, -20), (1.0, 0), (2.0, 10), (3.0, 30), (5.0, 50)]
        .into_iter()
        .find_map(|(upper, modifier)| (average < upper).then_some(modifier))
}

pub(super) fn update(game: &mut Game) {
    let fuel_consumed = carbon::has_consumed_carbon_fuel(game);
    let observer = game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::Barbarian && player.alive)
        .map(|(id, _)| id);
    let state = &mut game.systems.environment.deforestation;
    state.save_initial_features(&game.board.plots);
    if state.first_polluter_turn.is_none() && fuel_consumed {
        state.first_polluter_turn = game.turn.checked_sub(1);
    }
    let Some(stamp) = state.first_polluter_turn else {
        return;
    };
    let Some(elapsed) = game.turn.checked_sub(stamp).filter(|&elapsed| elapsed > 0) else {
        return;
    };
    state.points = state
        .points
        .saturating_add(state.next_points(observer.and_then(|id| state.observed.get(&id))));
    if let Some(modifier) = modifier_for_average(state.points as f32 / elapsed as f32) {
        state.modifier = modifier;
    }
}

pub(super) fn modifier(game: &Game) -> i32 {
    game.systems.environment.deforestation.modifier
}

pub(crate) fn record_removed_feature(game: &mut Game, owner: Option<PlayerId>) {
    game.systems
        .environment
        .deforestation
        .record_removed_feature(&game.players, owner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ResourceKind;
    use crate::{
        hex::Board,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn integer_and_average_bins_have_exclusive_upper_bounds() {
        for (percent, points) in [
            (-1, -1),
            (9, -1),
            (10, 1),
            (24, 1),
            (25, 3),
            (39, 3),
            (40, 5),
            (99, 5),
            (100, 0),
        ] {
            assert_eq!(points_for_percent(percent), points);
        }
        for (average, modifier) in [
            (-0.01, Some(-20)),
            (0.0, Some(0)),
            (0.99, Some(0)),
            (1.0, Some(10)),
            (1.99, Some(10)),
            (2.0, Some(30)),
            (2.99, Some(30)),
            (3.0, Some(50)),
            (4.99, Some(50)),
            (5.0, None),
        ] {
            assert_eq!(modifier_for_average(average), modifier);
        }
    }

    #[test]
    fn polluter_stamp_and_removable_baseline_survive_replay() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(4, 3, false, Plot::default());
        for (tile, feature) in game.board.plots.iter_mut().zip([
            Feature::Woods,
            Feature::Rainforest,
            Feature::Marsh,
            Feature::Oasis,
        ]) {
            tile.feature = Some(feature);
        }
        game.systems.environment.deforestation = Deforestation::default();
        let actor = living_majors(&game).next().unwrap().0;
        carbon::sequester_carbon(&mut game, actor, 5_000);
        update(&mut game);
        assert_eq!(
            game.systems
                .environment
                .deforestation
                .initial_removable_features,
            Some(3)
        );
        assert_eq!(
            game.systems.environment.deforestation.first_polluter_turn,
            None
        );
        assert_eq!(modifier(&game), 0);

        game.board.plots[0].feature = None;
        game.turn = 10;
        record_carbon_use(
            &mut game,
            actor,
            ResourceKind::Uranium,
            1,
            CarbonUsage::Unit,
        );
        assert_eq!(cumulative_carbon_footprint(&game, actor), -5);
        update(&mut game);
        assert_eq!(
            game.systems.environment.deforestation.first_polluter_turn,
            Some(9)
        );
        assert_eq!(game.systems.environment.deforestation.points, -1);
        assert_eq!(modifier(&game), -20);
        assert_eq!(world_carbon_footprint(&game), -4);

        let mut saved: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        for game in [&mut game, &mut saved] {
            game.turn += 1;
            update(game);
            assert_eq!(
                game.systems
                    .environment
                    .deforestation
                    .initial_removable_features,
                Some(3)
            );
            assert_eq!(game.systems.environment.deforestation.points, -2);
            assert_eq!(modifier(game), -20);
        }
        assert_eq!(
            game.systems.environment.deforestation,
            saved.systems.environment.deforestation
        );
    }

    #[test]
    fn only_the_first_alive_barbarian_observers_ever_alive_owner_stats_count() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let actor = living_majors(&game).next().unwrap().0;
        let minor = game.players.insert(Player {
            kind: PlayerKind::CityState,
            alive: true,
            ..Default::default()
        });
        let first = game.players.insert(Player {
            kind: PlayerKind::Barbarian,
            alive: true,
            met: [minor].into(),
            ..Default::default()
        });
        game.players.insert(Player {
            kind: PlayerKind::Barbarian,
            alive: true,
            met: [actor].into(),
            ..Default::default()
        });
        game.systems
            .environment
            .deforestation
            .initial_removable_features = Some(100);
        record_carbon_use(
            &mut game,
            actor,
            ResourceKind::Uranium,
            1,
            CarbonUsage::Building,
        );
        let state = &mut game.systems.environment.deforestation;
        state.record_feature_notifications(&game.players, Some(actor), 100, None);
        state.record_feature_notifications(&game.players, Some(first), 100, None);
        state.record_feature_notifications(&game.players, None, 100, None);
        state.record_feature_notifications(&game.players, Some(minor), 26, Some(Feature::Woods));
        game.players.get_mut(minor).unwrap().alive = false;
        update(&mut game);
        assert_eq!(game.systems.environment.deforestation.points, 3);
        assert_eq!(modifier(&game), 50);

        game.turn += 1;
        game.players.get_mut(first).unwrap().alive = false;
        update(&mut game);
        assert_eq!(game.systems.environment.deforestation.points, 3);
        assert_eq!(modifier(&game), 10);
    }
}
