//! Budget shortfalls and unit disbanding. See `docs/city-economy.md#amenities-and-bankruptcy`.
use crate::{
    ids::{PlayerId, UnitId},
    model::Game,
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Economic history: the last unfunded budget.
/// Unit losses change the roster, so this consequence cannot be reconstructed from
/// the surviving army. It persists until the owner's next budget settlement.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub last_shortfall: BTreeMap<PlayerId, u32>,
}

/// The last treasury settlement applies the same penalty in every owned city.
pub fn amenity_penalty(game: &Game, actor: PlayerId) -> i32 {
    if game
        .players
        .get(actor)
        .is_none_or(|player| !player.kind.uses_gold_budget_in(&game.ruleset_id))
    {
        return 0;
    }
    let shortfall = game
        .systems
        .bankruptcy
        .last_shortfall
        .get(&actor)
        .copied()
        .unwrap_or(0);
    if shortfall == 0 {
        return 0;
    }
    1 + (shortfall.div_ceil(100) / 10) as i32
}

/// Check the result of the owner's recurring treasury settlement.
pub(crate) fn settle(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let Some(player) = game.players.get_mut(actor) else {
        return Vec::new();
    };
    if !player.kind.uses_gold_budget_in(&rules.id) {
        return Vec::new();
    }
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let shortfall = player.gold.shortfall_cents();
    if !stock && shortfall > 0 {
        player.gold.set_cents(0);
    }
    game.systems
        .bankruptcy
        .last_shortfall
        .insert(actor, shortfall);
    // Floor a negative balance to whole Gold before applying the threshold.
    let losses = (shortfall.div_ceil(100) / 10) as usize;
    let events = if losses == 0 {
        Vec::new()
    } else if stock {
        disband_stock_units(rules, game, actor, losses)
    } else {
        disband_authored_units(rules, game, actor, losses)
    };
    if stock && shortfall > 0 {
        // Stock destruction and defeat callbacks run with the shortfall still in the treasury.
        game.players.get_mut(actor).unwrap().gold.set_cents(0);
    }
    events
}

fn disband_stock_units(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    attempts: usize,
) -> Vec<String> {
    let discount = crate::unit_economy::stock_owner_maintenance_discount(rules, game, actor).max(0);
    let mut events = Vec::new();
    for _ in 0..attempts {
        let mut children_by_carrier = BTreeMap::<_, Vec<_>>::new();
        for (&id, aircraft) in &game.systems.air.aircraft {
            if let crate::air::Base::Carrier(carrier) = aircraft.base {
                children_by_carrier.entry(carrier).or_default().push(id);
            }
        }
        let mut chosen = None;
        let mut fewest_children = usize::MAX;
        let mut fewest_promotions = usize::MAX;
        for (id, unit) in game.units.owner_roster(actor) {
            let Some(def) = rules.units.get_kind(unit.kind()) else {
                continue;
            };
            if def.maintenance <= discount {
                continue;
            }
            let held = unit.held();
            let delayed = held.is_some();
            let children = if delayed {
                0
            } else {
                children_by_carrier.get(&id).map_or(0, Vec::len)
            };
            let spy_promotions = held.map_or_else(
                || crate::espionage::acquired_promotion_count(game, id),
                |facts| facts.spy_acquired_promotions,
            );
            let promotions = match unit {
                crate::model::OwnerRosterUnit::Placed(unit, _) => {
                    unit.promotions.len() + usize::from(spy_promotions)
                }
                crate::model::OwnerRosterUnit::Unplaced(unit, _) => unit
                    .promotion_progress()
                    .map_or(0, |progress| progress.promotions.len()),
            };
            // Each running minimum can independently change the choice.
            if children < fewest_children {
                chosen = Some((id, delayed));
                fewest_children = children;
            }
            if promotions < fewest_promotions {
                chosen = Some((id, delayed));
                fewest_promotions = promotions;
            }
        }
        let Some((id, false)) = chosen else {
            // Marking a held unit again is a no-op. A new scan would make the same choice.
            break;
        };
        for child in children_by_carrier.remove(&id).into_iter().flatten() {
            crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, child);
        }
        let defeated = crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, id);
        events.push(disband_event(actor, id));
        if defeated {
            events.push(format!("Player {} eliminated after bankruptcy", actor.0));
        }
    }
    events
}

fn disband_authored_units(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    losses: usize,
) -> Vec<String> {
    let mut events = Vec::new();
    for _ in 0..losses {
        let mut children_by_carrier = BTreeMap::<_, usize>::new();
        for aircraft in game.systems.air.aircraft.values() {
            if let crate::air::Base::Carrier(carrier) = aircraft.base {
                *children_by_carrier.entry(carrier).or_default() += 1;
            }
        }
        let mut chosen = None;
        let mut fewest_children = usize::MAX;
        let mut fewest_promotions = u32::MAX;
        for id in crate::unit_economy::bankruptcy_candidates(rules, game, actor) {
            let children = children_by_carrier.get(&id).copied().unwrap_or(0);
            let promotions = crate::tactics::promotion_level(game, id);
            if children < fewest_children {
                chosen = Some(id);
                fewest_children = children;
            }
            if promotions < fewest_promotions {
                chosen = Some(id);
                fewest_promotions = promotions;
            }
        }
        let Some(id) = chosen else {
            break;
        };
        crate::lifecycle::remove_unit_with_cargo(rules, game, id);
        events.push(disband_event(actor, id));
    }
    let player = game.players.get_mut(actor).unwrap();
    if !events.is_empty()
        && player.kind == crate::model::PlayerKind::Major
        && player.cities.is_empty()
        && player.units.is_empty()
    {
        crate::lifecycle::eliminate_player(rules, game, actor);
        events.push(format!("Player {} eliminated after bankruptcy", actor.0));
    }
    events
}

fn disband_event(actor: PlayerId, id: UnitId) -> String {
    format!("Bankruptcy disbanded unit {} for player {}", id.0, actor.0)
}

pub(crate) fn validate_state(game: &Game) -> Result<(), String> {
    if game
        .systems
        .bankruptcy
        .last_shortfall
        .iter()
        .any(|(id, shortfall)| {
            game.players
                .get(*id)
                .is_none_or(|player| !player.kind.uses_gold_budget_in(&game.ruleset_id))
                || *shortfall > 2_147_483_648
        })
    {
        return Err("invalid bankruptcy settlement history".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{Treasury, Unit, UnitOrder, UnitUpgradeProgress},
        setup::{GameConfig, new_game},
    };

    #[test]
    fn stock_sub_cent_debt_applies_an_amenity_penalty_and_clears_treasury() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        game.players.get_mut(actor).unwrap().gold = Treasury::from_stock_q8(-1);

        assert!(settle(&rules, &mut game, actor).is_empty());
        assert_eq!(amenity_penalty(&game, actor), 1);
        assert_eq!(
            game.players.get(actor).unwrap().gold,
            Treasury::from_stock_q8(0)
        );
    }

    #[test]
    fn stock_bankruptcy_counts_an_unplaced_upgrades_selected_promotions() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        game.units = Default::default();
        game.players.get_mut(actor).unwrap().units.clear();
        let mut source = Unit {
            owner: actor,
            kind: "man_at_arms".into(),
            plot: game.board.ids().next().unwrap(),
            hp: 86,
            ..Default::default()
        };
        source.promotions.insert("battlecry".into());
        let placed = crate::lifecycle::insert_unit(&mut game, source.clone());
        source.promotions.insert("tortoise".into());
        let progress =
            UnitUpgradeProgress::from_unit(&source, 2, "man_at_arms", &rules.units["man_at_arms"]);
        let order = UnitOrder::from("man_at_arms");
        let unplaced = crate::lifecycle::insert_unplaced_unit(&mut game, actor, &order);
        game.units.unplaced_mut(unplaced).unwrap().upgrade = Some(progress);

        game.players.get_mut(actor).unwrap().gold.set_cents(-1_000);
        assert_eq!(
            settle(&rules, &mut game, actor),
            [disband_event(actor, placed)]
        );
        assert!(!game.units.contains(placed));
        assert!(game.units.unplaced(unplaced).is_some());
    }

    #[test]
    fn stock_bankruptcy_disbands_unplaced_units_and_reclaims_delayed_slots() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        game.units = Default::default();
        game.players.get_mut(actor).unwrap().units.clear();
        let order = UnitOrder::from("aircraft_carrier");
        let first = crate::lifecycle::insert_unplaced_unit(&mut game, actor, &order);
        let second = crate::lifecycle::insert_unplaced_unit(&mut game, actor, &order);
        game.players.get_mut(actor).unwrap().gold.set_cents(-2_000);
        assert_eq!(
            settle(&rules, &mut game, actor),
            [disband_event(actor, first)]
        );
        assert!(game.units.unplaced(first).is_none());
        assert!(game.units.unplaced(second).is_some());
        assert_eq!(
            game.units
                .owner_roster(actor)
                .map(|(id, unit)| (id, unit.held().is_some()))
                .collect::<Vec<_>>(),
            [(first, true), (second, false)],
        );
        let saved = serde_json::to_string(&game.units).unwrap();
        game.units = serde_json::from_str(&saved).unwrap();
        let mut close = game.units.begin_owner_unit_close(actor);
        assert!(close.next_live(&game.units).is_none());
        close.finish(&mut game.units);
        let next = crate::lifecycle::insert_unplaced_unit(&mut game, actor, &order);
        assert_eq!(next, UnitId(second.0 + 1));
        assert_eq!(
            game.units
                .ids_for_owner_in_slot_order(actor)
                .collect::<Vec<_>>(),
            [next, second]
        );
    }
}
