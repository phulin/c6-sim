//! Dense unit identities scoped to one installed ruleset.
use super::{
    Ruleset, UnitDef,
    compiled_construction::{
        CompiledConstruction, ResearchCompletions, ResearchPrerequisites, ResourceRequirement,
    },
    rule_catalog::{RuleCatalog, RuleEntry},
    rule_keys::rule_kind,
};
use crate::{
    civilization::{self, ContentKind, UniqueContent},
    model::Player,
};
use std::sync::Arc;

rule_kind!(
    /// A unit's ruleset key. Managed games share the installed unit key table.
    UnitKind,
    pub UnitTypeId,
    UnitTypeNames
);

/// Unit definitions stored in lexical key order and serialized as a named map.
pub type UnitCatalog = RuleCatalog<UnitDef, UnitTypeId>;

/// A map entry with a single lookup for an authored unit key.
pub type UnitEntry<'a> = RuleEntry<'a, UnitDef, UnitTypeId>;

impl UnitTypeNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        rules.units.names()
    }

    pub(crate) fn kind(self: &Arc<Self>, key: &str) -> UnitKind {
        self.resolve(key)
            .map_or_else(|| key.into(), |id| UnitKind(self.bound_key(id)))
    }
}

impl UnitCatalog {
    pub(crate) fn get_kind(&self, kind: &UnitKind) -> Option<&UnitDef> {
        self.get_by_key(&kind.0)
    }
}

pub(crate) struct CompiledUnits<'r> {
    names: Arc<UnitTypeNames>,
    entries: Vec<UnitType<'r>>,
    research: Vec<Vec<UnitResearch<'r>>>,
}

pub(crate) struct UnitType<'r> {
    pub(crate) definition: &'r UnitDef,
    pub(super) resource: Option<ResourceRequirement<'r>>,
    unique: Option<&'r UniqueContent>,
    replacements: Vec<(Option<UnitTypeId>, &'r UniqueContent)>,
}

// Within each consecutive block of 64 dense IDs, definitions with the same
// research requirements share one test. Bit order preserves catalog order.
struct UnitResearch<'r> {
    unlock: ResearchPrerequisites<'r>,
    obsolete: ResearchPrerequisites<'r>,
    mask: u64,
}

impl<'r> CompiledUnits<'r> {
    pub(super) fn with_names(
        rules: &'r Ruleset,
        names: Arc<UnitTypeNames>,
        construction: &CompiledConstruction<'r>,
    ) -> Self {
        let names = if rules.units.has_names(&names) {
            names
        } else {
            UnitTypeNames::new(rules)
        };
        let mut research: Vec<Vec<UnitResearch<'r>>> = Vec::new();
        for (id, definition) in rules.units.values().enumerate() {
            let bit = id % u64::BITS as usize;
            if bit == 0 {
                research.push(Vec::new());
            }
            let block = research.last_mut().expect("installed research block");
            let unlock = construction.compile_research(
                definition.requirements.technology.as_deref(),
                definition.requirements.civic.as_deref(),
            );
            let obsolete = construction.compile_research(
                definition.obsolete_technology.as_deref(),
                definition.obsolete_civic.as_deref(),
            );
            let mask = 1 << bit;
            if let Some(group) = block
                .iter_mut()
                .find(|group| group.unlock == unlock && group.obsolete == obsolete)
            {
                group.mask |= mask;
            } else {
                block.push(UnitResearch {
                    unlock,
                    obsolete,
                    mask,
                });
            }
        }
        let mut units = Self {
            names,
            research,
            entries: rules
                .units
                .values()
                .map(|definition| UnitType {
                    definition,
                    resource: construction
                        .compile_resource(definition.requirements.resource.as_deref()),
                    unique: None,
                    replacements: Vec::new(),
                })
                .collect(),
        };
        for (key, unique) in &rules.unique_content {
            if unique.kind != ContentKind::Unit {
                continue;
            }
            let id = units.resolve(key);
            if let Some(id) = id {
                units.entries[id.0].unique = Some(unique);
            }
            let Some(base) = unique
                .replaces
                .as_deref()
                .and_then(|base| units.resolve(base))
            else {
                continue;
            };
            let base = &mut units.entries[base.0];
            base.replacements.push((id, unique));
        }
        units
    }

    pub(crate) fn resolve(&self, key: &str) -> Option<UnitTypeId> {
        self.names.resolve(key)
    }

    pub(crate) fn get(&self, id: UnitTypeId) -> Option<&UnitType<'r>> {
        self.entries.get(id.0)
    }

    pub(super) fn kind(&self, id: UnitTypeId) -> UnitKind {
        UnitKind(self.names.bound_key(id))
    }

    pub(super) fn eligible_with_research<'a>(
        &'a self,
        research: &'a ResearchCompletions<'_>,
    ) -> impl Iterator<Item = UnitTypeId> + 'a {
        self.research
            .iter()
            .enumerate()
            .flat_map(move |(block, groups)| {
                let mut available = 0_u64;
                for group in groups {
                    if group.unlock.met(research) && !group.obsolete.any_completed(research) {
                        available |= group.mask;
                    }
                }
                std::iter::from_fn(move || {
                    if available == 0 {
                        return None;
                    }
                    let index = block * u64::BITS as usize + available.trailing_zeros() as usize;
                    available &= available - 1;
                    Some(UnitTypeId(index))
                })
            })
    }
}

impl UnitType<'_> {
    pub(super) fn available_to(&self, id: UnitTypeId, player: &Player) -> bool {
        self.unique
            .is_none_or(|unique| unique.constructible && civilization::owns(player, unique))
            && self
                .replacements
                .iter()
                .find(|(_, unique)| civilization::owns(player, unique))
                .is_none_or(|(replacement, _)| *replacement == Some(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::rule_keys::RuleKey;
    use crate::{
        civilization::{ContentAccess, ReplacementIndex},
        model::{Unit, UnitStore},
        research::membership::Domains,
        resources::ResourceTypeNames,
        rules::{DecisionRules, compiled_construction::ConstructionCatalog},
    };
    use std::{cmp::Ordering, collections::HashSet};

    #[test]
    fn bound_kinds_use_checked_domains_and_keep_lexical_identity() {
        let rules_with_keys = |keys: &[&str]| Ruleset {
            units: keys
                .iter()
                .map(|&key| (key.into(), UnitDef::default()))
                .collect(),
            ..Ruleset::default()
        };
        let first = rules_with_keys(&["before", "shared"]);
        let matching = rules_with_keys(&["before", "shared"]);
        let second = rules_with_keys(&["shared", "wrong"]);
        let mut units = UnitStore::new();
        let first_names = units.bind_types(&first);
        let unit = units.insert(Unit {
            kind: "shared".into(),
            ..Unit::default()
        });
        let bound = units.get(unit).unwrap().kind.clone();
        let named = UnitKind::from("shared");
        assert_eq!(bound.0.bound_id(&first_names), Some(UnitTypeId(1)));
        assert_eq!(bound, named);
        assert_eq!(HashSet::from([bound.clone(), named]).len(), 1);
        assert_eq!(serde_json::to_string(&bound).unwrap(), "\"shared\"");
        assert_eq!(
            serde_json::from_str::<UnitKind>("\"shared\"").unwrap(),
            bound
        );

        let matching_names = units.bind_types(&matching);
        assert!(!Arc::ptr_eq(&first_names, &matching_names));
        assert!(matching.units.has_names(&matching_names));
        assert_eq!(
            units.get(unit).unwrap().kind.0.bound_id(&matching_names),
            Some(UnitTypeId(1))
        );
        assert_eq!(units.get(unit).unwrap().kind.0.bound_id(&first_names), None);

        let removed = units.insert(Unit {
            kind: "before".into(),
            ..Unit::default()
        });
        let second_names = units.bind_types(&second);
        assert_eq!(
            units.get(unit).unwrap().kind.0.bound_id(&second_names),
            Some(UnitTypeId(0))
        );
        let rebound = &units.get(unit).unwrap().kind;
        let wrong = second_names.kind("wrong");
        assert_eq!(&bound, rebound);
        assert_eq!(bound.cmp(rebound), Ordering::Equal);
        assert_eq!(bound.cmp(&wrong), Ordering::Less);
        assert_eq!(rebound.cmp(&wrong), Ordering::Less);
        assert_eq!(HashSet::from([bound.clone(), rebound.clone()]).len(), 1);
        let removed = &units.get(removed).unwrap().kind;
        assert_eq!(removed.as_str(), "before");
        assert!(matches!(removed.0, RuleKey::Named(_)));
        let compiled = CompiledUnits::with_names(
            &second,
            second_names,
            &CompiledConstruction::new(
                &second,
                Domains::new(&second),
                ResourceTypeNames::new(&second),
            ),
        );
        assert!(std::ptr::eq(
            compiled
                .get(bound.0.id_for(&compiled.names).unwrap())
                .unwrap()
                .definition,
            &second.units["shared"]
        ));
        assert!(removed.0.id_for(&compiled.names).is_none());
    }

    #[test]
    fn city_unit_orders_share_the_live_catalog_across_commands_import_and_session() {
        use crate::{
            content::stock_ruleset,
            engine::{Command, Simulator},
            model::{Game, Production, UnitFormation, UnitOrder},
            production::QueueEdit,
            setup::{GameConfig, new_game},
        };

        let mut rules = stock_ruleset();
        let custom = "aaa_militia";
        rules
            .units
            .insert(custom.into(), rules.units["warrior"].clone());
        let rules = Arc::new(rules);
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let mut sim = Simulator::new(Arc::clone(&rules), game).unwrap();
        let found = sim
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|command| matches!(command, Command::FoundCity { .. }))
            .unwrap();
        sim.execute(actor, found).unwrap();
        let city = sim.game.players.get(actor).unwrap().cities[0];

        let militia = Production::Unit(custom.into());
        let militia_corps = Production::Unit(UnitOrder::new(custom, UnitFormation::CorpsOrFleet));
        assert_ne!(militia, militia_corps);
        let warrior = Production::Unit("warrior".into());
        let mut named = Simulator {
            rules: Arc::clone(&rules),
            game: serde_json::from_value::<Game>(serde_json::to_value(&sim.game).unwrap()).unwrap(),
        };
        {
            let mut session = sim.decision_session();
            let managed_actions = session.player_view().unwrap().action_space().unwrap();
            let authored_actions = named.player_view().unwrap().action_space().unwrap();
            assert_eq!(
                serde_json::to_vec(&managed_actions).unwrap(),
                serde_json::to_vec(&authored_actions).unwrap()
            );
            for command in [
                Command::SetProduction {
                    city,
                    production: militia.clone(),
                },
                Command::EditProductionQueue {
                    city,
                    edit: QueueEdit::Append {
                        item: warrior.clone(),
                    },
                },
            ] {
                let wire = serde_json::to_string(&command).unwrap();
                let command: Command = serde_json::from_str(&wire).unwrap();
                assert_eq!(
                    serde_json::to_value(session.execute(actor, command.clone()).unwrap()).unwrap(),
                    serde_json::to_value(named.execute(actor, command).unwrap()).unwrap(),
                );
            }
        }

        let check_bound = |game: &Game| {
            let unit = game.units.iter().next().unwrap().1;
            let RuleKey::Bound { names, .. } = &unit.kind.0 else {
                panic!("live unit kind must be bound");
            };
            let city = game.cities.get(city).unwrap();
            let investment = city.production_bank.investment(&militia).unwrap();
            assert!(std::ptr::eq(
                investment,
                city.production_bank.investment(&militia_corps).unwrap()
            ));
            for (item, key) in [
                (city.production.as_ref().unwrap(), custom),
                (&investment.item, custom),
                (&city.production_bank.queue[0], "warrior"),
            ] {
                let Production::Unit(order) = item else {
                    panic!("expected a unit production item");
                };
                assert_eq!(
                    order.kind.0.bound_id(names).unwrap(),
                    names.resolve(key).unwrap()
                );
                assert_eq!(order.as_str(), key);
            }
        };
        check_bound(&sim.game);
        let snapshot = sim.snapshot_json().unwrap();
        assert_eq!(snapshot, named.snapshot_json().unwrap());
        let mut restored = Simulator::from_snapshot_json(rules, &snapshot).unwrap();
        check_bound(&restored.game);
        check_bound(named.decision_session().game());

        let remove_active = Command::EditProductionQueue {
            city,
            edit: QueueEdit::RemoveActive,
        };
        let expected = restored.execute(actor, remove_active.clone()).unwrap();
        let mut session = sim.decision_session();
        let actual = session.execute(actor, remove_active).unwrap();
        assert_eq!(actual.events, expected.events);
        let active = session.game().cities.get(city).unwrap();
        assert_eq!(active.production, Some(warrior.clone()));
        assert!(active.production_bank.investment(&warrior).is_some());
        assert!(active.production_bank.investment(&militia).is_some());
        assert_eq!(session.game().rng, restored.game.rng);
        drop(session);
        assert_eq!(
            sim.snapshot_json().unwrap(),
            restored.snapshot_json().unwrap()
        );
    }

    #[test]
    fn custom_unit_ids_keep_key_order_and_owner_replacement_semantics() {
        let mut rules = Ruleset::default();
        for key in ["renamed", "first", "base", "district", "other_leader"] {
            rules.units.insert(key.into(), UnitDef::default());
        }
        let player = Player {
            civilization: "custom_civ".into(),
            leader: "custom_leader".into(),
            ..Player::default()
        };
        let replacement = UniqueContent {
            kind: ContentKind::Unit,
            civilization: Some(player.civilization.to_string()),
            leader: Some(player.leader.to_string()),
            replaces: Some("base".into()),
            constructible: true,
        };
        rules.unique_content.extend([
            ("renamed".into(), replacement.clone()),
            (
                "first".into(),
                UniqueContent {
                    constructible: false,
                    ..replacement.clone()
                },
            ),
            (
                "district".into(),
                UniqueContent {
                    kind: ContentKind::District,
                    ..replacement.clone()
                },
            ),
            (
                "other_leader".into(),
                UniqueContent {
                    leader: Some("different_leader".into()),
                    ..replacement
                },
            ),
        ]);
        let compiled = DecisionRules::new(
            &rules,
            UnitTypeNames::new(&rules),
            Domains::new(&rules),
            ResourceTypeNames::new(&rules),
            crate::rules::compiled_buildings::BuildingNames::new(&rules),
            crate::rules::compiled_projects::ProjectNames::new(&rules),
            &Default::default(),
        );
        let units = &compiled.units;
        assert_eq!(units.resolve("unknown"), None);
        for (index, key) in rules.units.keys().enumerate() {
            let id = units.resolve(key).unwrap();
            assert_eq!(id, UnitTypeId(index));
            assert_eq!(units.kind(id).as_str(), key);
        }
        let compare = |player: &Player, expected: &[&str]| {
            let observed = ConstructionCatalog::new(&compiled)
                .eligible_units(player)
                .map(|(key, _)| key.as_str().to_owned())
                .collect::<Vec<_>>();
            assert_eq!(observed, expected);
            let replacements = ReplacementIndex::new(&rules, player);
            let authored = ContentAccess::with_replacements(&rules, player, &replacements);
            assert_eq!(
                observed,
                rules
                    .units
                    .keys()
                    .filter(|key| authored.available(ContentKind::Unit, key))
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
            );
        };
        compare(&player, &["district", "renamed"]);
        compare(&Player::default(), &["base", "district"]);
    }
}
