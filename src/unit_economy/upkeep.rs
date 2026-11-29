//! Gold costs and paid strategic upkeep for the current owner roster.
use crate::model::ResourceKind;
use crate::model::UnitKind;
use crate::{
    ids::{PlayerId, UnitId},
    model::{Game, OwnerRosterUnit, PlayerKind},
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value},
    ordinary_content::{self, PolicyEffect},
    rules::{ResourceClass, Ruleset, UnitClass, UnitDef},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Facts from the last settlement of an owner and resource. Stock is recorded
/// separately on the player. Unit IDs preserve the recipients of the
/// settlement's combat adjustment across the turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpkeepFact {
    pub demand: i64,
    pub paid: i32,
    pub units: BTreeSet<UnitId>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub upkeep: BTreeMap<PlayerId, BTreeMap<ResourceKind, UpkeepFact>>,
}

impl Rule {
    pub(crate) fn is_unit_gold_maintenance_rule(&self, rules: &Ruleset) -> bool {
        use RecipientCondition::{MilitaryCombatUnit, SameOwner, UnitClass, UnitDomain, UnitKind};
        self.recipient == RecipientKind::Unit
            && self.conditions.contains(&SameOwner)
            && self.conditions.iter().all(|condition| match condition {
                SameOwner | MilitaryCombatUnit | UnitDomain(_) | UnitClass(_) => true,
                UnitKind(kind) => rules.units.contains_key(*kind),
                _ => false,
            })
            && !self.operations.is_empty()
            && self.operations.iter().all(|operation| {
                matches!(
                    operation,
                    Operation::Add(
                        Value::UnitGoldMaintenanceReduction(0..)
                            | Value::UnitGoldMaintenanceSurcharge(0..)
                    )
                )
            })
    }

    fn applies_to_owned_unit(&self, unit: Option<(UnitKind, &UnitDef)>) -> bool {
        use RecipientCondition::{MilitaryCombatUnit, SameOwner, UnitClass, UnitDomain, UnitKind};
        self.recipient == RecipientKind::Unit
            && self.conditions.iter().all(|condition| {
                // The owner roster and active policies have the same owner.
                *condition == SameOwner
                    || unit.is_some_and(|(kind, def)| match condition {
                        MilitaryCombatUnit => is_military_combat_unit(def),
                        UnitDomain(domain) => def.domain == *domain,
                        UnitClass(class) => def.class == *class,
                        UnitKind(unit_kind) => kind == *unit_kind,
                        _ => false,
                    })
            })
    }
}

impl PolicyEffect {
    /// Without a recipient, returns only adjustments shared by every owned unit.
    pub(crate) fn unit_gold_maintenance_operations(
        &self,
        unit: Option<(UnitKind, &UnitDef)>,
    ) -> impl Iterator<Item = Operation> + '_ {
        let (legacy, operations) = match self {
            Self::UnitGoldMaintenanceModifier(rule) if rule.applies_to_owned_unit(unit) => {
                (None, rule.operations.as_slice())
            }
            Self::UnitMaintenanceReduction(amount) => {
                (Some(Value::UnitGoldMaintenanceReduction(*amount)), &[][..])
            }
            Self::CombatMaintenance(amount)
                if unit.is_some_and(|(_, def)| is_military_combat_unit(def)) =>
            {
                (Some(Value::UnitGoldMaintenanceSurcharge(*amount)), &[][..])
            }
            _ => (None, &[][..]),
        };
        legacy
            .into_iter()
            .map(Operation::Add)
            .chain(operations.iter().copied())
    }

    fn stock_unit_gold_maintenance_operations(&self) -> impl Iterator<Item = Operation> + '_ {
        use RecipientCondition::{MilitaryCombatUnit, SameOwner};

        // Elite Forces and its legacy equivalent contribute to the owner's
        // Treasury adjustment in stock rules.
        let (legacy, operations) = match self {
            Self::CombatMaintenance(amount) => {
                (Some(Value::UnitGoldMaintenanceSurcharge(*amount)), &[][..])
            }
            Self::UnitGoldMaintenanceModifier(rule)
                if rule.recipient == RecipientKind::Unit
                    && rule.conditions.len() == 2
                    && rule.conditions.contains(&SameOwner)
                    && rule.conditions.contains(&MilitaryCombatUnit) =>
            {
                (None, rule.operations.as_slice())
            }
            _ => (None, &[][..]),
        };
        self.unit_gold_maintenance_operations(None)
            .chain(legacy.into_iter().map(Operation::Add))
            .chain(operations.iter().copied())
    }
}

fn is_military_combat_unit(def: &UnitDef) -> bool {
    !matches!(
        def.class,
        UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
    ) && (def.melee > 0 || def.ranged > 0 || def.bombard > 0)
}

pub fn gold_maintenance(
    def: &UnitDef,
    formation_percent: i32,
    per_unit_discount: i32,
    combat_surcharge: i32,
) -> i32 {
    let surcharge = if is_military_combat_unit(def) {
        combat_surcharge
    } else {
        0
    };
    adjusted_gold_maintenance(def, formation_percent, per_unit_discount, surcharge)
}

fn adjusted_gold_maintenance(
    def: &UnitDef,
    formation_percent: i32,
    discount: i32,
    surcharge: i32,
) -> i32 {
    // Formation rates can exceed 100%, unlike retained acquisition prices.
    let base = ((i64::from(def.maintenance.max(0)) * i64::from(formation_percent.max(0)) + 99)
        / 100)
        .min(i64::from(i32::MAX)) as i32;
    base.saturating_add(surcharge)
        .saturating_sub(discount)
        .max(0)
}

/// The unit Gold upkeep charged to the owner's recurring treasury budget, in hundredths.
pub fn total_gold_maintenance(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    {
        return stock_total_gold_maintenance(rules, game, actor);
    }
}

fn stock_total_gold_maintenance(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    if game
        .players
        .get(actor)
        .is_none_or(|player| !player.kind.uses_gold_budget())
    {
        return 0;
    }
    let mut discount = None;
    let mut total = 0i32;
    for (id, unit) in game.units.owner_roster(actor) {
        match unit {
            OwnerRosterUnit::Placed(unit, None) if unit.owner == actor => {}
            OwnerRosterUnit::Unplaced(_, false) => {}
            _ => continue,
        }
        let Some(def) = rules.units.get(*unit.kind()) else {
            continue;
        };
        if def.maintenance <= 0 || crate::diplomacy::is_levied_unit(game, id) {
            continue;
        }
        let size = match unit {
            OwnerRosterUnit::Placed(..) => crate::tactics::formation(game, id),
            OwnerRosterUnit::Unplaced(unit, _) => unit.formation.size(),
        };
        let base = i64::from(def.maintenance);
        let formation_base = match size {
            // Corps and Fleets round 150% upkeep to whole Gold, with ties rounding up.
            2 => (base * 3 + 100) / 200 * 100,
            3 => base * 2,
            _ => base,
        };
        let discount = *discount
            .get_or_insert_with(|| i64::from(stock_owner_maintenance_discount(rules, game, actor)));
        let cost = (formation_base - discount).clamp(0, i64::from(i32::MAX)) as i32;
        total = total.saturating_add(cost);
    }
    total
}

pub(crate) fn stock_owner_maintenance_discount(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> i32 {
    let trait_discount = game.players.get(actor).map_or(0, |player| {
        crate::civilization::complete::maintenance_discount(rules, player)
    });
    ordinary_content::active_policy_effects(rules, game, actor)
        .flat_map(PolicyEffect::stock_unit_gold_maintenance_operations)
        .fold(trait_discount, |discount, operation| match operation {
            Operation::Add(Value::UnitGoldMaintenanceReduction(amount)) => {
                discount.saturating_add(amount)
            }
            Operation::Add(Value::UnitGoldMaintenanceSurcharge(amount)) => {
                discount.saturating_sub(amount)
            }
            _ => discount,
        })
}

pub(crate) fn pay_upkeep(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let Some(player) = game.players.get(actor) else {
        return;
    };

    let snapshot_demand = player.alive && player.kind == PlayerKind::CityState;
    let pays_upkeep = player.kind == PlayerKind::Major;
    if !pays_upkeep && !snapshot_demand {
        game.systems.unit_economy.upkeep.remove(&actor);
        return;
    }
    let stock_roster = game.units.owner_roster(actor).map(|(id, unit)| {
        let exempt = unit.held().map_or_else(
            || crate::civilization::complete::unit_resource_exempt(game, id),
            |facts| facts.resource_exempt,
        );
        (id, unit.kind(), exempt)
    });
    let mut demand = BTreeMap::<ResourceKind, UpkeepFact>::new();
    for (id, kind, exempt) in stock_roster {
        if let Some(cost) = rules
            .units
            .get(*kind)
            .and_then(|def| def.resource_cost.as_ref())
            && cost.upkeep > 0
        {
            let fact = demand.entry(cost.resource).or_default();
            // Exempt units still share the resource adjustment if other units draw upkeep.
            if !exempt {
                fact.demand += i64::from(cost.upkeep);
            }
            fact.units.insert(id);
        }
    }
    if snapshot_demand {
        let demand = demand
            .into_iter()
            .filter(|(_, fact)| fact.demand > 0)
            .map(|(resource, fact)| (resource, fact.demand))
            .collect();
        game.systems
            .npc
            .city_state_assault_strategics
            .set_demand(actor, demand);
        game.systems.unit_economy.upkeep.remove(&actor);
        return;
    }
    let mut facts = BTreeMap::new();
    for (resource, mut fact) in demand {
        if fact.demand == 0 {
            continue;
        }
        let player = game.players.get_mut(actor).unwrap();
        fact.paid = player.resources.spend_available_up_to(
            &player.reserved_resources,
            resource,
            fact.demand,
        );
        crate::environment::record_unit_resource_burn(game, actor, resource, fact.paid);
        facts.insert(resource, fact);
    }
    if facts.is_empty() {
        game.systems.unit_economy.upkeep.remove(&actor);
    } else {
        game.systems.unit_economy.upkeep.insert(actor, facts);
        crate::resources::note_resource_owner_change(game, actor);
    }
}

/// Runs once during the owner's economy settlement, before purchasing power.
pub fn settle_resources(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    super::resources::collect_resources(rules, game, actor);
    pay_upkeep(rules, game, actor);
}

/// Each unit settled for a maintenance resource shares a penalty based on the fraction of
/// upkeep missed for its resource at the most recent settlement.
pub fn shortage_strength(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let Some(unit) = game.units.get(id) else {
        return 0;
    };
    let Some(cost) = rules
        .units
        .get(unit.kind)
        .and_then(|def| def.resource_cost.as_ref())
    else {
        return 0;
    };
    if cost.upkeep <= 0 {
        return 0;
    }
    game.systems
        .unit_economy
        .upkeep
        .get(&unit.owner)
        .and_then(|facts| facts.get(&cost.resource))
        .filter(|fact| fact.units.contains(&id) && fact.demand > i64::from(fact.paid))
        .map_or(0, |fact| {
            let demand = i128::from(fact.demand);
            let shortfall_percent = (demand - i128::from(fact.paid)) * 100 / demand;
            // The whole percentage is converted to a Q8 fraction before
            // scaling by the maximum strength penalty.
            let fraction_q8 = (shortfall_percent as f32 * 0.01 * 256.0) as i32;
            -(fraction_q8 * 20 / 256)
        })
}

pub fn can_heal(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    let Some(unit) = game.units.get(id) else {
        return false;
    };
    let Some(cost) = rules
        .units
        .get(unit.kind)
        .and_then(|def| def.resource_cost.as_ref())
        .filter(|cost| cost.acquisition > 0)
    else {
        return true;
    };
    // Recovery checks the acquisition resource against current stock at round close.
    // Strategic resource transfers credit this stockpile directly.
    game.players.get(unit.owner).is_some_and(|player| {
        matches!(player.kind, PlayerKind::CityState | PlayerKind::Barbarian)
            || player
                .resources
                .get(cost.resource)
                .is_some_and(|&stock| stock > 0)
    })
}

pub fn validate(rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (actor, facts) in &game.systems.unit_economy.upkeep {
        if !game.players.contains(*actor) || facts.is_empty() {
            return Err("unit upkeep references missing player or has no facts".into());
        }
        let mut seen = BTreeSet::new();
        for (resource, fact) in facts {
            if fact.units.is_empty()
                || fact.demand <= 0
                || fact.paid < 0
                || i64::from(fact.paid) > fact.demand
                || fact.units.iter().any(|id| !seen.insert(*id))
                || !rules
                    .resources
                    .get(*resource)
                    .is_some_and(|def| def.class == ResourceClass::Strategic)
            {
                return Err("invalid unit resource upkeep fact".into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        diplomacy::ArmyLevy,
        ids::PlotId,
        model::{HeldUnitFacts, Player, Unit, UnitFormation, UnplacedUnit},
        setup::{GameConfig, new_game},
    };

    #[test]
    fn stock_gold_upkeep_reads_live_paid_units_and_definitions() {
        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let owner = game.players.insert(Player {
            kind: PlayerKind::FreeCities,
            ..Player::default()
        });
        let other = game.active_player;
        let mut place = |kind| {
            game.units.insert(Unit {
                owner,
                kind,
                plot: PlotId(0),
                ..Unit::default()
            })
        };
        let scout = place(UnitKind::Scout);
        let levied = place(UnitKind::Archer);
        let held = place(UnitKind::Archer);
        game.units
            .remove_with_delayed_owner_slot(held, HeldUnitFacts::default())
            .unwrap();
        let unplaced = UnplacedUnit {
            owner,
            kind: UnitKind::Warrior,
            formation: UnitFormation::CorpsOrFleet,
            ..UnplacedUnit::default()
        };
        game.units.insert_unplaced(unplaced.clone());
        let held_unplaced = game.units.insert_unplaced(unplaced);
        game.units.remove_unplaced(held_unplaced, true).unwrap();
        game.systems.diplomacy.levies.push(ArmyLevy {
            city_state: other,
            controller: owner,
            units: vec![levied],
            expires: 1,
            paid: 0,
            returned: false,
            stock_turns_remaining: None,
        });
        rules.units.get_mut(UnitKind::Scout).unwrap().maintenance = -2;
        rules.units.get_mut(UnitKind::Warrior).unwrap().maintenance = 300;
        rules.units.get_mut(UnitKind::Archer).unwrap().maintenance = 123;
        assert_eq!(total_gold_maintenance(&rules, &game, owner), 500);

        game.units.get_mut(scout).unwrap().kind = UnitKind::Archer;
        assert_eq!(total_gold_maintenance(&rules, &game, owner), 623);

        game.systems.diplomacy.levies[0].returned = true;
        assert_eq!(total_gold_maintenance(&rules, &game, owner), 746);
        rules.units.get_mut(UnitKind::Archer).unwrap().maintenance = i32::MAX;
        assert_eq!(total_gold_maintenance(&rules, &game, owner), i32::MAX);
    }
}
