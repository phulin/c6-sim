//! Stock scheduled eruption effects, in event definition order.
use super::*;
use crate::environment::{
    disaster_damage::{Damage, Settlement, severe_land_damage},
    storm_effects::credit_weather_yield,
};
use crate::model::ImprovementKind;
use crate::{
    hex::{Hex, HexGeometry},
    modifier::YieldChannel,
    rules::ResourceClass,
};

struct EruptionEffects {
    damage: &'static [(Damage, u32)],
    hp_damage_min: i32,
    outer_ring_percent: u32,
    fertility: &'static [(YieldChannel, u32)],
}

impl EruptionEffects {
    fn for_site(wonder: Option<NaturalWonder>, severity: u32) -> Self {
        use Damage::*;
        use NaturalWonder::{MountKilimanjaro, MountVesuvius};
        use YieldChannel::{Culture, Food, Production, Science};
        const GENTLE: &[(Damage, u32)] = &[(PillageImprovement, 100), (PillageBuilding, 100)];
        match (wonder, severity) {
            (None, 1) => Self {
                damage: GENTLE,
                hp_damage_min: 0,
                outer_ring_percent: 0,
                fertility: &[(Food, 35), (Production, 15)],
            },
            (None, 2) => Self {
                damage: const { &severe_land_damage(75, 20) },
                hp_damage_min: 40,
                outer_ring_percent: 0,
                fertility: &[(Food, 50), (Production, 25), (Science, 10)],
            },
            (None, 3) => Self {
                damage: const { &severe_land_damage(80, 35) },
                hp_damage_min: 60,
                outer_ring_percent: 30,
                fertility: &[(Food, 75), (Production, 35), (Science, 15)],
            },
            (Some(MountKilimanjaro), 1) => Self {
                damage: GENTLE,
                hp_damage_min: 0,
                outer_ring_percent: 0,
                fertility: &[(Food, 50), (Production, 25)],
            },
            (Some(MountKilimanjaro), 2) => Self {
                damage: const { &severe_land_damage(80, 20) },
                hp_damage_min: 40,
                outer_ring_percent: 0,
                fertility: &[(Food, 50), (Production, 35), (Science, 15)],
            },
            (Some(MountVesuvius), 3) => Self {
                damage: const { &severe_land_damage(80, 100) },
                hp_damage_min: 70,
                outer_ring_percent: 0,
                fertility: &[(Food, 25), (Production, 25), (Science, 25), (Culture, 50)],
            },
            _ => unreachable!("scheduled eruption without an effect table"),
        }
    }
}

fn plot_at(geometry: HexGeometry, width: i32, hex: Hex) -> Option<PlotId> {
    let column = hex.q + hex.r.div_euclid(2);
    // A negative exact multiple of the width wraps to an invalid column.
    if column < 0 && column % width == 0 {
        return None;
    }
    geometry.id_at(hex)
}

fn first_ring(geometry: HexGeometry, width: i32, source: Hex) -> impl Iterator<Item = PlotId> {
    // The native direction loop starts at NE on the increasing-Y side.
    [5, 0, 1, 2, 3, 4]
        .into_iter()
        .filter_map(move |direction| plot_at(geometry, width, source.neighbor(direction)))
}

fn second_ring(
    geometry: HexGeometry,
    width: i32,
    epicenter: PlotId,
    source: Hex,
) -> impl Iterator<Item = PlotId> {
    (-2..=2).flat_map(move |dq| {
        (-2..=2).filter_map(move |dr| {
            let candidate = plot_at(
                geometry,
                width,
                Hex {
                    q: source.q + dq,
                    r: source.r + dr,
                },
            )?;
            (geometry.distance(epicenter, candidate) == Some(2)).then_some(candidate)
        })
    })
}

pub(in crate::environment) fn resolve_scheduled_eruption(
    rules: &Ruleset,
    game: &mut Game,
    occurrence: DisasterOccurrence,
) {
    let geometry = game.board.geometry();
    let width = game.board.width as i32;
    let Some(source) = geometry.hex(occurrence.epicenter) else {
        return;
    };
    let wonder = volcanic_wonder(game, occurrence.epicenter);
    let effects = EruptionEffects::for_site(wonder.map(|wonder| wonder.kind), occurrence.severity);
    let sources: Vec<_> = wonder.map_or_else(
        || vec![source],
        |wonder| {
            wonder
                .tiles
                .iter()
                .filter_map(|&plot| geometry.hex(plot))
                .collect()
        },
    );
    let has_outer_ring = wonder.is_none()
        && matches!(
            game.systems.environment.disaster_intensity,
            DisasterIntensity::Heavy | DisasterIntensity::Hyperreal
        );
    let through = game.turn.saturating_add(occurrence.severity - 1);
    game.systems
        .environment
        .volcano_erupting_through
        .insert(occurrence.epicenter, through);
    let mut settlement = Settlement::new(DisasterKind::Volcano);
    for &source in &sources {
        for &(effect, chance) in effects.damage {
            for plot in first_ring(geometry, width, source) {
                if !passable(game, plot) || !eruptable(game, plot) {
                    continue;
                }
                if remove_bonus_resource(rules, game, plot) {
                    crate::resources::note_luxury_plot_change(game, plot);
                    settlement.plot_changed(game, plot, false);
                }
                settlement.apply_damage(rules, game, plot, effect, chance, effects.hp_damage_min);
            }
        }
    }
    if has_outer_ring {
        for plot in second_ring(geometry, width, occurrence.epicenter, source) {
            if !passable(game, plot) {
                continue;
            }
            for &(effect, chance) in effects.damage {
                settlement.apply_damage(
                    rules,
                    game,
                    plot,
                    effect,
                    chance * effects.outer_ring_percent / 100,
                    effects.hp_damage_min,
                );
            }
        }
    }
    settlement.open_aid(game);
    for &source in &sources {
        for &(channel, chance) in effects.fertility {
            for plot in first_ring(geometry, width, source) {
                if !passable(game, plot)
                    || !query::is_passable_land(game.board.get(plot).unwrap())
                    || !eruptable(game, plot)
                    || game.rng.gameplay.native_below(100) >= chance
                {
                    continue;
                }
                let improvement_removed = fertilize(game, plot, channel);
                if improvement_removed {
                    crate::resources::note_luxury_plot_change(game, plot);
                }
                settlement.plot_changed(game, plot, improvement_removed);
            }
        }
    }

    let affected = settlement.finish(rules, game);
    occurrence.record(game, affected);
}

fn passable(game: &Game, plot: PlotId) -> bool {
    let tile = game.board.get(plot).unwrap();
    (query::is_passable_land(tile) || query::is_navigable_water(tile))
        && geography::passable(game, plot)
}

fn eruptable(game: &Game, plot: PlotId) -> bool {
    geography::natural_wonder_at(game, plot).is_none()
        && game
            .board
            .get(plot)
            .unwrap()
            .feature
            .is_none_or(|feature| crate::feature_removal::definition(feature).is_some())
}

fn remove_bonus_resource(rules: &Ruleset, game: &mut Game, plot: PlotId) -> bool {
    let tile = game.board.get_mut(plot).unwrap();
    let bonus = tile
        .resource
        .as_deref()
        .and_then(|key| rules.resources.get(key))
        .is_some_and(|resource| resource.class == ResourceClass::Bonus);
    if bonus {
        tile.resource = None;
    }
    bonus
}

fn fertilize(game: &mut Game, plot: PlotId, channel: YieldChannel) -> bool {
    let tile = game.board.get_mut(plot).unwrap();
    let feature = tile.feature;
    let improvement_removed = tile.improvement.as_ref().is_some_and(|improvement| {
        improvement.kind == ImprovementKind::LumberMill
            && matches!(feature, Some(Feature::Woods | Feature::Rainforest))
    });
    if improvement_removed {
        game.remove_improvement(plot);
    }
    if feature.is_some() {
        crate::npc::remove_camp(game, plot);
        game.systems.npc.villages.remove(&plot);
    }
    crate::vegetation::set_feature(game, plot, None);
    let hazard = game.systems.environment.hazards.entry(plot).or_default();
    hazard.fire_until = 0;
    hazard.fire_regrowth_until = 0;
    hazard.volcanic_soil = true;
    credit_weather_yield(hazard, channel);
    improvement_removed
}
