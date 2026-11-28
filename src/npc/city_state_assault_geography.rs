//! Stock City Assault rally and capture valuation geography.

use super::{
    city_state_assault_evaluation::AssaultGeography, city_state_assault_knowledge::KnownCity,
    city_state_assault_valuation::NearbyCityDefense,
};
use crate::{
    environment::speed_percent,
    ids::{PlayerId, PlotId},
    model::Game,
};

pub(crate) struct RallyGeography {
    pub(crate) distance: u32,
    pub(crate) geography: AssaultGeography,
}

pub(crate) fn rally_geography(
    game: &Game,
    rally: PlotId,
    target: PlotId,
) -> Option<RallyGeography> {
    let distance = game
        .board
        .distance(rally, target)
        .filter(|&distance| distance > 0)?;
    let partition = game.systems.geography.map_regions.as_ref()?;
    let plot_areas = partition.plot_areas.as_ref()?;
    let geography = if plot_areas.get(rally.0 as usize)? != plot_areas.get(target.0 as usize)? {
        AssaultGeography::DifferentAreas
    } else if partition.plot_regions.get(&rally) == partition.plot_regions.get(&target) {
        AssaultGeography::SameRegion
    } else {
        AssaultGeography::SameArea
    };
    Some(RallyGeography {
        distance,
        geography,
    })
}

pub(crate) struct CaptureGeography {
    pub(crate) nearest_own_city_distance: u32,
    pub(crate) distance_scale: u32,
    pub(crate) nearby_enemy_cities: Vec<NearbyCityDefense>,
}

pub(crate) fn capture_geography(
    game: &Game,
    actor: PlayerId,
    target: &KnownCity,
) -> Option<CaptureGeography> {
    let player = game.players.get(actor)?;
    let mut nearest = None;
    for &id in &player.cities {
        let Some(city) = game.cities.get(id).filter(|city| city.owner == actor) else {
            continue;
        };
        let Some(distance) = game.board.distance(city.plot, target.center) else {
            continue;
        };
        if nearest.is_none_or(|(_, best)| best == 0 || distance < best) {
            nearest = Some((city.plot, distance));
        }
    }
    let (own_center, nearest_own_city_distance) = nearest.filter(|&(_, distance)| distance > 0)?;
    let distance_scale = (u64::from(speed_percent(game)) * 25 / 100) as u32;
    if distance_scale == 0 {
        return None;
    }

    let width = game.board.width;
    let from_own = raw_plot_delta(width, own_center, target.center);
    let support_radius = cube_norm(from_own);
    let nearby_enemy_cities = game
        .systems
        .npc
        .city_state_assault_knowledge
        .known_cities(actor)
        .iter()
        .filter(|city| city.owner == target.owner && city.city != target.city)
        .filter_map(|city| {
            let distance = game.board.distance(city.center, target.center)?;
            if distance > support_radius {
                return None;
            }
            let from_support = raw_plot_delta(width, city.center, target.center);
            let dot: i128 = from_own
                .into_iter()
                .zip(from_support)
                .map(|(own, support)| i128::from(own) * i128::from(support))
                .sum();
            (dot > 0).then(|| NearbyCityDefense {
                defense_without_strike: city.defense(false) as u32,
                raw_cube_distance: cube_norm(from_support),
            })
        })
        .collect();

    Some(CaptureGeography {
        nearest_own_city_distance,
        distance_scale,
        nearby_enemy_cities,
    })
}

/// The support test uses raw offset coordinates, with no seam shift or axial conversion.
fn raw_plot_delta(width: u32, from: PlotId, to: PlotId) -> [i64; 3] {
    let dx = i64::from(to.0 % width) - i64::from(from.0 % width);
    let dy = i64::from(to.0 / width) - i64::from(from.0 / width);
    [dx, dy, -dx - dy]
}

fn cube_norm([x, y, z]: [i64; 3]) -> u32 {
    x.abs().max(y.abs()).max(z.abs()) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::Simulator,
        model::MapSize,
        rules::Ruleset,
        setup::{GameConfig, MapProfile, new_game},
    };
    use serde_json::Value;
    use std::sync::Arc;

    #[test]
    fn stock_profiles_persist_areas_and_load_legacy_saves_without_them() {
        let rules = Arc::new(Ruleset::stock());
        for (map_size, map_profile, width, height, major_players, city_states) in [
            (MapSize::Duel, MapProfile::Pangaea, 44, 26, 2, 0),
            (MapSize::Standard, MapProfile::Continents, 84, 54, 8, 12),
        ] {
            let config = GameConfig {
                map_size,
                map_profile,
                width,
                height,
                major_players,
                city_states,
                seed: 591_941,
                map_seed: Some(917_431),
                ..Default::default()
            };
            let game = new_game(&rules, config).unwrap();
            let sim = Simulator::new(rules.clone(), game).unwrap();
            let partition = sim.game.systems.geography.map_regions.as_ref().unwrap();
            assert_eq!(
                partition.plot_areas.as_ref().unwrap().len(),
                (width * height) as usize
            );
            let mut region_plots = partition.plot_regions.keys().copied();
            let (rally, target) = (region_plots.next().unwrap(), region_plots.next().unwrap());
            assert!(rally_geography(&sim.game, rally, target).is_some());

            let snapshot = sim.snapshot_json().unwrap();
            let restored = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
            assert_eq!(
                restored.game.systems.geography.map_regions.as_ref(),
                Some(partition)
            );

            let mut legacy: Value = serde_json::from_str(&snapshot).unwrap();
            let partition_json = &mut legacy["game"]["systems"]["geography"]["map_regions"];
            assert!(
                partition_json
                    .as_object_mut()
                    .unwrap()
                    .remove("plot_areas")
                    .is_some()
            );
            let restored =
                Simulator::from_snapshot_json(rules.clone(), &legacy.to_string()).unwrap();
            let legacy_partition = restored
                .game
                .systems
                .geography
                .map_regions
                .as_ref()
                .unwrap();
            assert_eq!(legacy_partition.plot_regions, partition.plot_regions);
            assert!(rally_geography(&restored.game, rally, target).is_none());
        }
    }
}
