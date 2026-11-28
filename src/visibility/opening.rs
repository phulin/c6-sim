//! Geography discovered as starting units are placed.
use super::{
    GroundSight, SightInterests, SightPlots, SightTerrain, reveal_exploration, unit_sight_at,
};
use crate::{ids::*, model::Game, rules::Ruleset};
use std::collections::BTreeMap;

/// Replay stock land setup's placement order using the initialized board and units.
/// Repeated unit IDs relocate that unit's sight to the supplied plot.
pub(crate) fn discover_opening_geography(
    rules: &Ruleset,
    game: &mut Game,
    placements: &[(UnitId, PlotId)],
) {
    let interests = SightInterests::new(rules, game);
    if !interests.has_discoveries() {
        return;
    }

    let ground = GroundSight::new(game);
    let plot_count = game.board.plots.len();
    let mut coverage = OpeningSight::default();
    for &(id, plot) in placements {
        let unit = game.units.get(id).expect("placed starting unit");
        let owner = unit.owner;
        let mut footprint = SightPlots::new(plot_count);
        if let Some(sight) = unit_sight_at(rules, game, id, plot, false) {
            reveal_exploration(
                SightTerrain {
                    ground: ground.as_ref(),
                    short_footprints: None,
                },
                rules,
                game,
                sight.source,
                sight.range,
                &mut footprint,
                true,
            );
        }
        coverage.place(owner, id, footprint.plots, |plot| {
            interests.discover_at(rules, game, owner, plot);
        });
    }
}

#[derive(Default)]
struct OpeningSight {
    units: BTreeMap<UnitId, Vec<PlotId>>,
    coverage: BTreeMap<(PlayerId, PlotId), usize>,
}

impl OpeningSight {
    fn place(
        &mut self,
        owner: PlayerId,
        id: UnitId,
        footprint: Vec<PlotId>,
        mut gained: impl FnMut(PlotId),
    ) {
        for &plot in &footprint {
            let count = self.coverage.entry((owner, plot)).or_default();
            *count += 1;
            if *count == 1 {
                gained(plot);
            }
        }
        // A relocation acquires new sight before dropping the previous footprint.
        if let Some(previous) = self.units.insert(id, footprint) {
            for plot in previous {
                let key = (owner, plot);
                let count = self.coverage.get_mut(&key).expect("earlier unit sight");
                *count -= 1;
                if *count == 0 {
                    self.coverage.remove(&key);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        environment::VolcanoSite, hex::Board, model::Terrain, rng::Rng, setup::GameConfig,
    };

    #[test]
    fn counts_keep_overlaps_covered_and_allow_reacquisition_by_each_owner() {
        let (owner, rival) = (PlayerId(0), PlayerId(1));
        let (moving, stationary, rival_unit) = (UnitId(0), UnitId(1), UnitId(2));
        let mut sight = OpeningSight::default();
        let mut place = |owner, id, footprint: &[u32]| {
            let mut gained = Vec::new();
            sight.place(
                owner,
                id,
                footprint.iter().copied().map(PlotId).collect(),
                |plot| gained.push(plot.0),
            );
            gained
        };

        assert_eq!(place(owner, moving, &[7, 3]), [7, 3]);
        assert!(place(owner, stationary, &[3]).is_empty());
        assert_eq!(place(rival, rival_unit, &[3]), [3]);
        assert_eq!(place(owner, moving, &[7, 11]), [11]);
        assert_eq!(place(owner, stationary, &[12]), [12]);
        assert_eq!(place(owner, moving, &[3]), [3]);
        assert_eq!(place(owner, moving, &[7]), [7]);
    }

    #[test]
    fn opening_replay_names_volcano_and_rivers_in_placement_and_ring_order() {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(18, 1, false, Default::default());
        game.systems.geography = Default::default();
        game.systems.environment.hazards.clear();
        let (rival, owner) = (PlayerId(0), PlayerId(1));
        game.players.get_mut(rival).unwrap().civilization = "arabia".into();
        game.players.get_mut(owner).unwrap().civilization = "america".into();
        let (start, destination) = (PlotId(4), PlotId(14));
        let warrior = |owner| {
            game.units
                .iter()
                .find_map(|(id, unit)| {
                    (unit.owner == owner && unit.kind == "warrior").then_some(id)
                })
                .unwrap()
        };
        let (moving, rival_unit) = (warrior(owner), warrior(rival));
        assert!(rival_unit < moving);
        game.units.relocate(moving, destination).unwrap();
        game.units.relocate(rival_unit, start).unwrap();

        game.board.get_mut(start).unwrap().terrain = Terrain::Mountain;
        game.systems
            .environment
            .hazards
            .entry(start)
            .or_default()
            .volcano = true;
        game.systems.environment.volcano_sites = Some(vec![VolcanoSite {
            plot: start,
            discoverer: None,
            name_ordinal: None,
            active_since: None,
        }]);
        for (a, b, river) in [(4, 5, 70), (4, 3, 60), (1, 2, 50), (6, 7, 40), (14, 15, 30)] {
            assert!(
                game.board
                    .set_river_id(PlotId(a), PlotId(b), RiverId(river))
            );
        }
        game.rng.gameplay = Rng::stock_gameplay(913_775);
        let mut expected = game.rng.clone();
        let players_before = serde_json::to_vec(&game.players).unwrap();

        discover_opening_geography(
            &rules,
            &mut game,
            &[(moving, start), (moving, destination), (rival_unit, start)],
        );

        let volcano_names = [33, 43, 52, 70, 86, 92, 116];
        let volcano = game.systems.environment.volcano_sites.as_ref().unwrap()[0];
        let index = expected.gameplay.below(volcano_names.len() as u32).unwrap() as usize;
        assert_eq!(volcano.discoverer, Some(owner));
        assert_eq!(volcano.name_ordinal, Some(volcano_names[index]));
        let mut river_names = vec![11, 34, 35, 43, 118, 119, 140, 153, 163, 179, 197, 254];
        for river in [70, 60, 40, 50, 30] {
            let index = expected.gameplay.below(river_names.len() as u32).unwrap() as usize;
            let named = &game.systems.geography.river_names[&RiverId(river)];
            assert_eq!(named.discoverer, owner);
            assert_eq!(
                named.stock_name_ordinal.unwrap().ordinal(),
                river_names.remove(index)
            );
        }
        assert_eq!(game.rng, expected);
        assert_eq!(serde_json::to_vec(&game.players).unwrap(), players_before);
        assert_eq!(game.units.get(moving).unwrap().plot, destination);
    }
}
