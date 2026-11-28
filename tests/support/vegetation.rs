//! Explicit prehistory for synthetic climate fixtures, never snapshot repair.
use c6_sim::model::{Feature, Game, OriginalVegetation, Plot, VegetationKind};

/// Author a bare tile without inheriting the generated vegetation history.
#[allow(dead_code)]
pub fn clear_feature(tile: &mut Plot) {
    tile.feature = None;
    tile.original_vegetation = OriginalVegetation::Absent;
}
#[allow(dead_code)]
pub fn removed(game: &Game) -> usize {
    game.board
        .plots
        .iter()
        .filter(|p| matches!(p.original_vegetation, OriginalVegetation::Removed(_)))
        .count()
}
#[allow(dead_code)]
pub fn neutral_climate(game: &mut Game) {
    let mut original = game
        .board
        .plots
        .iter()
        .filter(|p| p.original_vegetation != OriginalVegetation::Absent)
        .count();
    // Blank-map fixtures explicitly include nine surviving original Woods.
    if original == 0 {
        for p in game
            .board
            .plots
            .iter_mut()
            .filter(|p| {
                p.city.is_none()
                    && p.district.is_none()
                    && p.improvement.is_none()
                    && p.feature.is_none()
            })
            .take(9)
        {
            p.feature = Some(Feature::Woods);
            p.original_vegetation = OriginalVegetation::Intact(VegetationKind::Woods);
            original += 1;
        }
    }
    // Add known previously cleared originals on bare synthetic plots, retaining
    // current map features. removed/(surviving+removed) lies in the neutral band.
    let loss = original.div_ceil(9);
    let mut assigned = 0;
    for p in game
        .board
        .plots
        .iter_mut()
        .filter(|p| p.original_vegetation == OriginalVegetation::Absent && p.feature.is_none())
    {
        p.original_vegetation = OriginalVegetation::Removed(VegetationKind::Woods);
        assigned += 1;
        if assigned == loss {
            break;
        }
    }
    assert_eq!(assigned, loss);
}

/// Stage enough recorded emissions for a particular stock climate threshold.
#[allow(dead_code)]
pub fn set_climate_threshold(game: &mut Game, phase: u8) {
    let actor = game
        .players
        .iter()
        .find(|(_, p)| p.kind == c6_sim::model::PlayerKind::Major)
        .unwrap()
        .0;
    let speed = match game.systems.environment.speed_percent {
        0 => 100,
        speed => i64::from(speed),
    };
    let factor = i64::from(c6_sim::environment::deforestation_percent(game));
    let threshold =
        (i64::from(game.map_size.co2_per_climate_point()) / 1000) * i64::from(phase + 1);
    let units = (threshold * 100 + factor - 1) / factor;
    let amount = ((units + 1) * 1000 * speed / 100) as i32;
    game.systems.environment.emissions.insert(actor, amount);
}

/// Process the real sea-rise event separately at each round boundary.
#[allow(dead_code)]
pub fn advance_climate_to(rules: &c6_sim::rules::Ruleset, game: &mut Game, phase: u8) {
    let actor = game
        .players
        .iter()
        .find(|(_, p)| p.kind == c6_sim::model::PlayerKind::Major)
        .unwrap()
        .0;
    let previous = game.systems.environment.emissions.get(&actor).copied();
    for expected in game.systems.environment.climate_phase + 1..=phase {
        set_climate_threshold(game, phase);
        game.turn += 1;
        c6_sim::environment::on_round(rules, game);
        assert_eq!(game.systems.environment.climate_phase, expected);
    }
    if let Some(previous) = previous {
        game.systems.environment.emissions.insert(actor, previous);
    } else {
        game.systems.environment.emissions.remove(&actor);
    }
}
