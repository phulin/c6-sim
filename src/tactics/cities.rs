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
                .get(&unit.kind)
                .filter(|def| def.domain != Domain::Air)?;
            Some((id, unit, def))
        })
}

pub(crate) fn empire_melee_baseline(rules: &Ruleset, game: &Game, owner: PlayerId) -> i32 {
    owned_non_air_units(rules, game, owner)
        .map(|(id, u, d)| base_melee(game, id, u, d))
        .max()
        .unwrap_or(0)
        .max(
            game.systems
                .tactics
                .strongest_melee
                .get(&owner)
                .copied()
                .unwrap_or(0),
        )
}
pub fn city_defense_strength(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(p) = game.players.get(c.owner) else {
        return 0;
    };
    let (mut current, mut garrison) = (0, 0);
    for (id, u, d) in owned_non_air_units(rules, game, c.owner) {
        let strength = base_melee(game, id, u, d);
        current = current.max(strength);
        if u.plot == c.plot && !u.embarked {
            garrison = garrison.max(strength);
        }
    }
    let strongest = current.max(
        game.systems
            .tactics
            .strongest_melee
            .get(&c.owner)
            .copied()
            .unwrap_or(0),
    );
    let districts = c
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| crate::production::district_operational(d))
        .filter(|d| {
            !matches!(
                rules
                    .unique_content
                    .get(&d.kind)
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
    let policy: i32 = crate::ordinary_content::active_policy_effects(rules, game, c.owner)
        .filter_map(|e| {
            if let crate::ordinary_content::PolicyEffect::CityDefense(n) = e {
                Some(n)
            } else {
                None
            }
        })
        .sum();
    ((strongest - 10).max(garrison)
        + wall_bonus
        + 2 * districts
        + 3 * i32::from(game.board.get(c.plot).is_some_and(|t| t.hills))
        + 3 * i32::from(crate::capital::has_palace(game, city))
        + crate::diplomacy::combat_bonus(game, city)
        + envoy_bonus
        + policy
        - (200 - c.hp).max(0) / 20)
        .max(1)
}
pub fn city_ranged_strength(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let current = owned_non_air_units(rules, game, c.owner)
        .filter(|(_, _, d)| d.ranged > 0)
        .map(|(id, _, d)| d.ranged + formation_base_strength(game, id))
        .max()
        .unwrap_or(0);
    let strongest = current
        .max(
            game.systems
                .tactics
                .strongest_ranged
                .get(&c.owner)
                .copied()
                .unwrap_or(0),
        )
        .max(3);
    strongest
        + crate::ordinary_content::active_policy_effects(rules, game, c.owner)
            .filter_map(|e| {
                if let crate::ordinary_content::PolicyEffect::CityRanged(n) = e {
                    Some(n)
                } else {
                    None
                }
            })
            .sum::<i32>()
}
pub fn record_unit_strength(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let Some(u) = game.units.get(id) else { return };
    let Some(d) = rules.units.get(&u.kind) else {
        return;
    };
    if d.domain == Domain::Air {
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
