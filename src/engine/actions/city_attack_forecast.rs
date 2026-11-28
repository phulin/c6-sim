use super::physical_attack_strength;
use crate::{
    content::STOCK_RULESET_ID,
    engine::AttackTarget,
    fortifications::{self, Damage, FortifiedSiteId},
    ids::{CityId, UnitId},
    model::Game,
    query,
    rules::{AttackMode, Domain, FormationClass, Ruleset},
    tactics::{self, CombatContext, CombatDamageRoll, StockRawCombatStrengths},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CityAttackForecast {
    pub(crate) mode: AttackMode,
    /// Largest of the two raw damage deltas against the City Center.
    pub(crate) target_damage: i32,
    /// Raw retaliation within the initiating combat.
    pub(crate) self_damage: i32,
    /// Damage from a separate City Center ranged strike.
    pub(crate) reverse_strike_damage: i32,
}

const FORECAST_BASE_DAMAGE: u32 = 30;

/// Deterministic stock forecast for an ordinary land attack on an unwalled City
/// Center. It evaluates the unit's current position, regardless of whether the
/// attack will require movement or can be issued this turn.
pub(crate) fn city_attack_forecast(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    city: CityId,
) -> Result<CityAttackForecast, &'static str> {
    if rules.id != STOCK_RULESET_ID {
        return Err("City Assault attack forecast requires stock rules");
    }
    let attacker = game.units.get(id).ok_or("attacker has no plot")?;
    if attacker.hp <= 0 || game.board.get(attacker.plot).is_none() {
        return Err("attacker must be alive and placed");
    }
    let definition = rules
        .units
        .get_kind(&attacker.kind)
        .ok_or("unknown attacker kind")?;
    if definition.domain != Domain::Land
        || definition.formation_class() != FormationClass::LandCombat
        || definition.attack_modes.is_empty()
    {
        return Err("City Assault attack forecast requires an ordinary land combat unit");
    }
    let stats = query::unit_stats(rules, game, id).ok_or("unknown attacker owner")?;
    let raw = tactics::stock_raw_combat_strengths(rules, game, id, attacker, definition);
    if !raw.is_combat() {
        return Err("attacker has no physical combat strength");
    }
    let site = fortifications::site(rules, game, FortifiedSiteId::City(city))
        .ok_or("target City Center does not exist")?;
    if game.board.get(site.plot).is_none() || game.players.get(site.owner).is_none() {
        return Err("target City Center must be placed and have an owner");
    }
    if !query::at_war(game, attacker.owner, site.owner) {
        return Err("target City Center must belong to a wartime enemy");
    }
    if site.capacity != 0 {
        return Err("City Assault attack forecast requires an unwalled City Center");
    }

    let mode = forecast_mode(raw);
    let context = CombatContext {
        opponent: Some(AttackTarget::City(city)),
        attacking: true,
        method: mode.into(),
        from: attacker.plot,
        to: site.plot,
    };
    let attack = physical_attack_strength(rules, game, id, &stats, &context, site.owner).into();
    let defense = tactics::city_defense_in_combat(rules, game, city, id, &context);
    let melee = mode == AttackMode::Melee;
    let mut plan = fortifications::plan_rolled_damage(
        rules,
        game,
        site,
        Some((attacker.owner, context.method)),
        Damage {
            inner_amount: Some(CombatDamageRoll::from_fixed_strengths(
                attack,
                defense,
                FORECAST_BASE_DAMAGE,
            )),
            wall_amount: None,
            wall_percent: 0,
            bypass: false,
            full_inner: false,
            melee,
        },
    );
    let mut retaliation = 0;
    if melee {
        retaliation = CombatDamageRoll::from_fixed_strengths(defense, attack, FORECAST_BASE_DAMAGE)
            .against_unit();
        plan.resolve_mutual_lethality(attacker.hp, &mut retaliation);
    }
    Ok(CityAttackForecast {
        mode,
        // Zero Outer Defense damage wins over any signed Garrison recovery.
        target_damage: plan.raw_inner_damage().max(0),
        self_damage: retaliation,
        reverse_strike_damage: 0,
    })
}

fn forecast_mode(raw: StockRawCombatStrengths) -> AttackMode {
    if raw.ranged > raw.melee && raw.ranged > raw.bombard {
        AttackMode::Ranged
    } else if raw.bombard > raw.melee && raw.bombard > raw.ranged {
        AttackMode::Bombard
    } else {
        AttackMode::Melee
    }
}

#[cfg(test)]
mod tests;
