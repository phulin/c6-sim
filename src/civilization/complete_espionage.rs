//! Leader espionage effects from the public August 2023 rules descriptions.
use super::*;
pub fn spy_capacity_bonus(g: &Game, actor: PlayerId) -> usize {
    identity(g, actor).map_or(0, |(_, leader)| {
        usize::from(
            leader == Some(LeaderKind::WuZetian)
                && g.players
                    .get(actor)
                    .unwrap()
                    .civics
                    .contains(&crate::research::membership::CivicId::DefensiveTactics)
                || leader == Some(LeaderKind::CatherineDeMedici)
                    && g.players
                        .get(actor)
                        .unwrap()
                        .technologies
                        .contains(&crate::research::membership::TechnologyId::Castles),
        )
    })
}
pub fn spy_level_bonus(g: &Game, actor: PlayerId) -> u8 {
    u8::from(identity(g, actor).is_some_and(|(_, leader)| leader == Some(LeaderKind::WuZetian)))
}
pub fn offensive_spy_level_bonus(g: &Game, actor: PlayerId) -> u8 {
    spy_level_bonus(g, actor)
}
pub fn spy_initial_level(g: &Game, actor: PlayerId) -> u8 {
    u8::from(
        identity(g, actor).is_some_and(|(_, leader)| leader == Some(LeaderKind::CatherineDeMedici)),
    )
}
pub fn spy_mission_succeeded(r: &Ruleset, g: &mut Game, actor: PlayerId, target: CityId) {
    let output = crate::query::city_yields(r, g, target);
    spy_mission_succeeded_yields(r, g, actor, output);
}
/// The espionage resolver snapshots these yields before a successful mission's effects.
pub fn spy_mission_succeeded_yields(r: &Ruleset, g: &mut Game, actor: PlayerId, output: Yields) {
    if owns(r, g, actor, Trait::Entrapment) {
        reward(
            r,
            g,
            actor,
            Yields {
                science: output.science,
                culture: output.culture,
                faith: output.faith,
                ..Yields::ZERO
            },
        );
    }
}
pub fn supplemental_influence(r: &Ruleset, g: &Game, actor: PlayerId) -> u32 {
    if !owns(r, g, actor, Trait::VarangianGuard) {
        return 0;
    }
    g.cities
        .iter()
        .filter(|(_, c)| {
            c.owner == actor && city_building(g, c, crate::model::BuildingKind::StaveChurch)
        })
        .count() as u32
}
