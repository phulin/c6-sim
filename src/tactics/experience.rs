//! Pure, public-rule combat experience and construction-time training bonuses.
use super::*;
#[derive(Clone, Copy, Debug)]
pub enum Experience {
    Unit {
        own_strength: i32,
        enemy_strength: i32,
        /// XP encounter category, independent of promotion damage-method matching.
        ranged: bool,
        initiated: bool,
        defeated_enemy: bool,
        /// Actual opposing player category; Free Cities are not Barbarians.
        opponent: PlayerKind,
    },
    CityAttack {
        reduced_to_zero: bool,
        already_zero: bool,
    },
    CityDefense,
}
pub fn experience_gain(rules: &Ruleset, game: &Game, id: UnitId, context: Experience) -> u32 {
    experience_gain_inner(rules, game, id, context, false)
}
/// Shared nominal encounter XP uses recipient modifiers, without treating the
/// recipient as having initiated an attack (notably Kabul's attack-only bonus).
pub fn shared_experience_gain(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    context: Experience,
) -> u32 {
    experience_gain_inner(rules, game, id, context, true)
}
fn experience_gain_inner(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    context: Experience,
    shared: bool,
) -> u32 {
    let Some(u) = game.units.get(id) else {
        return 0;
    };
    let Some(_) = game.players.get(u.owner) else {
        return 0;
    };
    let Some(d) = rules.units.get(&u.kind) else {
        return 0;
    };
    let initiated = !shared
        && matches!(
            context,
            Experience::Unit {
                initiated: true,
                ..
            } | Experience::CityAttack { .. }
        );
    if let Experience::Unit { opponent, .. } = context {
        let limited = match opponent {
            PlayerKind::Barbarian => {
                !crate::civilization::complete::full_barbarian_experience(rules, game, u.owner)
            }
            PlayerKind::FreeCities => true,
            PlayerKind::Major | PlayerKind::CityState => false,
        };
        if limited && (u.experience >= 15 || promotion_level(game, id) > 0) {
            return 1;
        }
    }
    let (base, capped) = match context {
        Experience::Unit {
            own_strength,
            enemy_strength,
            ranged,
            initiated,
            defeated_enemy,
            ..
        } => {
            let ratio = f64::from(enemy_strength.max(1)) / f64::from(own_strength.max(1));
            (
                ratio * if defeated_enemy { 2.0 } else { 1.0 }
                    + if ranged { 1.0 } else { 2.0 }
                    + if initiated { 1.0 } else { 0.0 },
                true,
            )
        }
        Experience::CityAttack {
            already_zero: true, ..
        } => (0.0, false),
        Experience::CityAttack {
            reduced_to_zero: true,
            ..
        } => (10.0, false),
        Experience::CityAttack { .. } => (3.0, false),
        Experience::CityDefense => (2.0, false),
    };
    let mut percent = 100
        + crate::setup::game_difficulty::modifiers(game, u.owner).experience
        + inherited_experience_percent(rules, game, id)
        + crate::government::abilities(rules, game, u.owner).map_or(0, |a| a.experience_percent)
        + crate::ordinary_content::active_policy_effects(rules, game, u.owner)
            .filter_map(|e| {
                if let crate::ordinary_content::PolicyEffect::Experience { class, percent } = e {
                    (class.is_none() || *class == Some(d.class)).then_some(*percent)
                } else {
                    None
                }
            })
            .sum::<i32>()
        + 50 * i32::from(crate::environment::golden_dedication(
            game,
            u.owner,
            crate::environment::Dedication::ToArms,
        ));
    if initiated {
        percent += crate::diplomacy::citystate_attack_experience_percent(game, u.owner);
    }
    if d.domain == Domain::Air {
        percent += crate::environment::air_experience_percent(game, u.owner) as i32 - 100;
    }
    let gain = (base * f64::from(percent.max(0)) / 100.0)
        .round()
        .clamp(0.0, f64::from(u32::MAX)) as u32;
    if capped { gain.min(8) } else { gain }
}
/// Training is recorded on the created unit, so losing the city/building does
/// not retroactively remove its instruction. Unique replacements use families.
pub fn training_experience_percent(rules: &Ruleset, game: &Game, city: CityId, kind: &str) -> i32 {
    let Some(d) = rules.units.get(kind) else {
        return 0;
    };
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let buildings: BTreeSet<_> = c
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| !d.pillaged)
        .flat_map(|d| d.operating_buildings())
        .map(|k| {
            rules
                .unique_content
                .get(k)
                .and_then(|u| u.replaces.as_deref())
                .unwrap_or(k)
        })
        .collect();
    match d.domain {
        Domain::Land
            if !matches!(
                d.class,
                UnitClass::Civilian
                    | UnitClass::Support
                    | UnitClass::Religious
                    | UnitClass::GiantDeathRobot
            ) =>
        {
            let specialized = if d.cavalry_training
                || matches!(
                    d.class,
                    UnitClass::LightCavalry | UnitClass::HeavyCavalry | UnitClass::Siege
                ) {
                "stable"
            } else {
                "barracks"
            };
            [specialized, "armory", "military_academy"]
                .iter()
                .filter(|k| buildings.contains(**k))
                .count() as i32
                * 25
        }
        Domain::Sea => {
            ["lighthouse", "shipyard", "seaport"]
                .iter()
                .filter(|k| buildings.contains(**k))
                .count() as i32
                * 25
        }
        Domain::Air => {
            ["hangar", "airport"]
                .iter()
                .filter(|k| buildings.contains(**k))
                .count() as i32
                * 25
        }
        _ => 0,
    }
}

/// The transferable experience modifier is one complete source, not independent
/// maxima of its construction, civilization and retired-person components.
pub fn inherited_experience_percent(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    game.units
        .get(id)
        .map_or(0, |u| u.training_experience_percent)
        + crate::civilization::complete::experience_percent(rules, game, id)
        + crate::culture::unit_retirement_bonuses(rules, game, id).2
}

/// Instruction is acquired at creation, never inferred from the current owner.
/// Keshig's definition opts in despite its ranged promotion class.
pub fn training_movement_bonus(rules: &Ruleset, game: &Game, city: CityId, kind: &str) -> i32 {
    let Some(unit) = rules.units.get(kind) else {
        return 0;
    };
    let cavalry = unit.domain == Domain::Land
        && (unit.cavalry_training
            || matches!(
                unit.class,
                UnitClass::LightCavalry | UnitClass::HeavyCavalry
            ));
    game.cities
        .get(city)
        .into_iter()
        .flat_map(|c| &c.districts)
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| d.city == city && crate::production::district_operational(d))
        .map(|d| {
            let naval = if unit.domain == Domain::Sea {
                rules
                    .districts
                    .get(&d.kind)
                    .map_or(0, |def| def.naval_training_movement)
            } else {
                0
            };
            let mounted = if cavalry {
                d.operating_buildings()
                    .filter_map(|key| rules.buildings.get(key))
                    .map(|def| def.cavalry_training_movement)
                    .max()
                    .unwrap_or(0)
            } else {
                0
            };
            naval.max(mounted)
        })
        .max()
        .unwrap_or(0)
}
