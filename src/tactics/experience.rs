//! Unit experience progression, combat awards and construction-time training bonuses.
use super::*;
use crate::model::DistrictKind;
#[derive(Clone, Copy, Debug)]
pub enum Experience {
    Unit {
        /// Pre-encounter strength for the selected attack method or melee defense.
        own_strength: i32,
        enemy_strength: i32,
        /// XP encounter category, independent of promotion damage-method matching.
        ranged: bool,
        initiated: bool,
        defeated_enemy: bool,
        /// The opposing unit's player category.
        opponent: PlayerKind,
    },
    CityAttack {
        /// The melee attack ended with no Garrison Health.
        reduced_to_zero: bool,
        /// A non-melee attack started with no Garrison Health.
        already_zero: bool,
        opponent: PlayerKind,
    },
    CityDefense,
}

pub(crate) fn unit_experience_strength(
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: &crate::rules::UnitDef,
    method: AttackMethod,
) -> i32 {
    let base = match method {
        AttackMethod::Melee => crate::query::unit_base_melee_defense(game, unit, definition),
        AttackMethod::Ranged => definition.ranged,
        AttackMethod::Bombard => definition.bombard,
        _ => unreachable!("ordinary combat experience uses a unit attack method"),
    };
    if base <= 0 {
        return base;
    }
    base.saturating_add(formation_base_strength(game, id))
}

fn experience_room(game: &Game, id: UnitId, unit: &Unit) -> u32 {
    if unit.promotion_ready || free_promotion_count(game, id) > 0 {
        return 0;
    }
    experience_threshold(game, promotion_level(game, id)).saturating_sub(unit.experience)
}

/// Effect magnitude of a single grant. Unit state stores total effect magnitudes.
pub(super) fn stock_ability_grant(ability: PermanentUnitAbility) -> i32 {
    use PermanentUnitAbility::*;
    match ability {
        OrduMovement | RoyalNavyDockyardMovement => 1,
        ToquiFoundedCityExperience => 10,
        ToquiConqueredCityExperience => 30,
        AirportExperience | LaskarinaBouboulinaExperience => 50,
        JohnMonashExperience => 75,
        SergeyGorshkovExperience | VijayaWimalaratneExperience => 100,
        ClancyFernandoExperience => 200,
        BarracksExperience
        | BasilikoiPaidesExperience
        | StableExperience
        | ArmoryExperience
        | MilitaryAcademyExperience
        | LighthouseExperience
        | ShipyardExperience
        | SeaportExperience
        | HangarExperience
        | OrduExperience
        | HimeriosExperience
        | TimurExperience => 25,
    }
}

/// Award ordinary XP up to the next promotion and return the amount earned.
/// Legacy totals above that threshold remain intact.
pub(crate) fn award_experience(game: &mut Game, id: UnitId, amount: u32) -> u32 {
    let Some(unit) = game.units.get(id).filter(|unit| unit.hp > 0 && amount > 0) else {
        return 0;
    };
    let gain = amount.min(experience_room(game, id, unit));
    game.units.get_mut(id).unwrap().experience += gain;
    gain
}

/// Fill the current XP interval for an eligible unit.
pub(crate) fn award_experience_to_next_promotion(rules: &Ruleset, game: &mut Game, id: UnitId) {
    if game
        .units
        .get(id)
        .and_then(|unit| experience_unit_definition(rules, game, unit))
        .is_some()
    {
        award_experience(game, id, u32::MAX);
    }
}

/// A unit's starting promotion ability and the Level 3 Military Alliance share this XP interval.
pub(crate) fn award_stock_unit_creation_experience(rules: &Ruleset, game: &mut Game, id: UnitId) {
    if rules.id != crate::content::STOCK_RULESET_ID {
        return;
    }
    let unit = game
        .units
        .get(id)
        .map(|unit| (unit.owner, unit.kind.as_str()))
        .or_else(|| {
            game.units
                .unplaced(id)
                .map(|unit| (unit.owner, unit.kind.as_str()))
        });
    if unit.is_some_and(|(owner, kind)| {
        crate::civilization::complete::unit_starts_with_promotion(kind)
            || (kind == "spy" && crate::civilization::complete::spy_initial_level(game, owner) > 0)
            || crate::diplomacy::alliance_free_promotion(game, owner)
    }) {
        award_registered_unit_experience(rules, game, id);
    }
}

/// Embrasure fills the same interval after the city finishes training.
pub(crate) fn award_stock_city_training_experience(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    id: UnitId,
) {
    if crate::diplomacy::trained_unit_experience(game, city) > 0 {
        award_registered_unit_experience(rules, game, id);
    }
}

fn award_registered_unit_experience(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let unplaced = game.units.unplaced(id);
    let spy_owner = game
        .units
        .get(id)
        .filter(|unit| unit.kind == "spy" && unit.hp > 0)
        .map(|unit| unit.owner)
        .or_else(|| {
            unplaced
                .filter(|unit| unit.kind == "spy")
                .map(|unit| unit.owner)
        });
    if let Some(owner) = spy_owner {
        crate::espionage::award_promotion_experience(rules, game, owner, id);
    } else if let Some(unit) = unplaced {
        if experience_unit_definition_for(rules, game, unit.owner, &unit.kind).is_some()
            && unit.training.promotion_progress.is_none()
        {
            let experience = experience_threshold(game, 0);
            game.units
                .unplaced_mut(id)
                .unwrap()
                .training
                .promotion_progress = Some(UnplacedPromotionProgress {
                experience,
                ..Default::default()
            });
        }
    } else {
        award_experience_to_next_promotion(rules, game, id);
    }
}

fn experience_unit_definition<'a>(
    rules: &'a Ruleset,
    game: &Game,
    unit: &Unit,
) -> Option<&'a UnitDef> {
    if unit.hp <= 0 {
        return None;
    }
    experience_unit_definition_for(rules, game, unit.owner, &unit.kind)
}

fn experience_unit_definition_for<'a>(
    rules: &'a Ruleset,
    game: &Game,
    owner: PlayerId,
    kind: &UnitKind,
) -> Option<&'a UnitDef> {
    if game
        .players
        .get(owner)
        .is_none_or(|player| player.kind == PlayerKind::Barbarian)
    {
        return None;
    }
    rules.units.get_kind(kind).filter(|definition| {
        !matches!(
            definition.class,
            UnitClass::Civilian
                | UnitClass::Religious
                | UnitClass::Support
                | UnitClass::GiantDeathRobot
        )
    })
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
    let Some(d) = experience_unit_definition(rules, game, u) else {
        return 0;
    };
    if matches!(
        context,
        Experience::Unit {
            initiated: false,
            ..
        } | Experience::CityDefense
    ) && ![
        AttackMethod::Melee,
        AttackMethod::Ranged,
        AttackMethod::Bombard,
    ]
    .into_iter()
    .any(|method| unit_experience_strength(game, id, u, d, method) > 0)
    {
        return 0;
    }
    let initiated = !shared
        && matches!(
            context,
            Experience::Unit {
                initiated: true,
                ..
            } | Experience::CityAttack { .. }
        );
    let (base, capped) = match context {
        Experience::Unit {
            own_strength,
            enemy_strength,
            ranged,
            initiated,
            defeated_enemy,
            opponent,
        } => {
            let limited = match opponent {
                PlayerKind::Barbarian => {
                    !crate::civilization::complete::full_barbarian_experience(rules, game, u.owner)
                }
                PlayerKind::FreeCities => true,
                PlayerKind::Major | PlayerKind::CityState => false,
            };
            if limited && promotion_level(game, id) > 0 {
                return 1;
            }
            if own_strength <= 0 || enemy_strength <= 0 {
                return 0;
            }
            let ratio =
                (1 + u64::from(defeated_enemy)) * enemy_strength as u64 * 256 / own_strength as u64;
            (
                ratio.div_ceil(256) + if ranged { 1 } else { 2 } + u64::from(initiated),
                true,
            )
        }
        Experience::CityAttack {
            already_zero: true, ..
        } => (0, false),
        Experience::CityAttack {
            opponent: PlayerKind::FreeCities,
            ..
        } if promotion_level(game, id) > 0 => (1, false),
        Experience::CityAttack {
            reduced_to_zero: true,
            ..
        } => (10, false),
        Experience::CityAttack { .. } => (3, false),
        Experience::CityDefense => return 2.min(room),
    };
    let mut multiplier = general_experience_multiplier(rules, game, id, u, d);
    if initiated {
        multiplier += experience_percent_q8(crate::diplomacy::citystate_attack_experience_percent(
            game, u.owner,
        ) as f32);
    }
    let gain = (u128::from(base) * multiplier.max(0) as u128).div_ceil(256);
    let limit = if capped { room.min(8) } else { room };
    gain.min(u128::from(limit)) as u32
}

fn experience_percent_q8(percent: f32) -> i128 {
    (percent * (0.01_f32 * 256.0)).floor() as i128
}

fn general_experience_multiplier(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: &UnitDef,
) -> i128 {
    use crate::ordinary_content::{PolicyEffect, active_policy_effects};

    let q8 = |percent: i32| experience_percent_q8(percent as f32);
    let owner = unit.owner;
    let government = crate::government::abilities(rules, game, owner);
    let policy_modifiers = active_policy_effects(rules, game, owner)
        .filter_map(|effect| match effect {
            PolicyEffect::Experience { class, percent }
                if class.is_none() || *class == Some(definition.class) =>
            {
                Some(q8(*percent))
            }
            _ => None,
        })
        .sum::<i128>();
    let dedication = if definition.domain == Domain::Air {
        q8(crate::environment::air_experience_percent(game, owner) as i32 - 100)
    } else {
        0
    };
    let unit_modifiers = if rules.id == crate::content::STOCK_RULESET_ID {
        use crate::model::PermanentAbilityEffect;

        let named_modifiers = unit
            .permanent_abilities
            .iter()
            .filter(|(ability, _)| {
                ability.effect() != PermanentAbilityEffect::TrainingMovement
                    && ability.eligible_for(unit.kind.as_str(), definition)
            })
            .map(|(_, &percent)| q8(percent))
            .sum::<i128>();
        let retirement = game
            .systems
            .culture
            .people_effects
            .unit_experience_percent
            .get(&id)
            .copied()
            .unwrap_or(0);
        i128::from(unit.upgrade_experience_modifier_q8)
            + experience_percent_q8(unit.training_experience_percent as f32)
            + q8(retirement)
            + named_modifiers
    } else {
        q8(unit.training_experience_bonus())
            + q8(crate::culture::unit_retirement_bonuses(rules, game, id).2)
    };

    256 + q8(crate::setup::game_difficulty::modifiers(game, owner).experience)
        + q8(crate::civilization::complete::experience_percent(
            rules, game, id,
        ))
        + q8(government.map_or(0, |abilities| abilities.experience_percent))
        + policy_modifiers
        + dedication
        + unit_modifiers
}

/// The stock replacement adds the predecessor multiplier's whole part as a percentage.
pub(crate) fn stock_upgrade_experience_modifier(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
) -> u64 {
    let definition = &rules.units[unit.kind.as_str()];
    let multiplier = general_experience_multiplier(rules, game, id, unit, definition);
    experience_percent_q8((multiplier.max(0) >> 8) as f32) as u64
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
    let training = training_experience_instruction(rules, game, city, kind);
    let unit = game.units.get_mut(id).unwrap();
    unit.permanent_abilities
        .extend(training.permanent_abilities);
    unit.training_experience_percent = unit
        .training_experience_percent
        .saturating_add(training.experience_percent);
}

fn training_experience_instruction(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    kind: &str,
) -> UnitTraining {
    let sources = crate::modifier::building_training_experience_sources(rules, game, city, kind);
    let mut training = UnitTraining::default();
    let mut total = 0;
    let mut named_total = 0;
    for source in sources {
        total += source.total;
        if let Some((ability, amount)) = source.ability {
            training.permanent_abilities.insert(ability, amount);
            named_total += i64::from(amount);
        }
    }
    training.experience_percent =
        total.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) - named_total;
    training
}

pub(crate) fn completed_unit_training(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    kind: &str,
) -> UnitTraining {
    let mut training = training_experience_instruction(rules, game, city, kind);
    let (movement, ability) = training_movement_instruction(rules, game, city, kind);
    training.movement_bonus = movement;
    if let Some((ability, amount)) = ability {
        training.permanent_abilities.insert(ability, amount);
        training.movement_bonus -= amount;
    }
    training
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
                    .get(d.kind)
                    .map_or(0, |def| def.naval_training_movement);
                if d.kind == DistrictKind::RoyalNavyDockyard && bonus > 0 {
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
