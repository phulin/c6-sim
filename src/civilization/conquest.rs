//! Military capture rewards in the independent public-description rules profile.
use super::traits::{Trait, has};
use crate::{
    ids::*,
    model::Game,
    rules::{Domain, Ruleset, UnitClass},
    tactics::{self, Formation},
};

/// Called once by a successful military conquest, after ownership changes.
/// Isibongo advances exactly one formation tier, even when both tiers are unlocked.
/// Peaceful transfers and capture disposition decisions do not call this hook.
pub(crate) fn on_military_city_capture(
    rules: &Ruleset,
    game: &mut Game,
    captor: UnitId,
    city: CityId,
) {
    let Some(unit) = game.units.get(captor) else {
        return;
    };
    let Some(player) = game.players.get(unit.owner) else {
        return;
    };
    let Some(def) = rules.units.get(unit.kind.as_str()) else {
        return;
    };
    if unit.hp <= 0
        || game.cities.get(city).is_none_or(|c| c.owner != unit.owner)
        || !has(rules, player, Trait::Isibongo)
        || def.melee <= 0
        || !matches!(def.domain, Domain::Land | Domain::Sea)
        || matches!(
            def.class,
            UnitClass::Civilian
                | UnitClass::Religious
                | UnitClass::Support
                | UnitClass::GiantDeathRobot
        )
    {
        return;
    }
    let next = match tactics::formation(game, captor) {
        1 => Formation::CorpsOrFleet,
        2 => Formation::ArmyOrArmada,
        _ => return,
    };
    let civic =
        super::complete::formation_civic(rules, player, def.domain == Domain::Sea, next.size());
    if player.civics.contains(&civic) {
        tactics::grant_formation(rules, game, captor, next)
            .expect("eligible military capture formation");
    }
}
