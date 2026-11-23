//! Pure allowance assignment at activation and fresh deployment. These conditions
//! never enter continuous unit statistics or refund movement on entering a tile.
use crate::{
    MovementPoints,
    ids::UnitId,
    model::{Feature, Game, Terrain},
    rules::{Domain, Ruleset, StartMovementCondition},
};

pub(crate) fn individual_allowance(rules: &Ruleset, game: &Game, id: UnitId) -> MovementPoints {
    let Some(unit) = game.units.get(id) else {
        return MovementPoints::ZERO;
    };
    let Some(definition) = rules.units.get(unit.kind.as_str()) else {
        return MovementPoints::ZERO;
    };
    let conditional = definition.start_movement_bonus.filter(|bonus| {
        !unit.embarked
            && game.board.get(unit.plot).is_some_and(|tile| {
                match bonus.condition {
                    StartMovementCondition::CoastalWaters => {
                        definition.domain == Domain::Sea && tile.terrain == Terrain::Coast
                    }
                    StartMovementCondition::OpenTerrain
                    | StartMovementCondition::EnemyTerritory => {
                        // Tactical land conditions remain unavailable to sea
                        // units, embarked transport, and impassable land.
                        definition.domain == Domain::Land
                            && !matches!(
                                tile.terrain,
                                Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                            )
                            && match bonus.condition {
                                StartMovementCondition::OpenTerrain => {
                                    !tile.hills
                                        && !matches!(
                                            tile.feature,
                                            Some(
                                                Feature::Woods
                                                    | Feature::Rainforest
                                                    | Feature::Marsh
                                            )
                                        )
                                }
                                StartMovementCondition::EnemyTerritory => {
                                    tile.owner.is_some_and(|owner| {
                                        owner != unit.owner
                                            && crate::systems::is_at_war(game, unit.owner, owner)
                                    })
                                }
                                StartMovementCondition::CoastalWaters => unreachable!(),
                            }
                    }
                }
            })
    });
    crate::query::unescorted_unit_stats(rules, game, id)
        .map_or(MovementPoints::ZERO, |stats| stats.movement)
        .with_whole_bonus(conditional.map_or(0, |bonus| bonus.amount))
        .with_whole_bonus(crate::ordinary_content::turn_start_movement_bonus(
            rules, game, id,
        ))
}

/// Assign a fresh activation/deployment allowance, respecting formation pace
/// and installed mobility sharing. Does not read spent/historical budgets.
/// Call only at readiness boundaries; movement keeps `movement_start` unchanged.
pub fn movement_allowance(rules: &Ruleset, game: &Game, id: UnitId) -> MovementPoints {
    crate::tactics::escort_movement_allowance(
        rules,
        game,
        id,
        individual_allowance(rules, game, id),
        |member| individual_allowance(rules, game, member),
    )
}

/// The stock game assigns each formation member its own activation budget.
pub(crate) fn stored_allowance(rules: &Ruleset, game: &Game, id: UnitId) -> MovementPoints {
    if rules.id == crate::content::STOCK_RULESET_ID {
        individual_allowance(rules, game, id)
    } else {
        movement_allowance(rules, game, id)
    }
}
