//! Dense government identities scoped to an installed ruleset.
use super::{Ruleset, rule_keys::rule_kind};
use crate::ids::Id;
use std::{
    borrow::Borrow,
    sync::{Arc, OnceLock},
};

// These lexical positions also index the compact stock adoption history.
pub(crate) const STOCK_NAMES: [&str; 13] = [
    "autocracy",
    "chiefdom",
    "classical_republic",
    "communism",
    "corporate_libertarianism",
    "democracy",
    "digital_democracy",
    "fascism",
    "merchant_republic",
    "monarchy",
    "oligarchy",
    "synthetic_technocracy",
    "theocracy",
];
static STOCK_CATALOG: OnceLock<Arc<GovernmentNames>> = OnceLock::new();

rule_kind!(
    /// A government's stable ruleset key.
    GovernmentKind,
    GovernmentTypeId,
    GovernmentNames
);

impl Borrow<str> for GovernmentKind {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq<str> for GovernmentKind {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl GovernmentKind {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn in_catalog(key: &str, names: Option<&Arc<GovernmentNames>>) -> Self {
        names
            .and_then(|names| names.resolve(key).map(|id| Self(names.bound_key(id))))
            .unwrap_or_else(|| key.into())
    }

    pub(crate) fn stock_index(&self) -> Option<usize> {
        self.0.bound_id(STOCK_CATALOG.get()?).map(Id::index)
    }

    pub(crate) fn needs_binding(&self, names: &Arc<GovernmentNames>) -> bool {
        match &self.0 {
            super::rule_keys::RuleKey::Bound { .. } => self.0.bound_id(names).is_none(),
            super::rule_keys::RuleKey::Named(key) => names.resolve(key.as_ref()).is_some(),
        }
    }

    #[cfg(test)]
    pub(crate) fn bound_id(&self, names: &Arc<GovernmentNames>) -> Option<GovernmentTypeId> {
        self.0.bound_id(names)
    }
}

impl GovernmentNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        if rules.governments.keys().map(String::as_str).eq(STOCK_NAMES) {
            return Arc::clone(STOCK_CATALOG.get_or_init(|| {
                Self::from_keys(STOCK_NAMES.into_iter().map(String::from).collect())
            }));
        }
        Self::from_map(&rules.governments)
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.matches_map(&rules.governments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command, Simulator,
        rules::GovernmentDef,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn managed_government_transitions_rebind_named_snapshots_and_edited_catalogs() {
        const AUTHORED: &str = "custom_government";
        let mut rules = Ruleset::stock();
        rules.governments.insert(
            AUTHORED.into(),
            GovernmentDef {
                tier: 1,
                ..Default::default()
            },
        );
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let names = game.systems.government_names.as_ref().unwrap();
        let player = game.players.get_mut(actor).unwrap();
        assert_eq!(player.government.bound_id(names), names.resolve("chiefdom"));
        player.free_configuration = true;

        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        sim.decision_session()
            .execute(
                actor,
                Command::SetGovernment {
                    government: AUTHORED.into(),
                },
            )
            .unwrap();
        let old_names = Arc::clone(sim.game.systems.government_names.as_ref().unwrap());
        let old_kind = sim.game.players.get(actor).unwrap().government.clone();
        assert_eq!(old_kind.bound_id(&old_names), old_names.resolve(AUTHORED));
        let player = serde_json::to_value(sim.game.players.get(actor).unwrap()).unwrap();
        assert_eq!(player["government"], AUTHORED);
        assert_eq!(
            player["government_history"],
            serde_json::json!({"chiefdom": 1, "custom_government": 1})
        );
        assert_eq!(
            player["last_adopted_government_by_tier"],
            serde_json::json!({"1": AUTHORED})
        );

        let snapshot = sim.snapshot_json().unwrap();
        let mut restored =
            Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
        assert_eq!(restored.snapshot_json().unwrap(), snapshot);
        let names = restored.game.systems.government_names.as_ref().unwrap();
        let player = restored.game.players.get(actor).unwrap();
        assert_eq!(player.government.bound_id(names), names.resolve(AUTHORED));
        assert_eq!(
            player.last_adopted_government_by_tier[&1].bound_id(names),
            names.resolve(AUTHORED)
        );

        Arc::make_mut(&mut restored.rules)
            .governments
            .insert("aaa_new_government".into(), GovernmentDef::default());
        drop(restored.decision_session());
        let names = restored.game.systems.government_names.as_ref().unwrap();
        let player = restored.game.players.get(actor).unwrap();
        assert_ne!(names.resolve(AUTHORED), old_names.resolve(AUTHORED));
        assert_eq!(old_kind.bound_id(names), None);
        assert_eq!(player.government, old_kind);
        assert_eq!(player.government.bound_id(names), names.resolve(AUTHORED));
        assert_eq!(
            player.last_adopted_government_by_tier[&1].bound_id(names),
            names.resolve(AUTHORED)
        );
        assert_eq!(player.government_history[AUTHORED], 1);
    }
}
