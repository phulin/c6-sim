use super::*;

pub(super) fn land_target(tile: &Plot) -> bool {
    !matches!(tile.terrain, Terrain::Coast | Terrain::Ocean)
}

pub(crate) struct Plan {
    actor: PlayerId,
    unit: UnitId,
    target: Target,
    shared: Option<crate::civilization::enkidu::Recipient>,
}

enum Target {
    Civilian(UnitId),
    Outpost(PlotId),
    TribalVillage(PlotId),
    Infrastructure(InfrastructureDamage),
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
    target: &PillageTarget,
) -> Result<Plan, String> {
    let player = command_player(game, actor, false)?;
    prepare_for_player(rules, game, actor, player, unit, plot, target)
        .ok_or_else(|| "tactical prerequisites unmet".into())
}

pub(super) fn prepare_for_player(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
    unit: UnitId,
    plot: PlotId,
    target: &PillageTarget,
) -> Option<Plan> {
    let u = game.units.get(unit)?;
    let tile = game.board.get(plot)?;
    if u.owner != actor
        || u.hp <= 0
        || u.movement.is_empty()
        || !crate::civilization::complete::can_coastal_raid(rules, game, unit)
        || game.board.distance(u.plot, plot) != Some(1)
        || !player.visible.contains(&plot)
        || !land_target(tile)
        || (!matches!(
            target,
            PillageTarget::Outpost | PillageTarget::TribalVillage | PillageTarget::Civilian(_)
        ) && !pillage::hostile_tile(tile, |owner| {
            crate::systems::is_at_war(game, actor, owner)
        }))
    {
        return None;
    }
    let target = match target {
        PillageTarget::Civilian(target) => {
            let victim = game.units.get(*target)?;
            if victim.plot != plot
                || !crate::visibility::unit_visible(rules, game, actor, *target)
                || !capturable_civilian(rules, game, *target)
                || !crate::systems::is_at_war(game, actor, victim.owner)
                || game
                    .units
                    .iter()
                    .any(|(_, v)| v.plot == plot && v.owner == actor && civilian(rules, v))
            {
                return None;
            }
            Target::Civilian(*target)
        }
        PillageTarget::Outpost
            if game.world.camps.contains_key(&plot) && player.kind != PlayerKind::Barbarian =>
        {
            Target::Outpost(plot)
        }
        PillageTarget::TribalVillage if crate::npc::village_available(game, unit, plot) => {
            Target::TribalVillage(plot)
        }
        PillageTarget::Improvement if pillage::improvement_target_allowed(rules, tile) => {
            Target::Infrastructure(InfrastructureDamage::on_tile(
                rules,
                game,
                plot,
                tile,
                target.clone(),
            ))
        }
        PillageTarget::District | PillageTarget::Building(_) => {
            let id = tile.district?;
            let district = game.districts.get(id)?;
            if !pillage::district_target_allowed(
                rules,
                &district.kind,
                district.construction,
                district.pillaged,
                district.buildings.unpillaged().map(String::as_str),
                target,
            ) {
                return None;
            }
            Target::Infrastructure(InfrastructureDamage::new(
                rules,
                plot,
                Some(id),
                target.clone(),
                &district.kind,
            ))
        }
        _ => return None,
    };
    if pillage::defended(rules, game, actor, plot) {
        return None;
    }
    let shared = if matches!(target, Target::Infrastructure(_)) {
        tile.owner
            .and_then(|enemy| crate::civilization::enkidu::recipient(rules, game, unit, enemy))
    } else {
        None
    };
    Some(Plan {
        actor,
        unit,
        target,
        shared,
    })
}

impl Plan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let mut events = Vec::new();
        self.raid(rules, game, &mut events);
        cleanup(game);
        events.push("tactical action completed".into());
        events
    }

    fn raid(self, rules: &Ruleset, game: &mut Game, events: &mut Vec<String>) {
        let Self {
            actor,
            unit,
            target,
            shared,
        } = self;
        match target {
            Target::TribalVillage(plot) => {
                let reward = crate::npc::collect_village(rules, game, unit, plot)
                    .expect("validated coastal village collection");
                exhaust_raider(game, unit);
                events.push(format!("Tribal village reward: {reward:?}"));
                return;
            }
            Target::Outpost(plot) => {
                clear_outpost(rules, game, unit, plot);
            }
            Target::Civilian(target) => {
                resolve_hostile_civilian_loss(rules, game, target, Some(actor), events);
                exhaust_raider(game, unit);
            }
            Target::Infrastructure(damage) => {
                apply_pillage(rules, game, actor, unit, damage, false, shared);
            }
        }
        if has(game, unit, "loot") {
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
    }
}

fn exhaust_raider(game: &mut Game, unit: UnitId) {
    let raider = game.units.get_mut(unit).unwrap();
    raider.mark_activity();
    raider.movement = crate::MovementPoints::ZERO;
}
