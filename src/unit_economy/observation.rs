//! Evaluate upgrade commands from the actor's own unit and treasury facts.
use super::plan_upgrade_at_speed;
use crate::{engine::Command, rules::Ruleset, visibility::Observation};

pub fn observed_upgrades(rules: &Ruleset, view: &Observation) -> Vec<Command> {
    let (Some(tactics), Some(trade)) = (&view.domains.tactics, &view.domains.trade) else {
        return Vec::new();
    };
    if !view.player.policies.is_empty() && view.domains.ordinary_content.is_none() {
        return Vec::new();
    }
    let eligible_policies = view
        .player
        .policies
        .iter()
        .filter(|key| crate::ordinary_content::observed_policy_active(view, key))
        .cloned()
        .collect();
    view.units
        .iter()
        .filter_map(|(id, unit_view)| {
            let unit = unit_view
                .owned
                .as_ref()
                .filter(|unit| unit.owner == view.player_id)?;
            let facts = *view.upgrade_facts.get(id)?;
            if tactics.liberation.contains_key(id)
                || trade.routes.iter().any(|route| route.trader == *id)
            {
                return None;
            }
            let friendly_territory = view.visible.contains(&unit.plot)
                && view.known_tiles.get(&unit.plot).is_some_and(|tile| {
                    crate::territory::from_observation(view, tile.owner).is_friendly()
                });
            plan_upgrade_at_speed(
                rules,
                unit,
                &view.player,
                friendly_territory,
                &eligible_policies,
                facts,
                view.game_speed_percent.unwrap_or(100),
            )
            .ok()
            .map(|_| Command::UpgradeUnit { unit: *id })
        })
        .collect()
}
