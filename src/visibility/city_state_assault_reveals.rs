//! District observations from accepted single-unit City-State sight placements.
use super::*;
use crate::rules::Ruleset;

#[derive(Clone, Copy)]
pub(super) struct Source<'a> {
    pub(super) owner: PlayerId,
    unit: UnitId,
    passage: Option<&'a PassageSight>,
}

impl<'a> Source<'a> {
    pub(super) fn new(
        rules: &Ruleset,
        game: &Game,
        passage: Option<&'a PassageSight>,
        moved_units: &[UnitId],
    ) -> Option<Self> {
        if game.districts.is_empty() {
            return None;
        }
        // Transit records the same unit at each accepted waypoint. Distinct
        // placements need contributor history for native per-member ordering.
        let (&unit, rest) = moved_units.split_first()?;
        if (passage.is_none() && !rest.is_empty()) || rest.iter().any(|&id| id != unit) {
            return None;
        }
        let moving = game.units.get(unit)?;
        let owner = moving.owner;
        let player = game.players.get(owner)?;
        if !player.alive
            || player.kind != PlayerKind::CityState
            || moving.hp <= 0
            || passage.is_some_and(|p| p.actor != owner || p.participants != [unit])
            || crate::tactics::movement_participants(game, unit)
                .nth(1)
                .is_some()
            || rules.units.get(moving.kind)?.domain == crate::rules::Domain::Air
        {
            return None;
        }
        Some(Self {
            owner,
            unit,
            passage,
        })
    }

    pub(super) fn district_additions(
        self,
        rules: &Ruleset,
        game: &Game,
        terrain: SightTerrain<'_>,
    ) -> Vec<PlotId> {
        let Some(final_sight) = unit_sight(rules, game, self.unit) else {
            return Vec::new();
        };
        let previous = &game.players.get(self.owner).unwrap().visible;
        let sights = self
            .passage
            .into_iter()
            .flat_map(|p| p.sights(rules, game, self.unit))
            .chain([final_sight]);
        let mut reveals = Vec::new();
        let mut previous_footprint: Option<SightPlots> = None;
        for sight in sights {
            if !stock_sight::applies(game, sight.range) {
                return Vec::new();
            }
            let mut footprint = SightPlots::new(game.board.plots.len());
            reveal_exploration(
                terrain,
                rules,
                game,
                sight.source,
                sight.range,
                &mut footprint,
                true,
            );
            for &plot in &footprint.plots {
                if game
                    .board
                    .get(plot)
                    .is_some_and(|tile| tile.district.is_some())
                    && !previous_footprint
                        .as_ref()
                        .map_or_else(|| previous.contains(&plot), |last| last.contains(plot))
                {
                    reveals.push(plot);
                }
            }
            // The new source grants sight before native movement removes the old
            // footprint. A plot covered by both never leaves visibility.
            previous_footprint = Some(footprint);
        }
        reveals
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::Board,
        visibility::tests::{add_sight_unit, sight_scenario},
    };

    const WIDTH: u32 = 22;
    const RIVAL: PlayerId = PlayerId(0);

    fn at(x: u32, y: u32) -> PlotId {
        PlotId(y * WIDTH + x)
    }

    struct Fixture {
        rules: Ruleset,
        game: Game,
        observer: PlayerId,
        unit: UnitId,
    }

    impl Fixture {
        fn new(start: PlotId) -> Self {
            let rules = Ruleset::stock();
            let mut game = sight_scenario(&rules, 1);
            game.board = Board::new(WIDTH, 8, false, Plot::default());
            let observer = game
                .players
                .iter()
                .find(|(_, p)| p.kind == PlayerKind::CityState)
                .unwrap()
                .0;
            game.active_player = observer;
            let unit = add_sight_unit(&mut game, observer, start, UnitKind::Warrior);
            Self {
                rules,
                game,
                observer,
                unit,
            }
        }

        fn district(&mut self, owner: PlayerId, center: PlotId, plot: PlotId) -> CityId {
            let city = self.game.cities.insert(City {
                owner,
                founder: owner,
                plot: center,
                population: 3,
                loyalty: 100,
                ..City::default()
            });
            self.game.players.get_mut(owner).unwrap().cities.push(city);
            self.game.board.get_mut(center).unwrap().city = Some(city);
            let district = self.game.insert_district(District {
                city,
                kind: DistrictKind::Campus,
                plot,
                ..District::default()
            });
            let live = self.game.cities.get_mut(city).unwrap();
            live.districts.push(district);
            live.territory.insert(plot);
            let tile = self.game.board.get_mut(plot).unwrap();
            tile.district = Some(district);
            tile.owner = Some(owner);
            city
        }

        fn visible(&self, plot: PlotId) -> bool {
            self.game
                .players
                .get(self.observer)
                .unwrap()
                .visible
                .contains(&plot)
        }

        fn refresh(&mut self) {
            refresh_visibility(&self.rules, &mut self.game);
        }

        fn place(&mut self, destination: PlotId, passage: Option<&PassageSight>) {
            self.game.units.relocate(self.unit, destination).unwrap();
            refresh_visibility_with_passage(&self.rules, &mut self.game, passage, &[self.unit]);
        }

        fn knowledge(&self) -> Vec<CityId> {
            known_cities(&self.game, self.observer)
        }
    }

    fn known_cities(game: &Game, observer: PlayerId) -> Vec<CityId> {
        game.systems
            .npc
            .city_state_assault_knowledge
            .known_city_ids(observer)
            .collect()
    }

    #[test]
    fn previously_explored_districts_are_observed_in_sight_order() {
        let mut fixture = Fixture::new(at(2, 3));
        let (north, south) = (at(8, 2), at(9, 4));
        let northern_city = fixture.district(RIVAL, at(20, 0), north);
        let southern_city = fixture.district(RIVAL, at(20, 7), south);
        reveal_attempted_plot(&fixture.rules, &mut fixture.game, fixture.observer, north);
        fixture.refresh();
        assert!(!fixture.visible(north));
        assert!(!fixture.visible(south));
        assert!(
            fixture
                .game
                .players
                .get(fixture.observer)
                .unwrap()
                .discovered
                .contains(&north)
        );
        assert!(fixture.knowledge().is_empty());

        fixture.place(at(8, 3), None);

        assert!(fixture.visible(north));
        assert!(fixture.visible(south));
        assert_eq!(fixture.knowledge(), [southern_city, northern_city]);
    }
}
