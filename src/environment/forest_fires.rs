//! Forest Fire onset, one-ring spread, damage and regrowth.
use super::{
    DisasterKind, Event, HazardMetadata, credit_fertility, damage_improvement, flood_at,
    refresh_city_free_power,
};
use crate::{
    ids::{CityId, PlayerId, PlotId},
    model::{Feature, Game, Plot},
    query,
    rng::mix_u64,
    rules::{Ruleset, UnitClass},
};
use std::collections::BTreeSet;

const BURN_TURNS: u32 = 3;
const REGROWTH_TURNS: u32 = 3;

pub(super) fn valid_deadlines(turn: u32, tile: &Plot, hazard: &HazardMetadata) -> bool {
    let burning = hazard.fire_until;
    let regrowing = hazard.fire_regrowth_until;
    if (burning != 0 || regrowing != 0) && (hazard.submerged || !query::is_passable_land(tile)) {
        return false;
    }
    match tile.feature {
        Some(Feature::BurningWoods | Feature::BurningRainforest) => {
            regrowing == 0 && burning > turn && burning <= turn.saturating_add(BURN_TURNS)
        }
        Some(Feature::BurntWoods | Feature::BurntRainforest) => {
            burning == 0 && regrowing > turn && regrowing <= turn.saturating_add(REGROWTH_TURNS)
        }
        // Compatible authored records can have an older burn deadline on
        // ordinary vegetation. Only the new temporary feature requires a live clock.
        Some(Feature::Woods | Feature::Rainforest) => regrowing == 0,
        _ => burning == 0 && regrowing == 0,
    }
}

fn owning_city(game: &Game, plot: PlotId) -> Option<CityId> {
    let owner = game.board.get(plot)?.owner?;
    game.players.get(owner)?.cities.iter().copied().find(|&id| {
        game.cities
            .get(id)
            .is_some_and(|city| city.territory.contains(&plot))
    })
}

pub(super) fn can_ignite(game: &Game, plot: PlotId) -> bool {
    game.board.get(plot).is_some_and(|tile| {
        matches!(tile.feature, Some(Feature::Woods | Feature::Rainforest))
            && query::is_passable_land(tile)
            && tile.city.is_none()
    }) && game
        .systems
        .environment
        .hazards
        .get(&plot)
        .is_none_or(|h| h.fire_until == 0 && h.fire_regrowth_until == 0 && !h.submerged)
        && !flood_at(game, plot)
        && !owning_city(game, plot)
            .is_some_and(|city| crate::diplomacy::environmental_damage_immune(game, city))
}

pub(super) fn resolve(rules: &Ruleset, game: &mut Game, plot: PlotId, severity: u32) {
    if can_ignite(game, plot) {
        ignite(rules, game, plot);
        record(game, plot, severity, vec![plot]);
    }
}

fn record(game: &mut Game, epicenter: PlotId, severity: u32, affected: Vec<PlotId>) {
    game.systems.environment.events.push(Event::Disaster {
        turn: game.turn,
        kind: DisasterKind::ForestFire,
        epicenter,
        severity,
        affected,
        river: None,
    });
}

fn ignite(rules: &Ruleset, game: &mut Game, plot: PlotId) {
    let city = owning_city(game, plot);
    let feature = match game.board.get(plot).expect("checked fire site").feature {
        Some(Feature::Woods) => Some(Feature::BurningWoods),
        Some(Feature::Rainforest) => Some(Feature::BurningRainforest),
        _ => unreachable!("checked fire vegetation"),
    };
    crate::vegetation::set_feature(game, plot, feature);
    let tile = game.board.get_mut(plot).expect("checked fire site");
    let owner = tile.owner;
    let destroy = tile
        .improvement
        .as_ref()
        .is_some_and(|i| i.kind == "lumber_mill");
    let district = tile.district;
    let mut damaged = damage_improvement(game, plot, destroy);
    if let Some(district) = district
        && game
            .districts
            .get(district)
            .is_some_and(crate::production::district_operational)
    {
        crate::religion::on_natural_disaster_district_pillaged(game, district);
        game.districts.get_mut(district).unwrap().set_pillaged(true);
        damaged = true;
    }
    if damaged {
        crate::resources::note_luxury_plot_change(game, plot);
    }
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .fire_until = game.turn.saturating_add(BURN_TURNS);
    if let Some(city) = city {
        refresh_city_free_power(rules, game, city);
        let city_state = game.cities.get_mut(city).expect("checked owning city");
        if city_state.population > 1 {
            let old_population = city_state.population;
            city_state.population -= 1;
            if crate::city_economy::uses_stored_workforce(rules) {
                crate::city_economy::population_changed(rules, game, city, old_population);
            } else {
                crate::religion::on_population_changed(game, city, old_population);
            }
            damaged = true;
        }
        if !crate::city_economy::uses_stored_workforce(rules) {
            crate::city_economy::assign_citizens(rules, game, city);
        }
    }
    if damaged && let Some(owner) = owner {
        crate::congress::disaster(game, owner);
    }
}

fn advance_phase(game: &mut Game, plot: PlotId) {
    let state = &mut game.systems.environment;
    let h = state.hazards.get_mut(&plot).unwrap();
    let tile = game.board.get_mut(plot).expect("validated fire site");
    let mut set_feature = |tile: &mut Plot, feature| {
        let owner = crate::vegetation::replace_feature(
            tile,
            feature,
            &game.players,
            &mut game.systems.diplomacy,
        );
        state
            .deforestation
            .record_removed_feature(&game.players, owner);
    };
    if !query::is_passable_land(tile) || h.submerged {
        if tile.feature.is_some_and(Feature::is_fire_affected) {
            set_feature(tile, None);
        }
        h.fire_until = 0;
        h.fire_regrowth_until = 0;
        return;
    }
    if h.fire_until > 0 {
        // Older saves used the same end turn and retained ordinary vegetation
        // until burnout. Their one-time ignition effects have already run.
        let (burning, burnt) = match tile.feature {
            Some(Feature::Woods | Feature::BurningWoods) => {
                (Feature::BurningWoods, Feature::BurntWoods)
            }
            Some(Feature::Rainforest | Feature::BurningRainforest) => {
                (Feature::BurningRainforest, Feature::BurntRainforest)
            }
            _ => {
                h.fire_until = 0;
                return;
            }
        };
        if h.fire_until > game.turn {
            set_feature(tile, Some(burning));
            return;
        }
        set_feature(tile, Some(burnt));
        credit_fertility(h, 100, 0);
        h.fire_regrowth_until = h.fire_until.saturating_add(REGROWTH_TURNS);
        h.fire_until = 0;
    }
    if h.fire_regrowth_until > 0 && h.fire_regrowth_until <= game.turn {
        let regrown = match tile.feature {
            Some(Feature::BurntWoods) => Some(Feature::Woods),
            Some(Feature::BurntRainforest) => Some(Feature::Rainforest),
            _ => None,
        };
        if let Some(regrown) = regrown {
            set_feature(tile, Some(regrown));
            credit_fertility(h, 0, 100);
        }
        h.fire_regrowth_until = 0;
    }
}

fn spread_succeeds(seed: u64, turn: u32, source: PlotId, target: PlotId) -> bool {
    let edge = (u64::from(source.0) << 32) | u64::from(target.0);
    mix_u64(mix_u64(seed ^ 0xea58_4d21_5f47_8b39 ^ u64::from(turn)) ^ edge) & 1 == 0
}

pub(super) fn advance(rules: &Ruleset, game: &mut Game) {
    let active: Vec<_> = game
        .systems
        .environment
        .hazards
        .iter()
        .filter(|(_, h)| h.fire_until > 0 || h.fire_regrowth_until > 0)
        .map(|(&plot, _)| plot)
        .collect();
    for &plot in &active {
        advance_phase(game, plot);
    }
    // Resolve every candidate against the board before any newly ignited plot
    // begins burning. The first successful source in plot order takes credit.
    let mut pending = Vec::new();
    let mut selected = BTreeSet::new();
    for source in active {
        let time_left = game.systems.environment.hazards[&source]
            .fire_until
            .saturating_sub(game.turn);
        if !(1..BURN_TURNS).contains(&time_left) || flood_at(game, source) {
            continue;
        }
        let feature = match game.board.get(source).unwrap().feature {
            Some(Feature::BurningWoods) => Some(Feature::Woods),
            Some(Feature::BurningRainforest) => Some(Feature::Rainforest),
            _ => continue,
        };
        let affected: BTreeSet<_> = game
            .board
            .neighbors(source)
            .into_iter()
            .filter(|&target| {
                game.board.get(target).unwrap().feature == feature
                    && spread_succeeds(game.seed, game.turn, source, target)
                    && can_ignite(game, target)
                    && selected.insert(target)
            })
            .collect();
        if !affected.is_empty() {
            pending.push((source, affected));
        }
    }
    for (source, plots) in pending {
        for &plot in &plots {
            ignite(rules, game, plot);
        }
        record(game, source, 1, plots.into_iter().collect());
    }
}

fn burning_at(game: &Game, plot: PlotId) -> bool {
    game.systems
        .environment
        .hazards
        .get(&plot)
        .is_some_and(|h| h.fire_until > game.turn && !h.submerged)
        && game.board.get(plot).is_some_and(|tile| {
            query::is_passable_land(tile)
                && matches!(
                    tile.feature,
                    Some(
                        Feature::Woods
                            | Feature::Rainforest
                            | Feature::BurningWoods
                            | Feature::BurningRainforest
                    )
                )
        })
        && !flood_at(game, plot)
}

pub(super) fn settle_units(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    let Some(player) = game.players.get(owner).filter(|p| p.alive) else {
        return;
    };
    let exposed: Vec<_> = player
        .units
        .iter()
        .copied()
        .filter(|&id| {
            game.units
                .get(id)
                .is_some_and(|u| u.owner == owner && u.hp > 0 && burning_at(game, u.plot))
                && !crate::espionage::is_covert_unit(game, id)
        })
        .collect();
    if exposed.is_empty() {
        return;
    }
    for id in exposed {
        let unit = game.units.get_mut(id).unwrap();
        let civilian = rules
            .units
            .get(unit.kind.as_str())
            .is_some_and(|d| d.class == UnitClass::Civilian);
        unit.hp -= 20;
        unit.recovery_eligible = Some(false);
        if civilian || unit.hp <= 0 {
            crate::lifecycle::remove_unit(rules, game, id);
        }
    }
    crate::congress::disaster(game, owner);
}
