use super::PlayerView;
use crate::{city_economy::CityState, ids::CityId};

impl PlayerView<'_> {
    /// The active player's stored Gold balance, in hundredths of Gold.
    pub fn gold(&self) -> i32 {
        self.player.gold.cents()
    }

    /// The active player's stored Faith balance, in hundredths of Faith.
    pub fn faith(&self) -> i32 {
        self.player.faith.hundredths()
    }

    /// Stored tile locks, border progress, and specialist assignments for an owned city.
    /// An owned city without a stored entry returns `None`.
    pub fn city_economy_state(&self, city: CityId) -> Option<&CityState> {
        self.owned_city(city)?;
        self.game.systems.city_economy.cities.get(&city)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        city_economy::BorderCulture,
        hex::Board,
        ids::{DistrictId, PlayerId, PlotId},
        lifecycle::insert_city,
        model::{City, Plot},
        rules::Ruleset,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn stored_city_economy_facts_respect_ownership() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                ..Default::default()
            },
        )
        .unwrap();
        game.board = Board::new(3, 1, false, Plot::default());
        let actor = game.active_player;
        let rival = game.players.ids().find(|&id| id != actor).unwrap();
        let add_city = |game: &mut _, owner: PlayerId, plot| {
            insert_city(
                game,
                City {
                    owner,
                    founder: owner,
                    plot,
                    territory: [plot].into(),
                    population: 2,
                    ..Default::default()
                },
            )
        };
        let owned = add_city(&mut game, actor, PlotId(0));
        let without_state = add_city(&mut game, actor, PlotId(1));
        let foreign = add_city(&mut game, rival, PlotId(2));
        let missing = CityId(u32::MAX);
        let player = game.players.get_mut(actor).unwrap();
        player.gold.set_cents(5823);
        player.faith = 479.into();
        let stored = &mut game.systems.city_economy.cities;
        stored.insert(
            owned,
            CityState {
                border_culture: BorderCulture::from_raw_q8(883),
                culture_tiles: 2,
                next_border_tile: None,
                purchased_tiles: 1,
                locked_tiles: [PlotId(0)].into(),
                specialists: [(DistrictId(10), 0), (DistrictId(11), 1)].into(),
            },
        );
        stored.remove(&without_state);
        stored.insert(foreign, CityState::default());
        stored.insert(missing, CityState::default());

        let view = PlayerView::new(&rules, &game).unwrap();
        assert_eq!(view.gold(), 5823);
        assert_eq!(view.faith(), 479);
        let borrowed = view.city_economy_state(owned).unwrap();
        assert!(std::ptr::eq(
            borrowed,
            &game.systems.city_economy.cities[&owned]
        ));
        assert_eq!(borrowed.border_culture.raw_q8(), 883);
        assert_eq!(borrowed.culture_tiles, 2);
        assert_eq!(borrowed.purchased_tiles, 1);
        assert_eq!(
            borrowed.locked_tiles.iter().copied().collect::<Vec<_>>(),
            [PlotId(0)]
        );
        assert_eq!(
            borrowed
                .specialists
                .iter()
                .map(|(&id, &count)| (id, count))
                .collect::<Vec<_>>(),
            [(DistrictId(10), 0), (DistrictId(11), 1)],
        );
        for city in [without_state, foreign, missing] {
            assert!(view.city_economy_state(city).is_none());
        }
    }
}
