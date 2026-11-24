//! Ordinary military defeat effects. Environmental, nuclear and theological deaths
//! deliberately keep their separate rules. Encounter damage/XP/diplomacy belong
//! to the caller; this boundary consumes each defeated entity exactly once.
use crate::{
    ids::*,
    model::*,
    rules::{Domain, Ruleset},
};

#[derive(Clone)]
pub(crate) struct Killer {
    pub actor: PlayerId,
    pub unit: Option<(UnitId, Unit)>,
    pub levied: bool,
    initiated_attack: bool,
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
            initiated_attack: false,
        }
    }
    pub(crate) fn attack(game: &Game, id: UnitId) -> Self {
        Self {
            initiated_attack: true,
            ..Self::unit(game, id)
        }
    }
    pub(crate) fn city(actor: PlayerId) -> Self {
        Self {
            actor,
            unit: None,
            levied: false,
            initiated_attack: false,
        }
    }
}

/// Recheck the default stock defeat requirement after a unit leaves its owner.
pub(crate) fn settle_stock_after_unit_loss(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
) -> bool {
    let player = game.players.get(owner).unwrap();
    if !player.alive || !matches!(player.kind, PlayerKind::Major | PlayerKind::CityState) {
        return false;
    }
    let defeated = if crate::systems::has_ever_owned_city(player) {
        player.cities.is_empty()
    } else {
        // The loss establishes prior unit ownership. Held slots are omitted.
        !game.units.ids_for_owner_in_slot_order(owner).any(|id| {
            game.units.get(id).is_some_and(|unit| unit.hp > 0) || game.units.unplaced(id).is_some()
        }) && !crate::culture::has_living_standalone_person(game, owner)
    };
    if defeated {
        crate::lifecycle::eliminate_player(rules, game, owner);
    }
    defeated
}

/// Capture immutable facts and run entity-dependent rewards, then remove the
/// victim from the map before semantic capture callbacks. Reciprocal damage can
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
    let participant_eras = [
        game.players.get(killer.actor).unwrap().era,
        game.players.get(victim.owner).unwrap().era,
    ];
    let victim_formation = crate::tactics::formation(game, victim_id);
    let prize_chance = naval_prize_chance(rules, game, &victim, victim_formation, killer);
    let victim_definition = rules
        .units
        .get_kind(&victim.kind)
        .expect("victim unit definition");
    let strength = victim_definition.melee;
    let reward =
        crate::civilization::kill_yields(rules, game.players.get(killer.actor).unwrap(), strength);
    let player = game.players.get_mut(killer.actor).unwrap();
    player.add_generated_gold(reward.gold);
    player.add_generated_faith(&rules.id, reward.faith);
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
                attacker_kind: unit.kind.to_string(),
                attacker_class: rules
                    .units
                    .get_kind(&unit.kind)
                    .expect("attacker unit definition")
                    .class,
                victim_kind: victim.kind.to_string(),
                victim_class: victim_definition.class,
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
    crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, victim_id);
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
                    kind: unit.kind.to_string(),
                    levied: killer.levied,
                }),
            victim_owner: victim.owner,
            participant_eras: Some(participant_eras),
            victim_kind: victim.kind.to_string(),
            victim_strength: strength,
            plot: victim.plot,
        },
        trace,
    );
    if let Some(chance) = prize_chance.filter(|chance| *chance > 0) {
        let Some(plot) = naval_prize_plot(rules, game, victim_id, &victim, killer) else {
            trace.push("Naval prize unavailable: no legal water berth".into());
            return true;
        };
        // Endpoints consume no draw; eligible uncertain captures draw once after
        // existing semantic defeat effects. No map/policy RNG is involved.
        if chance == 100
            || (chance > 0
                && game
                    .rng
                    .gameplay
                    .below(100)
                    .is_some_and(|roll| roll < chance))
        {
            let captured =
                crate::engine::create_unit(rules, game, killer.actor, &victim.kind, plot);
            let unit = game.units.get_mut(captured).unwrap();
            unit.hp = 50;
            unit.mark_activity();
            unit.movement = crate::MovementPoints::ZERO;
            unit.movement_start = Some(crate::MovementPoints::ZERO);
            unit.attacks_remaining = 0;
            if victim_formation > 1 {
                crate::tactics::grant_formation(
                    rules,
                    game,
                    captured,
                    if victim_formation == 2 {
                        crate::tactics::Formation::CorpsOrFleet
                    } else {
                        crate::tactics::Formation::ArmyOrArmada
                    },
                )
                .expect("naval prize is a military formation");
            }
            trace.push(format!(
                "Naval prize captured: {} -> {}",
                victim_id.0, captured.0
            ));
        }
    }
    true
}

/// Public descriptions establish adjacency, naval opponents, owner exclusions and
/// strength-difference endpoints, but not a complete formula or inheritance rules.
/// The independent profile uses linear interpolation and intrinsic formation
/// strength (+10/+17), excluding promotions, damage, owner and contextual bonuses.
fn naval_prize_chance(
    rules: &Ruleset,
    game: &Game,
    victim: &Unit,
    victim_formation: u8,
    killer: &Killer,
) -> Option<u32> {
    let (id, attacker) = killer.unit.as_ref()?;
    let own = rules.units.get_kind(&attacker.kind)?;
    let target = rules.units.get_kind(&victim.kind)?;
    if !killer.initiated_attack
        || !own.naval_prize_capture
        || own.domain != Domain::Sea
        || target.domain != Domain::Sea
        || matches!(
            target.class,
            crate::rules::UnitClass::Civilian
                | crate::rules::UnitClass::Religious
                | crate::rules::UnitClass::Support
        )
        || !game.units.get(*id).is_some_and(|u| u.hp > 0)
        || !game.players.get(killer.actor).is_some_and(|p| p.alive)
        || !game
            .players
            .get(victim.owner)
            .is_some_and(|p| !matches!(p.kind, PlayerKind::Barbarian | PlayerKind::CityState))
        || game.board.distance(attacker.plot, victim.plot) != Some(1)
    {
        return None;
    }
    let formation_bonus = |size| match size {
        2 => 10_i64,
        3 => 17,
        _ => 0,
    };
    let attack = i64::from(own.ranged) + formation_bonus(crate::tactics::formation(game, *id));
    let defense = i64::from(target.melee) + formation_bonus(victim_formation);
    Some(((20 + attack - defense).clamp(0, 40) * 100 / 40) as u32)
}

/// Pure placement for a not-yet-created prize. No temporary unit or creation
/// callback is needed. Sea-unit ocean access currently depends only on owner,
/// so the surviving naval attacker's capabilities apply to its prize too.
fn naval_prize_plot(
    rules: &Ruleset,
    game: &Game,
    victim_id: UnitId,
    victim: &Unit,
    killer: &Killer,
) -> Option<PlotId> {
    let (attacker, _) = killer.unit.as_ref()?;
    let capabilities = crate::query::movement_capabilities(rules, game, *attacker)?;
    let class = rules.units.get_kind(&victim.kind)?.class;
    let mut neighbors = game.board.neighbors(victim.plot);
    neighbors.sort();
    std::iter::once(victim.plot).chain(neighbors).find(|plot| {
        let Some(tile) = game.board.get(*plot) else {
            return false;
        };
        (crate::query::is_water(tile) || crate::canals::naval_passage(rules, game, *plot))
            && crate::geography::passable(game, *plot)
            && crate::query::terrain_entry_allowed_with_passage(
                &capabilities,
                tile,
                crate::canals::naval_passage(rules, game, *plot),
            )
            && tile
                .city
                .and_then(|id| game.cities.get(id))
                .is_none_or(|c| c.owner == killer.actor)
            && tile.owner.is_none_or(|owner| {
                owner == killer.actor
                    || crate::query::at_war(game, killer.actor, owner)
                    || crate::diplomacy::has_open_borders(rules, game, owner, killer.actor)
            })
            && !game.units.iter().any(|(id, unit)| {
                // The original carrier base is tombstoned. Its aircraft will be
                // lost at the ordinary air checkpoint, never inherited/rebased.
                let doomed_cargo = class == crate::rules::UnitClass::NavalCarrier
                    && game
                        .systems
                        .air
                        .aircraft
                        .get(&id)
                        .is_some_and(|a| a.base == crate::air::Base::Carrier(victim_id));
                unit.plot == *plot
                    && !doomed_cargo
                    && crate::query::occupancy_blocks(
                        crate::query::OccupancyLayer::NavalCombat,
                        crate::query::OccupancyLayer::for_unit(rules, &unit.kind, unit.embarked),
                        unit.owner == killer.actor,
                        unit.kind == "spy",
                    )
            })
    })
}
