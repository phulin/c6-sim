//! Ordinary military defeat effects. Environmental, nuclear and theological deaths
//! deliberately keep their separate rules. Encounter damage/XP/diplomacy belong
//! to the caller; this boundary consumes each defeated entity exactly once.
use crate::{ids::*, model::*, rules::Ruleset};

#[derive(Clone)]
pub(crate) struct Killer {
    pub actor: PlayerId,
    pub unit: Option<(UnitId, Unit)>,
    pub levied: bool,
}
impl Killer {
    pub(crate) fn unit(game: &Game, id: UnitId) -> Self {
        let unit = game
            .units
            .get(id)
            .expect("validated combat participant")
            .clone();
        Self {
            actor: unit.owner,
            unit: Some((id, unit)),
            levied: crate::diplomacy::is_levied_unit(game, id),
        }
    }
    pub(crate) fn city(actor: PlayerId) -> Self {
        Self {
            actor,
            unit: None,
            levied: false,
        }
    }
}

/// Capture immutable facts and run entity-dependent rewards, then remove the
/// victim before semantic capture callbacks use its slot. Reciprocal damage can
/// already have removed the killer; only survivors receive healing/capture rolls.
pub(crate) fn resolve(
    rules: &Ruleset,
    game: &mut Game,
    victim_id: UnitId,
    killer: &Killer,
    trace: &mut Vec<String>,
) -> bool {
    let Some(victim) = game.units.get(victim_id).filter(|u| u.hp <= 0).cloned() else {
        return false;
    };
    let strength = rules.units[&victim.kind].melee;
    let reward =
        crate::civilization::kill_yields(rules, game.players.get(killer.actor).unwrap(), strength);
    let player = game.players.get_mut(killer.actor).unwrap();
    player.gold += reward.gold;
    player.faith += reward.faith;
    crate::research::credit_yields(rules, game, killer.actor, reward.science, reward.culture);
    let live = killer
        .unit
        .as_ref()
        .and_then(|(id, _)| game.units.get(*id).filter(|u| u.hp > 0).map(|_| *id));
    if let Some((_, unit)) = &killer.unit {
        crate::research_boosts::record(
            game,
            killer.actor,
            crate::research_boosts::Event::CombatKill {
                attacker_kind: unit.kind.clone(),
                attacker_class: rules.units[&unit.kind].class,
                victim_kind: victim.kind.clone(),
                victim_class: rules.units[&victim.kind].class,
                victim_barbarian: game
                    .players
                    .get(victim.owner)
                    .is_some_and(|p| p.kind == PlayerKind::Barbarian),
            },
        );
        crate::religion::on_military_kill(rules, game, unit, &victim);
        crate::tactics::on_kill_snapshot(rules, game, unit, &victim);
    }
    if let Some(id) = live {
        crate::ordinary_content::award_earlier_era_kill(rules, game, id, victim_id);
    }
    crate::lifecycle::remove_unit(rules, game, victim_id);
    super::events::dispatch_event(
        rules,
        game,
        super::GameEvent::UnitKilled {
            actor: killer.actor,
            attacker: live,
            killer: killer
                .unit
                .as_ref()
                .map(|(_, unit)| super::events::CombatKiller {
                    kind: unit.kind.clone(),
                    levied: killer.levied,
                }),
            victim_owner: victim.owner,
            victim_kind: victim.kind.clone(),
            victim_strength: strength,
            plot: victim.plot,
        },
        trace,
    );
    true
}
