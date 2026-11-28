//! Civilization and leader identities scoped to their installed ruleset.
use super::{rule_catalog::RuleCatalog, rule_keys::rule_kind};
use crate::{
    civilization::{CivilizationDef, LeaderDef},
    ids::Id,
};

rule_kind!(
    /// A civilization's stable ruleset key.
    CivilizationKind,
    pub CivilizationTypeId,
    CivilizationNames,
    bind_remembering_missing
);

rule_kind!(
    /// A leader's stable ruleset key.
    LeaderKind,
    pub LeaderTypeId,
    LeaderNames,
    bind_remembering_missing
);

/// Civilization definitions stored in lexical key order.
pub type CivilizationCatalog = RuleCatalog<CivilizationDef, CivilizationTypeId>;

/// Leader definitions stored in lexical key order.
pub type LeaderCatalog = RuleCatalog<LeaderDef, LeaderTypeId>;

impl CivilizationCatalog {
    pub(crate) fn bind_kind(&self, kind: &mut CivilizationKind) {
        kind.bind(self.name_table());
    }

    pub(crate) fn get_kind(&self, kind: &CivilizationKind) -> Option<&CivilizationDef> {
        let id = kind.0.id_for_remembering_missing(self.name_table())?;
        self.values().as_slice().get(id.index())
    }
}

impl LeaderCatalog {
    pub(crate) fn bind_kind(&self, kind: &mut LeaderKind) {
        kind.bind(self.name_table());
    }

    pub(crate) fn get_kind(&self, kind: &LeaderKind) -> Option<&LeaderDef> {
        let id = kind.0.id_for_remembering_missing(self.name_table())?;
        self.values().as_slice().get(id.index())
    }
}

impl CivilizationKind {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

impl LeaderKind {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::{super::rule_keys::RuleKey, *};
    use crate::{
        civilization::{self, Ability},
        model::{Player, PlayerKind},
        modifier::{Condition, Effect, Modifier, Target},
        rules::Ruleset,
    };
    use std::collections::{BTreeSet, HashSet};

    #[test]
    fn absent_npc_identities_keep_their_lexical_keys_and_follow_catalog_edits() {
        let rules = Ruleset::stock();
        let before = Player {
            civilization: "barbarian".into(),
            kind: PlayerKind::Barbarian,
            ..Default::default()
        };
        let mut player = before.clone();
        rules.civilizations.bind_kind(&mut player.civilization);
        rules.leaders.bind_kind(&mut player.leader);

        assert!(matches!(player.civilization.0, RuleKey::Missing(_)));
        assert!(matches!(player.leader.0, RuleKey::Missing(_)));
        let snapshot = serde_json::to_string(&player).unwrap();
        assert_eq!(snapshot, serde_json::to_string(&before).unwrap());
        let detached: Player = serde_json::from_str(&snapshot).unwrap();
        assert!(HashSet::from([before.civilization]).contains(&player.civilization));
        assert!(BTreeSet::from([before.leader]).contains(&player.leader));

        assert_eq!(civilization::abilities(&rules, &player).count(), 0);
        assert_eq!(civilization::modifiers(&rules, &player).count(), 0);

        let mut edited = rules.clone();
        edited.civilizations.insert(
            "barbarian".into(),
            CivilizationDef {
                abilities: vec![Ability::FoundingExtraTiles(2)],
                ..Default::default()
            },
        );
        edited.leaders.insert(
            "".into(),
            LeaderDef {
                modifiers: vec![Modifier {
                    target: Target::City,
                    condition: Condition::Always,
                    effect: Effect::Housing(3),
                }],
                ..Default::default()
            },
        );
        let check_authored = |player: &Player| {
            assert!(matches!(
                civilization::abilities(&edited, player).next(),
                Some(Ability::FoundingExtraTiles(2))
            ));
            assert!(matches!(
                civilization::modifiers(&edited, player)
                    .next()
                    .map(|m| &m.effect),
                Some(Effect::Housing(3))
            ));
        };
        check_authored(&detached);
        check_authored(&player);
        edited.civilizations.bind_kind(&mut player.civilization);
        edited.leaders.bind_kind(&mut player.leader);
        check_authored(&player);

        rules.civilizations.bind_kind(&mut player.civilization);
        rules.leaders.bind_kind(&mut player.leader);
        assert_eq!(civilization::abilities(&rules, &player).count(), 0);
        assert_eq!(civilization::modifiers(&rules, &player).count(), 0);
        check_authored(&player);
        assert_eq!(serde_json::to_string(&player).unwrap(), snapshot);
    }
}
