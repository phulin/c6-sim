//! Unit experience progression, combat awards and construction-time training bonuses.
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
fn experience_room(game: &Game, id: UnitId, unit: &Unit) -> u32 {
    if unit.promotion_ready || free_promotion_count(game, id) > 0 {
        return 0;
    }
    experience_required_at_speed(
        promotion_level(game, id) as usize,
        crate::environment::speed_percent(game),
    )
    .saturating_sub(unit.experience)
}

/// Award ordinary XP up to the next promotion and return the amount earned.
/// Legacy totals above that threshold remain intact.
pub(crate) fn award_experience(game: &mut Game, id: UnitId, amount: u32) -> u32 {
    if amount == 0 {
        return 0;
    }
    let Some(unit) = game.units.get(id) else {
        return 0;
    };
    let gain = amount.min(experience_room(game, id, unit));
    game.units.get_mut(id).unwrap().experience += gain;
    gain
}

/// Estimate the XP actually earned by this unit in a combat encounter.
pub fn experience_gain(rules: &Ruleset, game: &Game, id: UnitId, context: Experience) -> u32 {
    experience_gain_inner(rules, game, id, context, false)
}
/// Shared encounter XP uses the recipient's modifiers and promotion progress,
/// without treating the recipient as the attacker for attack-only bonuses.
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
    let room = experience_room(game, id, u);
    if room == 0 {
        return 0;
    }
    let Some(_) = game.players.get(u.owner) else {
        return 0;
    };
    let Some(d) = rules.units.get(u.kind.as_str()) else {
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
        let first_threshold =
            experience_required_at_speed(0, crate::environment::speed_percent(game));
        if limited && (u.experience >= first_threshold || promotion_level(game, id) > 0) {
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
        + i64::from(crate::setup::game_difficulty::modifiers(game, u.owner).experience)
        + i64::from(inherited_experience_percent(rules, game, id))
        + crate::government::abilities(rules, game, u.owner)
            .map_or(0, |a| i64::from(a.experience_percent))
        + crate::ordinary_content::active_policy_effects(rules, game, u.owner)
            .filter_map(|e| {
                if let crate::ordinary_content::PolicyEffect::Experience { class, percent } = e {
                    (class.is_none() || *class == Some(d.class)).then_some(i64::from(*percent))
                } else {
                    None
                }
            })
            .sum::<i64>()
        + 50 * i64::from(crate::environment::golden_dedication(
            game,
            u.owner,
            crate::environment::Dedication::ToArms,
        ));
    if initiated {
        percent += i64::from(crate::diplomacy::citystate_attack_experience_percent(
            game, u.owner,
        ));
    }
    if d.domain == Domain::Air {
        percent += i64::from(crate::environment::air_experience_percent(game, u.owner)) - 100;
    }
    let gain = (base * percent.max(0) as f64 / 100.0)
        .round()
        .clamp(0.0, f64::from(u32::MAX)) as u32;
    let gain = if capped { gain.min(8) } else { gain };
    gain.min(room)
}

#[derive(Clone, Copy)]
pub(crate) enum ReconDiscovery {
    NaturalWonder,
    TribalVillage,
}

/// Award guaranteed exploration XP using the policies that apply to the discovery.
pub(crate) fn award_recon_discovery_experience(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    discovery: ReconDiscovery,
) {
    use crate::ordinary_content::{PolicyEffect, active_policy_effects};

    let Some(unit) = game.units.get(id) else {
        return;
    };
    if !rules
        .units
        .get(unit.kind.as_str())
        .is_some_and(|def| def.class == UnitClass::Recon)
    {
        return;
    }
    let base = match discovery {
        ReconDiscovery::NaturalWonder => 10,
        ReconDiscovery::TribalVillage => 5,
    };
    let percent = active_policy_effects(rules, game, unit.owner)
        .filter_map(|effect| match (discovery, effect) {
            (
                ReconDiscovery::NaturalWonder,
                PolicyEffect::NaturalWonderDiscoveryExperiencePercent(percent),
            )
            | (
                ReconDiscovery::TribalVillage,
                PolicyEffect::Experience {
                    class: Some(UnitClass::Recon),
                    percent,
                },
            ) => Some(i64::from(*percent)),
            _ => None,
        })
        .sum::<i64>();
    let amount = base * (100 + percent).max(0) / 100;
    award_experience(game, id, amount.min(i64::from(u32::MAX)) as u32);
}

/// Experience instruction from operating buildings is recorded on the trained unit.
pub fn training_experience_percent(rules: &Ruleset, game: &Game, city: CityId, kind: &str) -> i32 {
    let total = crate::modifier::building_training_experience_sources(rules, game, city, kind)
        .into_iter()
        .map(|source| source.total)
        .sum::<i64>();
    total.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

pub(crate) fn record_training_experience(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    id: UnitId,
) {
    let kind = game.units.get(id).unwrap().kind.as_str();
    let sources = crate::modifier::building_training_experience_sources(rules, game, city, kind);
    let unit = game.units.get_mut(id).unwrap();
    let mut total = 0;
    let mut named_total = 0;
    for source in sources {
        total += source.total;
        if let Some((ability, amount)) = source.ability {
            unit.permanent_abilities.insert(ability, amount);
            named_total += i64::from(amount);
        }
    }
    let residual = total.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) - named_total;
    unit.training_experience_percent = unit.training_experience_percent.saturating_add(residual);
}

/// Experience modifiers retained by an individual unit.
pub fn inherited_experience_percent(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let training = game
        .units
        .get(id)
        .map_or(0, |u| i64::from(u.training_experience_bonus()));
    let civilization = i64::from(crate::civilization::complete::experience_percent(
        rules, game, id,
    ));
    let retirement = i64::from(crate::culture::unit_retirement_bonuses(rules, game, id).2);
    (training + civilization + retirement).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Instruction is acquired at creation, never inferred from the current owner.
/// Keshig's definition opts in despite its ranged promotion class.
pub fn training_movement_bonus(rules: &Ruleset, game: &Game, city: CityId, kind: &str) -> i32 {
    training_movement_instruction(rules, game, city, kind).0
}

pub(crate) fn training_movement_instruction(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    kind: &str,
) -> (i32, Option<(PermanentUnitAbility, i32)>) {
    let Some(unit) = rules.units.get(kind) else {
        return (0, None);
    };
    let cavalry = unit.domain == Domain::Land
        && (unit.cavalry_training
            || matches!(
                unit.class,
                UnitClass::LightCavalry | UnitClass::HeavyCavalry
            ));
    let mut named = None;
    let total = game
        .cities
        .get(city)
        .into_iter()
        .flat_map(|c| &c.districts)
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| d.city == city && crate::production::district_operational(d))
        .map(|d| {
            let naval = if unit.domain == Domain::Sea {
                let bonus = rules
                    .districts
                    .get(d.kind.as_str())
                    .map_or(0, |def| def.naval_training_movement);
                if d.kind == "royal_navy_dockyard" && bonus > 0 {
                    named = Some((PermanentUnitAbility::RoyalNavyDockyardMovement, bonus));
                }
                bonus
            } else {
                0
            };
            let mounted = if cavalry {
                d.operating_buildings()
                    .filter_map(|key| rules.buildings.get(key).map(|def| (key, def)))
                    .map(|(key, def)| {
                        let bonus = def.cavalry_training_movement;
                        if key == "ordu" && bonus > 0 {
                            named = Some((PermanentUnitAbility::OrduMovement, bonus));
                        }
                        bonus
                    })
                    .max()
                    .unwrap_or(0)
            } else {
                0
            };
            naval.max(mounted)
        })
        .max()
        .unwrap_or(0);
    (total, named)
}
