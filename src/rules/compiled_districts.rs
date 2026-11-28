//! Dense district identities scoped to one installed ruleset.
use super::{
    DistrictDef, Ruleset,
    compiled_construction::{CompiledConstruction, Prerequisites},
    rule_keys::rule_kind,
};
use crate::ids::Id;
use std::borrow::Borrow;
use std::sync::Arc;

rule_kind!(
    /// A district's ruleset key. Managed games share the installed district key table.
    DistrictKind,
    DistrictTypeId,
    DistrictTypeNames
);

impl DistrictTypeNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        Self::from_map(&rules.districts)
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.matches_map(&rules.districts)
    }

    pub(crate) fn kind(self: &Arc<Self>, id: DistrictTypeId) -> DistrictKind {
        DistrictKind(self.bound_key(id))
    }
}

impl DistrictKind {
    pub(crate) fn id_for(&self, names: &Arc<DistrictTypeNames>) -> Option<DistrictTypeId> {
        self.0.id_for(names)
    }

    pub(crate) fn unbind(&mut self) {
        self.0.unbind();
    }
}

impl PartialEq<str> for DistrictKind {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl Borrow<str> for DistrictKind {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

pub(crate) struct CompiledDistricts<'r> {
    names: Arc<DistrictTypeNames>,
    entries: Vec<(&'r DistrictDef, Prerequisites<'r>)>,
}

impl<'r> CompiledDistricts<'r> {
    pub(super) fn new(
        rules: &'r Ruleset,
        names: Arc<DistrictTypeNames>,
        construction: &CompiledConstruction<'r>,
    ) -> Self {
        let names = if names.matches(rules) {
            names
        } else {
            DistrictTypeNames::new(rules)
        };
        Self {
            names,
            entries: rules
                .districts
                .values()
                .map(|def| (def, construction.compile(&def.requirements)))
                .collect(),
        }
    }

    pub(super) fn names(&self) -> &Arc<DistrictTypeNames> {
        &self.names
    }

    pub(super) fn entry_for(
        &self,
        kind: &DistrictKind,
    ) -> Option<(&'r DistrictDef, &Prerequisites<'r>)> {
        let id = kind.id_for(&self.names)?;
        self.entries
            .get(id.index())
            .map(|(def, requirements)| (*def, requirements))
    }

    pub(super) fn iter(
        &self,
    ) -> impl Iterator<Item = (DistrictKind, &'r DistrictDef, &Prerequisites<'r>)> {
        self.entries
            .iter()
            .enumerate()
            .map(|(index, (def, requirements))| {
                (
                    self.names.kind(DistrictTypeId::from_index(index)),
                    *def,
                    requirements,
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        action_space::{ActionFamily, ActionSpace, Availability},
        engine::{Command, Simulator},
        model::{District, DistrictLayout, Game, Production},
        production::{ConstructionStatus, QueueEdit},
        research::membership::Domains,
        resources::ResourceTypeNames,
        rules::rule_keys::RuleKey,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn district_ordinals_are_checked_against_the_installed_names() {
        let mut source = Ruleset::default();
        for key in ["shared", "zipped"] {
            source.districts.insert(key.into(), DistrictDef::default());
        }
        let mut target = Ruleset::default();
        for (key, cost) in [("authored", 20), ("shared", 40)] {
            target.districts.insert(
                key.into(),
                DistrictDef {
                    cost,
                    ..DistrictDef::default()
                },
            );
        }
        let source_names = DistrictTypeNames::new(&source);
        let target_names = DistrictTypeNames::new(&target);
        let construction = CompiledConstruction::new(
            &target,
            Domains::new(&target),
            ResourceTypeNames::new(&target),
        );
        let compiled = CompiledDistricts::new(&target, Arc::clone(&source_names), &construction);
        let mut shared = source_names.kind(source_names.resolve("shared").unwrap());
        let mut zipped = source_names.kind(source_names.resolve("zipped").unwrap());
        assert_eq!(shared.0.bound_id(&source_names), Some(DistrictTypeId(0)));
        assert_eq!(compiled.entry_for(&shared).unwrap().0.cost, 40);
        assert!(compiled.entry_for(&zipped).is_none());

        shared.bind(&target_names);
        zipped.bind(&target_names);
        assert_eq!(shared.0.bound_id(&target_names), Some(DistrictTypeId(1)));
        assert!(matches!(zipped.0, RuleKey::Named(_)));
        let installed = CompiledDistricts::new(&target, Arc::clone(&target_names), &construction);
        for (index, (kind, definition, _)) in installed.iter().enumerate() {
            assert_eq!(kind.0.bound_id(&target_names), Some(DistrictTypeId(index)));
            assert!(std::ptr::eq(
                installed.entry_for(&kind).unwrap().0,
                definition
            ));
        }
        let authored = target_names.kind(DistrictTypeId(0));
        assert!(authored < shared);
        assert_eq!(shared, DistrictKind::from("shared"));
        assert_eq!(serde_json::to_string(&shared).unwrap(), "\"shared\"");
        let decoded: DistrictKind = serde_json::from_str("\"shared\"").unwrap();
        assert_eq!(decoded, shared);
        assert_eq!(decoded.0.bound_id(&target_names), None);
    }

    #[test]
    fn district_orders_bind_on_selection_and_reload_with_their_sites() {
        let custom = "authored_quarter";
        let mut rules = Ruleset::stock();
        rules.districts.insert(
            custom.into(),
            DistrictDef {
                name: "Authored Quarter".into(),
                cost: 60,
                coastal: true,
                population_required: 1,
                ..DistrictDef::default()
            },
        );
        let rules = Arc::new(rules);
        let initial = new_game(&rules, GameConfig::default()).unwrap();
        let mut managed = Simulator::new(Arc::clone(&rules), initial.clone()).unwrap();
        let mut standalone = Simulator {
            rules: Arc::clone(&rules),
            game: serde_json::from_value(serde_json::to_value(initial).unwrap()).unwrap(),
        };
        let actor = managed.game.active_player;
        let founding = managed
            .player_view()
            .unwrap()
            .founding_options()
            .next()
            .map(|option| Command::FoundCity {
                settler: option.settler,
                name: option.suggested_name,
            })
            .unwrap();

        let (city, plot) = {
            let mut session = managed.decision_session();
            session.execute(actor, founding.clone()).unwrap();
            standalone.execute(actor, founding).unwrap();
            let managed_actions = session.player_view().unwrap().action_space().unwrap();
            let standalone_actions = standalone.player_view().unwrap().action_space().unwrap();
            assert_eq!(
                serde_json::to_vec(&managed_actions).unwrap(),
                serde_json::to_vec(&standalone_actions).unwrap()
            );
            let authored_district_command = |actions: &ActionSpace| {
                actions
                    .families
                    .iter()
                    .filter_map(|family| match &family.choices {
                        ActionFamily::Base(commands)
                            if family.availability == Availability::Known => Some(commands),
                        _ => None,
                    })
                    .flatten()
                    .find(|command| {
                        matches!(command, Command::SetProduction {
                            production: Production::District { kind, layout: DistrictLayout::SinglePlot, .. },
                            ..
                        } if kind == custom)
                    })
                    .expect("authored district available on a visible owned plot")
                    .clone()
            };
            let managed_command = authored_district_command(&managed_actions);
            assert!(matches!(&managed_command, Command::SetProduction {
                production: Production::District { kind, .. }, ..
            } if matches!(kind.0, RuleKey::Bound { .. })));
            let command = authored_district_command(&standalone_actions);
            assert_eq!(managed_command, command);
            let Command::SetProduction {
                city,
                production: Production::District { plot, .. },
            } = &command
            else {
                unreachable!();
            };
            let (city, plot) = (*city, *plot);
            session.execute(actor, command.clone()).unwrap();
            standalone.execute(actor, command).unwrap();
            (city, plot)
        };
        let check = |game: &Game| {
            let names = game.systems.district_types.as_ref().unwrap();
            let city_state = game.cities.get(city).unwrap();
            let [center, placed] = city_state.districts.as_slice() else {
                panic!("expected a City Center and the newly placed district");
            };
            assert!(center < placed);
            for (id, key, status) in [
                (*center, "city_center", ConstructionStatus::Complete),
                (*placed, custom, ConstructionStatus::Placed),
            ] {
                let district = game.districts.get(id).unwrap();
                let index = rules.districts.keys().position(|name| name == key).unwrap();
                assert_eq!(district.kind.0.bound_id(names), Some(DistrictTypeId(index)));
                assert_eq!(district.construction, status);
                assert_eq!(serde_json::to_value(district).unwrap()["kind"], key);
            }
            assert_eq!(game.board.get(plot).unwrap().district, Some(*placed));
            let site = game.districts.get(*placed).unwrap();
            let current = city_state.production.as_ref().unwrap();
            for order in [
                current,
                &city_state.production_bank.investment(current).unwrap().item,
            ] {
                let Production::District { kind, plot, layout } = order else {
                    panic!("expected a district order");
                };
                assert_eq!(kind.0.bound_id(names), site.kind.0.bound_id(names));
                assert_eq!((*plot, layout), (site.plot, &site.layout));
                assert_eq!(
                    serde_json::to_value(order).unwrap()["District"]["kind"],
                    custom
                );
            }
        };
        check(&managed.game);
        assert!(
            standalone
                .game
                .districts
                .iter()
                .all(|(_, district)| { matches!(district.kind.0, RuleKey::Named(_)) })
        );
        assert_eq!(
            serde_json::to_vec(&managed.game.districts).unwrap(),
            serde_json::to_vec(&standalone.game.districts).unwrap()
        );
        assert_eq!(
            serde_json::to_vec(managed.game.cities.get(city).unwrap()).unwrap(),
            serde_json::to_vec(standalone.game.cities.get(city).unwrap()).unwrap()
        );
        let snapshot = managed.snapshot_json().unwrap();
        let imported = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
        check(&imported.game);
        assert_eq!(imported.snapshot_json().unwrap(), snapshot);

        let mut imported = imported;
        let order = serde_json::from_value(
            serde_json::to_value(
                imported
                    .game
                    .cities
                    .get(city)
                    .unwrap()
                    .production
                    .as_ref()
                    .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        imported
            .execute(
                actor,
                Command::SetProduction {
                    city,
                    production: Production::Unit("scout".into()),
                },
            )
            .unwrap();
        imported
            .execute(
                actor,
                Command::EditProductionQueue {
                    city,
                    edit: QueueEdit::Append { item: order },
                },
            )
            .unwrap();
        let check_queued = |game: &Game| {
            let names = game.systems.district_types.as_ref().unwrap();
            let c = game.cities.get(city).unwrap();
            assert_eq!(c.production_bank.queue.len(), 1);
            let queued = c.production_bank.queue.first().unwrap();
            let id = names.resolve(custom).unwrap();
            for order in [queued, &c.production_bank.investment(queued).unwrap().item] {
                assert!(matches!(order, Production::District { kind, .. }
                    if kind.0.bound_id(names) == Some(id)));
            }
        };
        check_queued(&imported.game);
        let queued_snapshot = imported.snapshot_json().unwrap();
        let imported = Simulator::from_snapshot_json(Arc::clone(&rules), &queued_snapshot).unwrap();
        check_queued(&imported.game);
        assert_eq!(imported.snapshot_json().unwrap(), queued_snapshot);

        let mut game = imported.game;
        let unknown = game.insert_district(District {
            kind: "uninstalled_authored_kind".into(),
            ..District::default()
        });
        assert!(
            game.districts
                .get(unknown)
                .unwrap()
                .kind
                .0
                .bound_id(game.systems.district_types.as_ref().unwrap())
                .is_none()
        );
    }
}
