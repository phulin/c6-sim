use super::*;

pub(super) fn land_target(tile: &Plot) -> bool {
    !matches!(tile.terrain, Terrain::Coast | Terrain::Ocean)
}

pub(super) fn hostile_tile(tile: &Plot, at_war: impl FnOnce(PlayerId) -> bool) -> bool {
    tile.owner.is_some_and(at_war)
}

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
        || u.hp <= 0
        || u.movement.is_empty()
        || !crate::civilization::complete::can_coastal_raid(rules, game, id)
        || game.board.distance(u.plot, plot) != Some(1)
        || !game
            .players
            .get(actor)
            .is_some_and(|p| p.visible.contains(&plot))
        || !land_target(t)
        || (!matches!(
            target,
            PillageTarget::Outpost | PillageTarget::TribalVillage | PillageTarget::Civilian(_)
        ) && !hostile_tile(t, |owner| crate::systems::is_at_war(game, actor, owner)))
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
        PillageTarget::Improvement => pillage::improvement_target_allowed(rules, t),
        PillageTarget::District | PillageTarget::Building(_) => {
            pillage::world_district_target_allowed(rules, game, t, target)
        }
        PillageTarget::Route => false,
    };
    if !intact || pillage::defended(rules, game, actor, plot) {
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
    let mut events = Vec::new();
    let infrastructure = matches!(
        target,
        PillageTarget::Improvement | PillageTarget::District | PillageTarget::Building(_)
    );
    let shared = infrastructure
        .then(|| {
            game.board
                .get(plot)
                .and_then(|p| p.owner)
                .and_then(|enemy| crate::civilization::enkidu::recipient(rules, game, id, enemy))
        })
        .flatten();
    match target {
        PillageTarget::TribalVillage => {
            let reward = crate::npc::collect_village(rules, game, id, plot)
                .expect("validated coastal village collection");
            game.units.get_mut(id).unwrap().mark_activity();
            game.units.get_mut(id).unwrap().movement = crate::MovementPoints::ZERO;
            return vec![format!("Tribal village reward: {reward:?}")];
        }
        PillageTarget::Outpost => {
            clear_outpost(rules, game, id, plot);
        }
        PillageTarget::Civilian(target) => {
            resolve_hostile_civilian_loss(rules, game, target, Some(actor), &mut events);
            game.units.get_mut(id).unwrap().mark_activity();
            game.units.get_mut(id).unwrap().movement = crate::MovementPoints::ZERO;
        }
        target => apply_pillage(rules, game, actor, id, plot, target, false),
    }
    if has(game, id, "loot") {
        let gold = combat::scaled_naval_promotion_gold(game, 50);
        game.players
            .get_mut(actor)
            .unwrap()
            .add_generated_gold_saturating(gold);
        crate::civilization::enkidu::share_plunder(
            rules,
            game,
            shared,
            crate::yields::Yields {
                gold,
                ..crate::yields::Yields::ZERO
            },
            0,
        );
    }
    events
}
