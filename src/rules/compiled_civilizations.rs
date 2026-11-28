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
        Simulator,
        civilization::{self, Ability, CivilizationSelection},
        model::{Game, Player, PlayerKind},
        modifier::{Condition, Effect, Modifier, Target},
        rules::Ruleset,
        setup::{GameConfig, new_game_with_roster},
    };
    use std::{
        collections::{BTreeMap, BTreeSet, HashSet},
        sync::Arc,
    };

    #[test]
    fn definition_lookup_tracks_authored_catalog_changes() {
        let mut rules = Ruleset::default();
        let modifier = |amount| Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::Housing(amount),
        };
        rules.civilizations.insert(
            "custom_civilization".into(),
            CivilizationDef {
                abilities: vec![
                    Ability::FoundingExtraTiles(1),
                    Ability::FoundingExtraTiles(2),
                ],
                modifiers: vec![modifier(1)],
                ..Default::default()
            },
        );
        rules.leaders.insert(
            "custom_leader".into(),
            LeaderDef {
                abilities: vec![Ability::FoundingExtraTiles(3)],
                modifiers: vec![modifier(2)],
                ..Default::default()
            },
        );
        let mut player = Player {
            civilization: "custom_civilization".into(),
            leader: "custom_leader".into(),
            ..Default::default()
        };
        let extra_tiles = |rules: &Ruleset, player: &Player| {
            civilization::abilities(rules, player)
                .map(|ability| match ability {
                    Ability::FoundingExtraTiles(extra) => *extra,
                    _ => panic!("unexpected ability"),
                })
                .collect::<Vec<_>>()
        };
        let housing = |rules: &Ruleset, player: &Player| {
            civilization::modifiers(rules, player)
                .map(|modifier| match modifier.effect {
                    Effect::Housing(amount) => amount,
                    _ => panic!("unexpected modifier"),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(extra_tiles(&rules, &player), [1, 2, 3]);
        assert_eq!(housing(&rules, &player), [1, 2]);
        rules.civilizations.bind_kind(&mut player.civilization);
        rules.leaders.bind_kind(&mut player.leader);
        let civ_names = rules.civilizations.name_table();
        let leader_names = rules.leaders.name_table();
        assert_eq!(
            player.civilization.0.bound_id(civ_names),
            civ_names.resolve("custom_civilization")
        );
        assert_eq!(
            player.leader.0.bound_id(leader_names),
            leader_names.resolve("custom_leader")
        );
        assert_eq!(extra_tiles(&rules, &player), [1, 2, 3]);
        assert_eq!(housing(&rules, &player), [1, 2]);

        let mut edited = rules.clone();
        edited
            .civilizations
            .get_mut("custom_civilization")
            .unwrap()
            .abilities
            .push(Ability::FoundingExtraTiles(4));
        assert_eq!(extra_tiles(&edited, &player), [1, 2, 4, 3]);
        assert_eq!(extra_tiles(&rules, &player), [1, 2, 3]);
        edited
            .civilizations
            .insert("before".into(), CivilizationDef::default());
        edited.leaders.insert("before".into(), LeaderDef::default());
        let new_civ_names = edited.civilizations.name_table();
        let new_leader_names = edited.leaders.name_table();
        assert_ne!(
            new_civ_names.resolve("custom_civilization"),
            civ_names.resolve("custom_civilization")
        );
        assert_ne!(
            new_leader_names.resolve("custom_leader"),
            leader_names.resolve("custom_leader")
        );
        assert_eq!(player.civilization.0.bound_id(new_civ_names), None);
        assert_eq!(player.leader.0.bound_id(new_leader_names), None);
        assert_eq!(extra_tiles(&edited, &player), [1, 2, 4, 3]);
        assert_eq!(housing(&edited, &player), [1, 2]);
        edited.civilizations.remove("custom_civilization");
        edited.leaders.remove("custom_leader");
        assert!(extra_tiles(&edited, &player).is_empty());
        assert!(housing(&edited, &player).is_empty());
        edited.civilizations.bind_kind(&mut player.civilization);
        edited.leaders.bind_kind(&mut player.leader);
        assert_eq!(player.civilization, "custom_civilization");
        assert_eq!(player.leader, "custom_leader");
        assert_eq!(player.civilization.0.bound_id(civ_names), None);
        assert_eq!(player.leader.0.bound_id(leader_names), None);
        assert_eq!(extra_tiles(&rules, &player), [1, 2, 3]);
    }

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

    #[test]
    fn authored_catalogs_and_live_identities_keep_the_lexical_save_format() {
        let mut rules = Ruleset::stock();
        rules.civilizations.insert(
            "custom_civilization".into(),
            CivilizationDef {
                name: "Custom Civilization".into(),
                default_leader: "custom_leader".into(),
                ..Default::default()
            },
        );
        rules.leaders.insert(
            "custom_leader".into(),
            LeaderDef {
                name: "Custom Leader".into(),
                civilizations: vec!["custom_civilization".into()],
                ..Default::default()
            },
        );
        let json = serde_json::to_value(&rules).unwrap();
        let civilizations: BTreeMap<String, CivilizationDef> =
            serde_json::from_value(json["civilizations"].clone()).unwrap();
        let leaders: BTreeMap<String, LeaderDef> =
            serde_json::from_value(json["leaders"].clone()).unwrap();
        assert_eq!(
            serde_json::to_string(&rules.civilizations).unwrap(),
            serde_json::to_string(&civilizations).unwrap()
        );
        assert_eq!(
            serde_json::to_string(&rules.leaders).unwrap(),
            serde_json::to_string(&leaders).unwrap()
        );
        let rules = Arc::new(serde_json::from_value::<Ruleset>(json).unwrap());

        let game = new_game_with_roster(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 1,
                ..Default::default()
            },
            &[
                CivilizationSelection {
                    civilization: "custom_civilization".into(),
                    leader: "custom_leader".into(),
                },
                CivilizationSelection {
                    civilization: "rome".into(),
                    leader: "trajan".into(),
                },
            ],
        )
        .unwrap();
        let civ_names = rules.civilizations.name_table();
        let leader_names = rules.leaders.name_table();
        for (_, player) in game.players.iter() {
            let json = serde_json::to_value(player).unwrap();
            assert_eq!(json["civilization"], player.civilization.as_str());
            assert_eq!(json["leader"], player.leader.as_str());
            match player.kind {
                PlayerKind::Major => {
                    assert_eq!(
                        player.civilization.0.bound_id(civ_names),
                        civ_names.resolve(player.civilization.as_str())
                    );
                    assert_eq!(
                        player.leader.0.bound_id(leader_names),
                        leader_names.resolve(player.leader.as_str())
                    );
                }
                PlayerKind::Barbarian => {
                    assert_eq!(player.civilization, "barbarian");
                    assert!(player.leader.is_empty());
                }
                PlayerKind::FreeCities => {
                    assert!(player.civilization.is_empty());
                    assert!(player.leader.is_empty());
                }
                PlayerKind::CityState => {
                    assert!(
                        crate::diplomacy::city_state_definition(player.civilization.as_str())
                            .is_some()
                    );
                    assert!(player.leader.is_empty());
                }
            }
        }
        let actor = game.active_player;
        let serialized = serde_json::to_string(&game).unwrap();
        let loaded: Game = serde_json::from_str(&serialized).unwrap();
        assert_eq!(serde_json::to_string(&loaded).unwrap(), serialized);
        assert_eq!(
            loaded
                .players
                .get(actor)
                .unwrap()
                .civilization
                .0
                .bound_id(civ_names),
            None
        );

        let sim = Simulator::new(Arc::clone(&rules), loaded).unwrap();
        let snapshot = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
        assert_eq!(restored.snapshot_json().unwrap(), snapshot);
        let player = restored.game.players.get(actor).unwrap();
        assert_eq!(
            player.civilization.0.bound_id(civ_names),
            civ_names.resolve("custom_civilization")
        );
        assert_eq!(
            player.leader.0.bound_id(leader_names),
            leader_names.resolve("custom_leader")
        );
    }
}
