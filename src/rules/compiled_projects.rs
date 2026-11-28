//! Dense project identities scoped to one installed ruleset.
use super::{
    ProjectDef, Ruleset,
    compiled_construction::{CompiledConstruction, Prerequisites},
    compiled_districts::{DistrictTypeId, DistrictTypeNames},
    rule_keys::rule_kind,
};
use crate::ids::Id;
use std::{borrow::Borrow, sync::Arc};

rule_kind!(
    /// A project's ruleset key. Managed games share the installed project key table.
    ProjectKind,
    ProjectId,
    ProjectNames
);

impl Borrow<str> for ProjectKind {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq<str> for ProjectKind {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl ProjectNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        Self::from_map(&rules.projects)
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.matches_map(&rules.projects)
    }
}

pub(crate) struct CompiledProjects<'r> {
    names: Arc<ProjectNames>,
    entries: Vec<ProjectType<'r>>,
}

pub(super) struct ProjectType<'r> {
    pub(super) definition: &'r ProjectDef,
    pub(super) prerequisites: Prerequisites<'r>,
    // The definition records whether an unresolved district was required.
    pub(super) required_district: Option<DistrictTypeId>,
}

impl<'r> CompiledProjects<'r> {
    pub(super) fn with_names(
        rules: &'r Ruleset,
        names: Arc<ProjectNames>,
        construction: &CompiledConstruction<'r>,
        district_names: &DistrictTypeNames,
    ) -> Self {
        let names = if names.matches(rules) {
            names
        } else {
            ProjectNames::new(rules)
        };
        Self {
            names,
            entries: rules
                .projects
                .values()
                .map(|definition| ProjectType {
                    definition,
                    prerequisites: construction.compile(&definition.requirements),
                    required_district: definition
                        .district
                        .as_deref()
                        .and_then(|key| district_names.resolve(key)),
                })
                .collect(),
        }
    }

    pub(super) fn definition_for(&self, kind: &ProjectKind) -> Option<&'r ProjectDef> {
        Some(self.entry_for(kind)?.definition)
    }

    pub(super) fn entry_for(&self, kind: &ProjectKind) -> Option<&ProjectType<'r>> {
        self.get(kind.0.id_for(&self.names)?)
    }

    pub(super) fn get(&self, id: ProjectId) -> Option<&ProjectType<'r>> {
        self.entries.get(id.index())
    }

    pub(super) fn kind(&self, id: ProjectId) -> ProjectKind {
        ProjectKind(self.names.bound_key(id))
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (ProjectId, &ProjectType<'r>)> {
        self.entries
            .iter()
            .enumerate()
            .map(|(index, project)| (ProjectId::from_index(index), project))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::{Command, Simulator, complete_city_production},
        model::{Game, Production},
        production::{self, QueueEdit},
        research::membership::Domains,
        resources::ResourceTypeNames,
        rules::rule_keys::RuleKey,
        setup::{GameConfig, new_game},
        unit_economy::ResourcePayment,
    };
    use std::collections::{BTreeMap, HashMap};

    #[test]
    fn project_identity_checks_domains_and_preserves_lexical_order() {
        let rules_with_keys = |keys: &[&str]| Ruleset {
            projects: keys
                .iter()
                .map(|&key| (key.into(), ProjectDef::default()))
                .collect(),
            ..Ruleset::default()
        };
        let first = rules_with_keys(&["aaa", "shared"]);
        let second = rules_with_keys(&["shared", "zzz"]);
        let first_names = ProjectNames::new(&first);
        let second_names = ProjectNames::new(&second);
        let named = ProjectKind::from("shared");
        let mut older = named.clone();
        let mut removed = ProjectKind::from("aaa");
        older.bind(&first_names);
        removed.bind(&first_names);
        let mut current = older.clone();
        current.bind(&second_names);

        assert_eq!(older.0.bound_id(&first_names), Some(ProjectId(1)));
        assert_eq!(current.0.bound_id(&second_names), Some(ProjectId(0)));
        assert_eq!(older.0.bound_id(&second_names), None);
        assert_eq!(older, current);
        assert_eq!(named, older);
        let last = ProjectKind(second_names.bound_key(ProjectId(1)));
        assert!(older < last);
        assert!(current < last);
        assert!(named < last);
        let costs = HashMap::from([(older.clone(), 40)]);
        assert_eq!(costs.get(&current), Some(&40));
        assert_eq!(costs.get(&named), Some(&40));
        assert_eq!(costs.get("shared"), Some(&40));
        let restrictions = BTreeMap::from([(last, false), (current, true)]);
        assert_eq!(restrictions.get(&older), Some(&true));
        assert_eq!(restrictions.get("shared"), Some(&true));
        assert_eq!(
            serde_json::to_string(&restrictions).unwrap(),
            r#"{"shared":true,"zzz":false}"#
        );

        removed.bind(&second_names);
        assert!(matches!(removed.0, RuleKey::Named(_)));
        assert_eq!(removed.as_str(), "aaa");
        let compiled = CompiledProjects::with_names(
            &second,
            second_names,
            &CompiledConstruction::new(
                &second,
                Domains::new(&second),
                ResourceTypeNames::new(&second),
            ),
            &DistrictTypeNames::new(&second),
        );
        assert!(std::ptr::eq(
            compiled.definition_for(&older).unwrap(),
            &second.projects["shared"]
        ));
        assert!(compiled.definition_for(&removed).is_none());
    }

    #[test]
    fn managed_project_orders_keep_work_payments_and_named_wire_data() {
        const PAID: &str = "aaa_paid_project";
        const OTHER: &str = "zzz_other_project";
        const COST: i32 = 800;
        const WORK: i32 = 290;
        let mut rules = Ruleset::stock();
        rules.projects.insert(
            PAID.into(),
            ProjectDef {
                cost: COST,
                start_resource: Some(ResourcePayment {
                    amount: 5,
                    resource: "iron".into(),
                }),
                ..Default::default()
            },
        );
        rules.projects.insert(
            OTHER.into(),
            ProjectDef {
                cost: 1_200,
                ..Default::default()
            },
        );
        let rules = Arc::new(rules);
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let mut managed = Simulator::new(Arc::clone(&rules), game).unwrap();
        let found = managed
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|command| matches!(command, Command::FoundCity { .. }))
            .unwrap();
        managed.execute(actor, found).unwrap();
        let player = managed.game.players.get_mut(actor).unwrap();
        player.resources.insert("iron".into(), 10);
        let city = player.cities[0];
        let mut authored = Simulator {
            rules: Arc::clone(&rules),
            game: serde_json::from_value::<Game>(serde_json::to_value(&managed.game).unwrap())
                .unwrap(),
        };

        let paid = Production::Project(PAID.into());
        let other = Production::Project(OTHER.into());
        assert_eq!(
            serde_json::to_string(&paid).unwrap(),
            r#"{"Project":"aaa_paid_project"}"#
        );
        let set = Command::SetProduction {
            city,
            production: paid.clone(),
        };
        let edit = |edit| Command::EditProductionQueue { city, edit };
        let execute = |managed: &mut Simulator, authored: &mut Simulator, command: Command| {
            let mut session = managed.decision_session();
            let managed_actions = session.player_view().unwrap().action_space().unwrap();
            let authored_actions = authored.player_view().unwrap().action_space().unwrap();
            assert_eq!(
                serde_json::to_vec(&managed_actions).unwrap(),
                serde_json::to_vec(&authored_actions).unwrap()
            );
            assert!(managed_actions.contains(&command));
            let command: Command =
                serde_json::from_slice(&serde_json::to_vec(&command).unwrap()).unwrap();
            assert_eq!(
                serde_json::to_value(session.execute(actor, command.clone()).unwrap()).unwrap(),
                serde_json::to_value(authored.execute(actor, command).unwrap()).unwrap()
            );
        };
        execute(&mut managed, &mut authored, set);
        for game in [&mut managed.game, &mut authored.game] {
            production::add(&rules, game, city, WORK).unwrap();
        }
        execute(
            &mut managed,
            &mut authored,
            edit(QueueEdit::Append {
                item: other.clone(),
            }),
        );
        execute(
            &mut managed,
            &mut authored,
            edit(QueueEdit::SwapActive { index: 0 }),
        );

        let check_bound = |game: &Game| {
            let names = game.systems.project_names.as_ref().unwrap();
            let city = game.cities.get(city).unwrap();
            let held = city.production_bank.investment(&paid).unwrap();
            assert_eq!(held.invested, WORK);
            assert!(held.upfront_resources.is_empty());
            assert_eq!(city.production, Some(other.clone()));
            assert_eq!(city.production_bank.queue, std::slice::from_ref(&paid));
            for (item, key) in [
                (city.production.as_ref().unwrap(), OTHER),
                (&city.production_bank.queue[0], PAID),
                (&held.item, PAID),
            ] {
                let Production::Project(kind) = item else {
                    panic!("expected a project order");
                };
                assert_eq!(kind.0.bound_id(names), Some(names.resolve(key).unwrap()));
                assert_eq!(kind.as_str(), key);
            }
        };
        check_bound(&managed.game);
        let snapshot = managed.snapshot_json().unwrap();
        assert_eq!(snapshot, authored.snapshot_json().unwrap());
        let mut restored = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
        check_bound(&restored.game);

        execute(&mut restored, &mut authored, edit(QueueEdit::RemoveActive));
        assert_eq!(production::progress(&restored.game, city), WORK);
        assert_eq!(
            restored.game.players.get(actor).unwrap().resources["iron"],
            5
        );
        execute(
            &mut restored,
            &mut authored,
            edit(QueueEdit::Append { item: paid.clone() }),
        );
        for sim in [&mut restored, &mut authored] {
            production::add(&rules, &mut sim.game, city, COST - WORK).unwrap();
            assert!(complete_city_production(
                &rules,
                &mut sim.game,
                city,
                &mut Vec::new()
            ));
            let city_state = sim.game.cities.get(city).unwrap();
            assert_eq!(city_state.production, Some(paid.clone()));
            assert_eq!(city_state.completed_projects[PAID], 1);
            assert_eq!(city_state.production_bank.invested(&paid), 0);
            let player = sim.game.players.get(actor).unwrap();
            assert_eq!(player.resources["iron"], 5);
            assert_eq!(player.reserved_resources["iron"], 5);
        }
        assert_eq!(
            restored.snapshot_json().unwrap(),
            authored.snapshot_json().unwrap()
        );
        let names = restored.game.systems.project_names.as_ref().unwrap();
        let completed = &restored.game.cities.get(city).unwrap().completed_projects;
        let (kind, _) = completed.get_key_value(PAID).unwrap();
        assert_eq!(kind.0.bound_id(names), names.resolve(PAID));

        // Authoring and older snapshots use the same string-keyed object.
        authored
            .game
            .cities
            .get_mut(city)
            .unwrap()
            .completed_projects
            .insert(OTHER.into(), 2);
        let snapshot = authored.snapshot_json().unwrap();
        assert!(
            snapshot
                .contains(r#""completed_projects":{"aaa_paid_project":1,"zzz_other_project":2}"#)
        );
        let unknown = snapshot.replace(OTHER, "unknown_project");
        let error = Simulator::from_snapshot_json(Arc::clone(&rules), &unknown)
            .err()
            .unwrap();
        assert!(matches!(
            error,
            crate::engine::Error::Snapshot(reason) if reason == "unknown completed project"
        ));

        let mut restored = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
        assert_eq!(restored.snapshot_json().unwrap(), snapshot);
        let old_names = Arc::clone(restored.game.systems.project_names.as_ref().unwrap());
        let assert_bound = |game: &Game| {
            let names = game.systems.project_names.as_ref().unwrap();
            let completed = &game.cities.get(city).unwrap().completed_projects;
            for (key, count) in [(PAID, 1), (OTHER, 2)] {
                let (kind, stored_count) = completed.get_key_value(key).unwrap();
                assert_eq!(*stored_count, count);
                assert_eq!(kind.0.bound_id(names), names.resolve(key));
            }
        };
        assert_bound(&restored.game);

        Arc::make_mut(&mut restored.rules)
            .projects
            .insert("000_earlier_project".into(), ProjectDef::default());
        restored.decision_session();
        let names = restored.game.systems.project_names.as_ref().unwrap();
        assert_ne!(names.resolve(PAID), old_names.resolve(PAID));
        assert_bound(&restored.game);
    }
}
