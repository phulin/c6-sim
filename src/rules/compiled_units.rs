//! Dense unit identities scoped to one installed ruleset.
use super::{
    Ruleset, UnitDef,
    compiled_construction::{CompiledConstruction, Prerequisites, ResearchPrerequisites},
};
use crate::{
    civilization::{self, ContentKind, UniqueContent},
    model::{Key, Player},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    cmp::Ordering,
    fmt,
    hash::{Hash, Hasher},
    ops::Deref,
    sync::Arc,
};

/// An ordinal in the installed unit catalog's lexical key order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct UnitTypeId(usize);

/// A unit's ruleset key. Managed games share the installed unit key table.
#[derive(Clone)]
pub struct UnitKind(UnitKindRepr);

#[derive(Clone)]
enum UnitKindRepr {
    Named(Box<str>),
    Bound {
        names: Arc<UnitTypeNames>,
        id: UnitTypeId,
    },
}

impl UnitKind {
    pub fn as_str(&self) -> &str {
        match &self.0 {
            UnitKindRepr::Named(key) => key,
            UnitKindRepr::Bound { names, id } => &names.keys[id.0],
        }
    }

    fn bound_id(&self, domain: &Arc<UnitTypeNames>) -> Option<UnitTypeId> {
        match &self.0 {
            UnitKindRepr::Bound { names, id } if Arc::ptr_eq(names, domain) => Some(*id),
            _ => None,
        }
    }

    pub(crate) fn bind(&mut self, names: &Arc<UnitTypeNames>) {
        if self.bound_id(names).is_some() {
            return;
        }
        if let Some(id) = names.resolve(self.as_str()) {
            *self = names.bound_kind(id);
        } else if matches!(self.0, UnitKindRepr::Bound { .. }) {
            *self = self.as_str().into();
        }
    }
}

impl Default for UnitKind {
    fn default() -> Self {
        "".into()
    }
}

impl Deref for UnitKind {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl From<Key> for UnitKind {
    fn from(key: Key) -> Self {
        Self(UnitKindRepr::Named(key.into_boxed_str()))
    }
}

impl From<&str> for UnitKind {
    fn from(key: &str) -> Self {
        Self(UnitKindRepr::Named(key.into()))
    }
}

impl From<&Key> for UnitKind {
    fn from(key: &Key) -> Self {
        key.as_str().into()
    }
}

impl fmt::Debug for UnitKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), formatter)
    }
}

impl fmt::Display for UnitKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl PartialEq for UnitKind {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl PartialEq<&str> for UnitKind {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<Key> for UnitKind {
    fn eq(&self, other: &Key) -> bool {
        self.as_str() == other
    }
}

impl Eq for UnitKind {}

impl Ord for UnitKind {
    fn cmp(&self, other: &Self) -> Ordering {
        if let UnitKindRepr::Bound { names, id } = &self.0
            && let Some(other_id) = other.bound_id(names)
        {
            return id.cmp(&other_id);
        }
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for UnitKind {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for UnitKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl Serialize for UnitKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for UnitKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Into::into)
    }
}

#[derive(Debug)]
pub(crate) struct UnitTypeNames {
    keys: Box<[Key]>,
}

impl UnitTypeNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        Arc::new(Self {
            keys: rules.units.keys().cloned().collect(),
        })
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.keys.len() == rules.units.len() && self.keys.iter().eq(rules.units.keys())
    }

    fn resolve(&self, key: &str) -> Option<UnitTypeId> {
        self.keys
            .binary_search_by(|probe| probe.as_str().cmp(key))
            .ok()
            .map(UnitTypeId)
    }

    pub(crate) fn kind(self: &Arc<Self>, key: &str) -> UnitKind {
        self.resolve(key)
            .map_or_else(|| key.into(), |id| self.bound_kind(id))
    }

    fn bound_kind(self: &Arc<Self>, id: UnitTypeId) -> UnitKind {
        UnitKind(UnitKindRepr::Bound {
            names: Arc::clone(self),
            id,
        })
    }
}

pub(crate) struct CompiledUnits<'r> {
    names: Arc<UnitTypeNames>,
    entries: Vec<UnitType<'r>>,
}

pub(crate) struct UnitType<'r> {
    pub(crate) definition: &'r UnitDef,
    pub(super) prerequisites: Prerequisites<'r>,
    pub(super) obsolete: ResearchPrerequisites<'r>,
    unique: Option<&'r UniqueContent>,
    replacements: Vec<(Option<UnitTypeId>, &'r UniqueContent)>,
}

impl<'r> CompiledUnits<'r> {
    pub(super) fn with_names(
        rules: &'r Ruleset,
        names: Arc<UnitTypeNames>,
        construction: &CompiledConstruction<'r>,
    ) -> Self {
        let names = if names.matches(rules) {
            names
        } else {
            UnitTypeNames::new(rules)
        };
        let mut units = Self {
            names,
            entries: rules
                .units
                .values()
                .map(|definition| UnitType {
                    definition,
                    prerequisites: construction.compile(&definition.requirements),
                    obsolete: construction.compile_research(
                        definition.obsolete_technology.as_deref(),
                        definition.obsolete_civic.as_deref(),
                    ),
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
        self.names.bound_kind(id)
    }

    pub(crate) fn definition_for(&self, kind: &UnitKind) -> Option<&'r UnitDef> {
        let id = kind
            .bound_id(&self.names)
            .or_else(|| self.resolve(kind.as_str()))?;
        Some(self.get(id)?.definition)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (UnitTypeId, &UnitType<'r>)> {
        self.entries
            .iter()
            .enumerate()
            .map(|(i, unit)| (UnitTypeId(i), unit))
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
    use crate::{
        civilization::ContentAccess,
        model::{Unit, UnitStore},
        research::membership::Domains,
        resources::ResourceTypeNames,
        rules::{DecisionRules, compiled_construction::ConstructionCatalog},
    };
    use std::collections::HashSet;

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
        let second = rules_with_keys(&["shared", "wrong"]);
        let mut units = UnitStore::new();
        let first_names = units.bind_types(&first);
        let unit = units.insert(Unit {
            kind: "shared".into(),
            ..Unit::default()
        });
        let bound = units.get(unit).unwrap().kind.clone();
        let named = UnitKind::from("shared");
        assert_eq!(bound.bound_id(&first_names), Some(UnitTypeId(1)));
        assert_eq!(bound, named);
        assert_eq!(HashSet::from([bound.clone(), named]).len(), 1);
        assert_eq!(serde_json::to_string(&bound).unwrap(), "\"shared\"");
        assert_eq!(
            serde_json::from_str::<UnitKind>("\"shared\"").unwrap(),
            bound
        );

        let removed = units.insert(Unit {
            kind: "before".into(),
            ..Unit::default()
        });
        let second_names = units.bind_types(&second);
        assert_eq!(
            units.get(unit).unwrap().kind.bound_id(&second_names),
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
        assert!(matches!(removed.0, UnitKindRepr::Named(_)));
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
            compiled.definition_for(&bound).unwrap(),
            &second.units["shared"]
        ));
        assert!(compiled.definition_for(removed).is_none());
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
            .decision_frame()
            .unwrap()
            .action_space()
            .representative_commands()
            .into_iter()
            .find(|command| matches!(command, Command::FoundCity { .. }))
            .unwrap();
        sim.execute(actor, found).unwrap();
        let city = sim.game.players.get(actor).unwrap().cities[0];

        let militia = Production::Unit(custom.into());
        let warrior = Production::Unit("warrior".into());
        let mut named = Simulator {
            rules: Arc::clone(&rules),
            game: serde_json::from_value::<Game>(serde_json::to_value(&sim.game).unwrap()).unwrap(),
        };
        {
            let mut session = sim.decision_session();
            let managed_frame = session.decision_frame().unwrap();
            let authored_frame = named.decision_frame().unwrap();
            assert_eq!(
                serde_json::to_vec(managed_frame.observation()).unwrap(),
                serde_json::to_vec(authored_frame.observation()).unwrap()
            );
            assert_eq!(
                serde_json::to_vec(managed_frame.action_space()).unwrap(),
                serde_json::to_vec(authored_frame.action_space()).unwrap()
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
            let UnitKindRepr::Bound { names, .. } = &unit.kind.0 else {
                panic!("live unit kind must be bound");
            };
            let city = game.cities.get(city).unwrap();
            let investment = city.production_bank.investment(&militia).unwrap();
            assert!(
                city.production_bank
                    .investment(&Production::Unit(UnitOrder::new(
                        custom,
                        UnitFormation::CorpsOrFleet
                    )))
                    .is_none()
            );
            for (item, key) in [
                (city.production.as_ref().unwrap(), custom),
                (&investment.item, custom),
                (&city.production_bank.queue[0], "warrior"),
            ] {
                let Production::Unit(order) = item else {
                    panic!("expected a unit production item");
                };
                assert_eq!(
                    order.kind.bound_id(names).unwrap(),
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
            civilization: Some(player.civilization.clone()),
            leader: Some(player.leader.clone()),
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
            crate::rules::compiled_districts::DistrictTypeNames::new(&rules),
            UnitTypeNames::new(&rules),
            Domains::new(&rules),
            ResourceTypeNames::new(&rules),
            crate::rules::compiled_buildings::BuildingNames::new(&rules),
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
            let authored = ContentAccess::indexed(&rules, player);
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
