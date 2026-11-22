//! Shared city strength queries; historical army strength survives unit loss.
use super::*;
use crate::rules::UnitDef;

pub fn formation_base_strength(game: &Game, id: UnitId) -> i32 {
    match formation(game, id) {
        2 => 10,
        3 => 17,
        _ => 0,
    }
}
fn base_melee(game: &Game, id: UnitId, u: &Unit, def: &UnitDef) -> i32 {
    crate::diplomacy::unit_melee_override(game, &u.kind, u.owner).unwrap_or(def.melee)
        + formation_base_strength(game, id)
}

fn owned_non_air_units<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
) -> impl Iterator<Item = (UnitId, &'a Unit, &'a UnitDef)> {
    game.players
        .get(owner)
        .into_iter()
        .flat_map(|player| player.units.iter().copied())
        .filter_map(move |id| {
            let unit = game.units.get(id).filter(|unit| unit.owner == owner)?;
            let def = rules
                .units
                .get(unit.kind.as_str())
                .filter(|def| def.domain != Domain::Air)?;
            Some((id, unit, def))
        })
}

pub(crate) fn historical_district_base_strength(game: &Game, city: &City) -> i32 {
    let owner = if game
        .players
        .get(city.owner)
        .is_some_and(|p| p.kind == PlayerKind::FreeCities)
    {
        city.founder
    } else {
        city.owner
    };
    game.systems
        .tactics
        .strongest_melee
        .get(&owner)
        .copied()
        .unwrap_or(0)
        .saturating_sub(10)
}

pub(crate) fn garrisoned_district_base_strength(
    rules: &Ruleset,
    game: &Game,
    city: &City,
    plot: PlotId,
) -> i32 {
    let garrison = owned_non_air_units(rules, game, city.owner)
        .filter(|(_, unit, _)| {
            unit.plot == plot && unit.hp > 0 && !unit.embarked && military(rules, unit)
        })
        .map(|(id, unit, def)| (id, unit, base_melee(game, id, unit, def)))
        .reduce(|best, candidate| {
            if candidate.2 > best.2 {
                candidate
            } else {
                best
            }
        })
        .map_or(0, |(id, unit, strength)| {
            strength - crate::query::unit_injury_penalty(rules, game, id, unit)
        });
    historical_district_base_strength(game, city).max(garrison)
}

fn city_damage_penalty(hp: i32) -> i32 {
    // Round to the nearest strength point per 10% of the 200 garrison HP lost.
    (200 - hp.clamp(0, 200) + 10) / 20
}

pub fn city_defense_strength(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(p) = game.players.get(c.owner) else {
        return 0;
    };
    let baseline = garrisoned_district_base_strength(rules, game, c, c.plot);
    let districts = c
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| crate::production::district_operational(d))
        .filter(|d| {
            !matches!(
                rules
                    .unique_content
                    .get(d.kind.as_str())
                    .and_then(|u| u.replaces.as_deref())
                    .unwrap_or(&d.kind),
                "city_center" | "preserve" | "aqueduct" | "canal" | "dam"
            )
        })
        .count() as i32;
    let wall_bonus = if crate::fortifications::city_remaining(rules, game, city) > 0 {
        3 * c
            .districts
            .iter()
            .filter_map(|id| game.districts.get(*id))
            .flat_map(District::operating_buildings)
            .map(|k| {
                rules
                    .unique_content
                    .get(k)
                    .and_then(|u| u.replaces.as_deref())
                    .unwrap_or(k)
            })
            .filter(|k| matches!(*k, "ancient_walls" | "medieval_walls" | "renaissance_walls"))
            .count() as i32
    } else {
        0
    };
    let envoy_bonus = if p.kind == PlayerKind::CityState {
        crate::systems::suzerain(game, c.owner)
            .and_then(|id| game.players.get(id))
            .and_then(|p| p.envoys.get(&c.owner))
            .copied()
            .unwrap_or(0) as i32
    } else {
        0
    };
    let policy = crate::modifier::city_policy_defense_strength(rules, game, city);
    (baseline
        + wall_bonus
        + 2 * districts
        + 3 * i32::from(game.board.get(c.plot).is_some_and(|t| t.hills))
        + 3 * i32::from(crate::capital::has_palace(game, city))
        + crate::diplomacy::combat_bonus(game, city)
        + envoy_bonus
        + policy
        - city_damage_penalty(c.hp))
    .max(1)
}
pub fn city_ranged_strength(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    uninjured_city_ranged_strength(rules, game, city, c.owner) - city_damage_penalty(c.hp)
}

pub(super) fn uninjured_city_ranged_strength(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    owner: PlayerId,
) -> i32 {
    let current = owned_non_air_units(rules, game, owner)
        .filter(|(_, _, d)| d.ranged > 0)
        .map(|(id, _, d)| d.ranged + formation_base_strength(game, id))
        .max()
        .unwrap_or(0);
    let strongest = current
        .max(
            game.systems
                .tactics
                .strongest_ranged
                .get(&owner)
                .copied()
                .unwrap_or(0),
        )
        .max(3);
    strongest + crate::modifier::city_policy_ranged_strike_strength(rules, game, city)
}
pub fn record_unit_strength(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let Some(u) = game.units.get(id) else { return };
    let Some(d) = rules.units.get(u.kind.as_str()) else {
        return;
    };
    if !crate::formation_production::eligible(d) {
        return;
    }
    let owner = u.owner;
    let melee = base_melee(game, id, u, d);
    let ranged = if d.ranged > 0 {
        d.ranged + formation_base_strength(game, id)
    } else {
        0
    };
    let entry = game
        .systems
        .tactics
        .strongest_melee
        .entry(owner)
        .or_default();
    *entry = (*entry).max(melee);
    if ranged > 0 {
        let entry = game
            .systems
            .tactics
            .strongest_ranged
            .entry(owner)
            .or_default();
        *entry = (*entry).max(ranged);
    }
}
