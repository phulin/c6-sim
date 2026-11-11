use super::*;
pub(super) fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
    plot: PlotId,
    target: &PillageTarget,
) -> Result<(), String> {
    let u = game.units.get(id).ok_or("missing raider")?;
    let t = game.board.get(plot).ok_or("missing raid tile")?;
    if u.owner != actor
        || u.movement.is_empty()
        || !crate::civilization::complete::can_coastal_raid(rules, game, id)
        || game.board.distance(u.plot, plot) != Some(1)
        || !game
            .players
            .get(actor)
            .is_some_and(|p| p.visible.contains(&plot))
        || matches!(t.terrain, Terrain::Coast | Terrain::Ocean)
        || (!matches!(
            target,
            PillageTarget::Outpost | PillageTarget::TribalVillage | PillageTarget::Civilian(_)
        ) && t
            .owner
            .is_none_or(|o| !crate::systems::is_at_war(game, actor, o)))
    {
        return Err("invalid coastal raid".into());
    }
    let intact = match target {
        PillageTarget::Civilian(target) => {
            game.units.get(*target).is_some_and(|v| {
                v.plot == plot
                    && crate::visibility::unit_visible(rules, game, actor, *target)
                    && capturable_civilian(rules, game, *target)
                    && crate::systems::is_at_war(game, actor, v.owner)
            }) && !game
                .units
                .iter()
                .any(|(_, v)| v.plot == plot && v.owner == actor && civilian(rules, v))
        }
        PillageTarget::Outpost => {
            game.world.camps.contains_key(&plot)
                && game
                    .players
                    .get(actor)
                    .is_some_and(|p| p.kind != PlayerKind::Barbarian)
        }
        PillageTarget::TribalVillage => crate::npc::village_available(game, id, plot),
        PillageTarget::Improvement => t.improvement.as_ref().is_some_and(|i| !i.pillaged),
        PillageTarget::District => {
            t.district
                .and_then(|d| game.districts.get(d))
                .is_some_and(|d| {
                    !matches!(d.kind.as_str(), "city_center" | "encampment" | "oppidum")
                        && !d.pillaged
                        && d.buildings.is_empty()
                })
        }
        PillageTarget::Building(k) => t
            .district
            .and_then(|d| game.districts.get(d))
            .is_some_and(|d| !d.pillaged && can_pillage_building(rules, d, k)),
        PillageTarget::Route => false,
    };
    let reward_known = match target {
        PillageTarget::Outpost | PillageTarget::TribalVillage | PillageTarget::Civilian(_) => true,
        PillageTarget::Improvement => t.improvement.as_ref().is_some_and(|i| {
            plunder(
                rules
                    .unique_content
                    .get(&i.kind)
                    .and_then(|u| u.replaces.as_deref())
                    .unwrap_or(&i.kind),
                false,
            )
            .is_some()
        }),
        _ => t
            .district
            .and_then(|id| game.districts.get(id))
            .is_some_and(|d| {
                plunder(
                    rules
                        .unique_content
                        .get(&d.kind)
                        .and_then(|u| u.replaces.as_deref())
                        .unwrap_or(&d.kind),
                    true,
                )
                .is_some()
            }),
    };
    if !intact
        || !reward_known
        || game.units.iter().any(|(_, v)| {
            v.plot == plot && military(rules, v) && crate::systems::is_at_war(game, actor, v.owner)
        })
    {
        return Err("coastal target defended or already pillaged".into());
    }
    Ok(())
}
pub(super) fn apply(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    id: UnitId,
    plot: PlotId,
    target: PillageTarget,
) -> Vec<String> {
    match target {
        PillageTarget::TribalVillage => {
            let reward = crate::npc::collect_village(rules, game, id, plot)
                .expect("validated coastal village collection");
            game.units.get_mut(id).unwrap().movement = crate::MovementPoints::ZERO;
            return vec![format!("Tribal village reward: {reward:?}")];
        }
        PillageTarget::Outpost => {
            clear_outpost(rules, game, id, plot);
        }
        PillageTarget::Civilian(target) => {
            capture(rules, game, actor, target);
            game.units.get_mut(id).unwrap().movement = crate::MovementPoints::ZERO;
        }
        target => apply_pillage(rules, game, actor, id, plot, target, false),
    }
    if has(game, id, "loot") {
        game.players.get_mut(actor).unwrap().gold += 5000;
    }
    vec![]
}
