//! Concrete Congress queries and immediate callbacks; every effect has a typed consumer.
use super::*;
use crate::model::GovernmentKind;
fn laws(game: &Game, resolution: Resolution) -> impl Iterator<Item = &Enactment> {
    game.systems
        .congress
        .active
        .iter()
        .filter(move |e| e.resolution == resolution && e.expires > game.turn)
}
fn player_delta(game: &Game, resolution: Resolution, actor: PlayerId, a: i32, b: i32) -> i32 {
    laws(game, resolution)
        .filter(|e| e.target == Target::Player(actor))
        .map(|e| if e.side == Side::A { a } else { b })
        .sum()
}
pub fn growth_percent(game: &Game, actor: PlayerId) -> i32 {
    growth_bonuses(game, actor).sum()
}

pub(crate) fn growth_bonuses(game: &Game, actor: PlayerId) -> impl Iterator<Item = i32> + '_ {
    laws(game, Resolution::MigrationTreaty)
        .filter(move |e| e.target == Target::Player(actor))
        .map(|e| if e.side == Side::A { 20 } else { -20 })
}
pub fn loyalty_delta(game: &Game, actor: PlayerId) -> i32 {
    player_delta(game, Resolution::MigrationTreaty, actor, -5, 5)
}
pub fn border_growth_allowed(game: &Game, actor: PlayerId) -> bool {
    !laws(game, Resolution::BorderControl)
        .any(|e| e.side == Side::B && e.target == Target::Player(actor))
}
pub fn district_culture_bomb(game: &Game, actor: PlayerId) -> bool {
    laws(game, Resolution::BorderControl)
        .any(|e| e.side == Side::A && e.target == Target::Player(actor))
}
pub fn on_district_completed(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    district: DistrictId,
) {
    if district_culture_bomb(game, actor)
        && let Some((city, plot)) = game.districts.get(district).map(|d| (d.city, d.plot))
    {
        crate::civilization::complete::city_culture_bomb(rules, game, actor, city, plot, true);
    }
}
pub(crate) fn on_event(
    rules: &Ruleset,
    game: &mut Game,
    event: &crate::engine::GameEvent,
) -> Vec<String> {
    use crate::engine::GameEvent;
    super::emergency_on_event(game, event);
    if let GameEvent::ProductionCompleted {
        actor,
        city,
        item: Production::District { plot, .. },
        ..
    } = event
        && district_culture_bomb(game, *actor)
    {
        return crate::civilization::complete::city_culture_bomb(
            rules, game, *actor, *city, *plot, true,
        );
    }
    Vec::new()
}
pub fn government_wildcard_delta(game: &Game, government: GovernmentKind) -> i32 {
    government_wildcard_delta_at_turn(game, government, game.turn)
}
pub(crate) fn government_wildcard_delta_at_turn(
    game: &Game,
    government: GovernmentKind,
    turn: u32,
) -> i32 {
    game.systems
        .congress
        .active
        .iter()
        .filter(|e| e.resolution == Resolution::WorldIdeology && e.expires > turn)
        .filter(|e| e.target == Target::Government(government))
        .map(|e| if e.side == Side::A { 1 } else { -1 })
        .sum()
}
fn work_tourism_laws(
    game: &Game,
    kind: crate::culture::WorkKind,
) -> impl Iterator<Item = Side> + '_ {
    laws(game, Resolution::HeritageOrganization)
        .filter(move |e| matches!(e.target, Target::Work(w) if w.matches(kind)))
        .map(|e| e.side)
}

pub(crate) enum WorkTourismEffect {
    BasePercent(i32),
    OutputPercent(i32),
    Prohibited,
}

pub(crate) fn work_tourism_effect(
    game: &Game,
    kind: crate::culture::WorkKind,
) -> Option<WorkTourismEffect> {
    let mut bonus = 0;
    for side in work_tourism_laws(game, kind) {
        match side {
            Side::A => bonus += 100,
            Side::B => return Some(WorkTourismEffect::Prohibited),
        }
    }
    if bonus == 0 {
        return None;
    }
    // Public measurements show a flat base bonus for Relics, including themed ones.
    // The simulator uses the manual's output doubling for other Great Works.
    Some(if kind == crate::culture::WorkKind::Relic {
        WorkTourismEffect::BasePercent(bonus)
    } else {
        WorkTourismEffect::OutputPercent(bonus)
    })
}

/// Signed percentage of the selected resolution sides for existing callers.
pub fn work_tourism_percent(game: &Game, kind: crate::culture::WorkKind) -> i32 {
    work_tourism_laws(game, kind)
        .map(|side| if side == Side::A { 100 } else { -100 })
        .sum()
}
pub fn religious_combat_modifier(game: &Game, religion: ReligionId) -> i32 {
    laws(game, Resolution::WorldReligion)
        .filter(|e| e.side == Side::A && e.target == Target::Religion(religion))
        .count() as i32
        * 10
}
pub fn can_condemn_at_peace(game: &Game, _actor: PlayerId, religion: ReligionId) -> bool {
    laws(game, Resolution::WorldReligion)
        .any(|e| e.side == Side::B && e.target == Target::Religion(religion))
}
pub fn on_condemn(game: &mut Game, actor: PlayerId, religion: ReligionId) {
    let favor = laws(game, Resolution::WorldReligion)
        .filter(|e| e.side == Side::B && e.target == Target::Religion(religion))
        .count() as i32
        * 25;
    add_favor(game, actor, favor);
}
pub fn on_governor_changed(game: &mut Game, actor: PlayerId, kind: crate::diplomacy::GovernorKind) {
    let favor = laws(game, Resolution::GovernanceDoctrine)
        .filter(|e| e.side == Side::A && e.target == Target::Governor(kind))
        .count() as i32
        * 15;
    add_favor(game, actor, favor);
}
pub fn suzerain_favor_delta(
    game: &Game,
    category: crate::diplomacy::CityStateCategory,
    base: i32,
) -> i32 {
    laws(game, Resolution::TreatyOrganization)
        .filter(|e| e.target == Target::CityState(category.into()))
        .map(|e| if e.side == Side::A { base } else { -base })
        .sum()
}
pub fn citystate_unique_allowed(
    game: &Game,
    category: crate::diplomacy::CityStateCategory,
) -> bool {
    !laws(game, Resolution::Sovereignty)
        .any(|e| e.side == Side::B && e.target == Target::CityState(category.into()))
}
pub fn citystate_route_yield_percent(
    game: &Game,
    category: crate::diplomacy::CityStateCategory,
) -> i32 {
    laws(game, Resolution::Sovereignty)
        .filter(|e| e.side == Side::A && e.target == Target::CityState(category.into()))
        .count() as i32
        * 100
}
pub fn grievance_percent(game: &Game, offender: PlayerId, victim: PlayerId) -> i32 {
    laws(game, Resolution::PublicRelations)
        .filter(|e| e.target == Target::Player(offender) || e.target == Target::Player(victim))
        .map(|e| if e.side == Side::A { 100 } else { -50 })
        .sum()
}
pub fn mission_allowed(game: &Game, mission: crate::espionage::Mission) -> bool {
    !laws(game, Resolution::EspionagePact)
        .any(|e| e.side == Side::B && e.target == Target::Mission(mission))
}
pub fn mission_levels(game: &Game, mission: crate::espionage::Mission) -> i32 {
    laws(game, Resolution::EspionagePact)
        .filter(|e| e.side == Side::A && e.target == Target::Mission(mission))
        .count() as i32
        * 2
}
pub fn feature_clear_allowed(game: &Game, feature: Feature) -> bool {
    feature_clear_allowed_from_laws(&game.systems.congress.active, game.turn, feature)
}
pub(crate) fn feature_clear_allowed_from_laws(
    enactments: &[Enactment],
    turn: u32,
    feature: Feature,
) -> bool {
    !enactments.iter().any(|e| {
        e.expires > turn
            && e.resolution == Resolution::DeforestationTreaty
            && e.side == Side::B
            && matches!(e.target, Target::Feature(f) if f.feature() == feature)
    })
}
pub fn feature_clear_gold(game: &Game, feature: Feature, food: i32, production: i32) -> i32 {
    if laws(game, Resolution::DeforestationTreaty)
        .any(|e| e.side == Side::A && matches!(e.target,Target::Feature(f) if f.feature()==feature))
    {
        food.saturating_add(production)
    } else {
        0
    }
}
pub(super) fn immediate_effect(
    rules: &Ruleset,
    game: &mut Game,
    e: &Enactment,
    events: &mut Vec<String>,
) {
    match (&e.resolution, &e.target, e.side) {
        (Resolution::ArmsControl, Target::Player(target), side) => {
            let stock = game
                .systems
                .air
                .arsenals
                .get(target)
                .cloned()
                .unwrap_or_default();
            if side == Side::A {
                for actor in majors(game) {
                    let arsenal = game.systems.air.arsenals.entry(actor).or_default();
                    arsenal.nuclear = stock.nuclear;
                    arsenal.thermonuclear = stock.thermonuclear;
                }
            } else if let Some(arsenal) = game.systems.air.arsenals.get_mut(target) {
                arsenal.nuclear = 0;
                arsenal.thermonuclear = 0;
            }
        }
        (Resolution::GovernanceDoctrine, Target::Governor(kind), Side::B) => {
            let turns = scaled_turns(game, 6);
            let actors = majors(game);
            crate::diplomacy::neutralize_governors_of_kind(
                rules, game, actors, *kind, turns, events,
            );
        }
        _ => {}
    }
}
pub fn scaled_turns(game: &Game, standard: u32) -> u32 {
    standard
        .saturating_mul(crate::environment::speed_percent(game))
        .div_ceil(100)
        .max(1)
}
