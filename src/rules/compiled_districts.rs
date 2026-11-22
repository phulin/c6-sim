//! Dense district identities scoped to one installed ruleset.
use super::{DistrictDef, Ruleset};
use crate::model::Key;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    cmp::Ordering,
    fmt,
    hash::{Hash, Hasher},
    ops::Deref,
    sync::Arc,
};

/// An ordinal in the installed district catalog's lexical key order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct DistrictTypeId(usize);

/// A district's ruleset key. Managed games share the installed district key table.
#[derive(Clone)]
pub struct DistrictKind(DistrictKindRepr);

#[derive(Clone)]
enum DistrictKindRepr {
    Named(Box<str>),
    Bound {
        names: Arc<DistrictTypeNames>,
        id: DistrictTypeId,
    },
}

impl DistrictKind {
    pub fn as_str(&self) -> &str {
        match &self.0 {
            DistrictKindRepr::Named(key) => key,
            DistrictKindRepr::Bound { names, id } => &names.keys[id.0],
        }
    }

    fn bound_id(&self, domain: &Arc<DistrictTypeNames>) -> Option<DistrictTypeId> {
        match &self.0 {
            DistrictKindRepr::Bound { names, id } if Arc::ptr_eq(names, domain) => Some(*id),
            _ => None,
        }
    }

    pub(crate) fn bind(&mut self, names: &Arc<DistrictTypeNames>) {
        if self.bound_id(names).is_some() {
            return;
        }
        if let Some(id) = names.resolve(self.as_str()) {
            *self = names.bound_kind(id);
        } else if matches!(self.0, DistrictKindRepr::Bound { .. }) {
            *self = self.as_str().into();
        }
    }
}

impl Default for DistrictKind {
    fn default() -> Self {
        "".into()
    }
}

impl Deref for DistrictKind {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl From<Key> for DistrictKind {
    fn from(key: Key) -> Self {
        Self(DistrictKindRepr::Named(key.into_boxed_str()))
    }
}

impl From<&str> for DistrictKind {
    fn from(key: &str) -> Self {
        Self(DistrictKindRepr::Named(key.into()))
    }
}

impl From<&Key> for DistrictKind {
    fn from(key: &Key) -> Self {
        key.as_str().into()
    }
}

impl fmt::Debug for DistrictKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), formatter)
    }
}

impl fmt::Display for DistrictKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl PartialEq for DistrictKind {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl PartialEq<&str> for DistrictKind {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<Key> for DistrictKind {
    fn eq(&self, other: &Key) -> bool {
        self.as_str() == other
    }
}

impl Eq for DistrictKind {}

impl Ord for DistrictKind {
    fn cmp(&self, other: &Self) -> Ordering {
        if let DistrictKindRepr::Bound { names, id } = &self.0
            && let Some(other_id) = other.bound_id(names)
        {
            return id.cmp(&other_id);
        }
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for DistrictKind {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for DistrictKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl Serialize for DistrictKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for DistrictKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Into::into)
    }
}

#[derive(Debug)]
pub(crate) struct DistrictTypeNames {
    keys: Box<[Key]>,
}

impl DistrictTypeNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        Arc::new(Self {
            keys: rules.districts.keys().cloned().collect(),
        })
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.keys.len() == rules.districts.len() && self.keys.iter().eq(rules.districts.keys())
    }

    fn resolve(&self, key: &str) -> Option<DistrictTypeId> {
        self.keys
            .binary_search_by(|probe| probe.as_str().cmp(key))
            .ok()
            .map(DistrictTypeId)
    }

    fn bound_kind(self: &Arc<Self>, id: DistrictTypeId) -> DistrictKind {
        DistrictKind(DistrictKindRepr::Bound {
            names: Arc::clone(self),
            id,
        })
    }
}

pub(crate) struct CompiledDistricts<'r> {
    names: Option<Arc<DistrictTypeNames>>,
    entries: Vec<(&'r str, &'r DistrictDef)>,
}

impl<'r> CompiledDistricts<'r> {
    pub(crate) fn new(rules: &'r Ruleset, names: Option<Arc<DistrictTypeNames>>) -> Self {
        Self {
            names: names.filter(|names| names.matches(rules)),
            entries: rules
                .districts
                .iter()
                .map(|(key, definition)| (key.as_str(), definition))
                .collect(),
        }
    }

    pub(crate) fn id_for(&self, kind: &DistrictKind) -> Option<DistrictTypeId> {
        self.names
            .as_ref()
            .and_then(|names| kind.bound_id(names))
            .or_else(|| self.resolve(kind.as_str()))
    }

    pub(crate) fn resolve(&self, key: &str) -> Option<DistrictTypeId> {
        self.entries
            .binary_search_by(|(name, _)| name.cmp(&key))
            .ok()
            .map(DistrictTypeId)
    }

    pub(crate) fn definition(&self, id: DistrictTypeId) -> &'r DistrictDef {
        self.entries[id.0].1
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (DistrictTypeId, &'r str, &'r DistrictDef)> {
        self.entries
            .iter()
            .enumerate()
            .map(|(i, &(key, definition))| (DistrictTypeId(i), key, definition))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        action_space::{ActionFamily, Availability},
        engine::{Command, Simulator},
        model::{District, DistrictLayout, Game, Production},
        production::ConstructionStatus,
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
        let compiled = CompiledDistricts::new(&target, Some(Arc::clone(&source_names)));
        let mut shared = source_names.bound_kind(source_names.resolve("shared").unwrap());
        let mut zipped = source_names.bound_kind(source_names.resolve("zipped").unwrap());
        assert_eq!(shared.bound_id(&source_names), Some(DistrictTypeId(0)));
        assert_eq!(compiled.resolve("authored"), Some(DistrictTypeId(0)));
        assert_eq!(
            compiled.definition(compiled.id_for(&shared).unwrap()).cost,
            40
        );
        assert_eq!(compiled.id_for(&zipped), None);

        shared.bind(&target_names);
        zipped.bind(&target_names);
        assert_eq!(shared.bound_id(&target_names), Some(DistrictTypeId(1)));
        assert!(matches!(zipped.0, DistrictKindRepr::Named(_)));
        let authored = target_names.bound_kind(DistrictTypeId(0));
        assert!(authored < shared);
        assert_eq!(shared, DistrictKind::from("shared"));
        assert_eq!(serde_json::to_string(&shared).unwrap(), "\"shared\"");
        let decoded: DistrictKind = serde_json::from_str("\"shared\"").unwrap();
        assert_eq!(decoded, shared);
        assert_eq!(decoded.bound_id(&target_names), None);
    }

    #[test]
    fn dynamic_districts_preserve_named_admission_and_snapshot_order() {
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
            .decision()
            .legal_commands
            .into_iter()
            .find(|command| matches!(command, Command::FoundCity { .. }))
            .unwrap();

        let (city, plot) = {
            let mut session = managed.decision_session();
            session.execute(actor, founding.clone()).unwrap();
            standalone.execute(actor, founding).unwrap();
            let managed_frame = session.decision_frame().unwrap();
            let standalone_frame = standalone.decision_frame().unwrap();
            assert_eq!(
                serde_json::to_vec(managed_frame.action_space()).unwrap(),
                serde_json::to_vec(standalone_frame.action_space()).unwrap()
            );
            let command = standalone_frame
                .action_space()
                .families
                .iter()
                .filter_map(|family| match &family.choices {
                    ActionFamily::Base(commands) if family.availability == Availability::Known => {
                        Some(commands)
                    }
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
                .clone();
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
                assert_eq!(district.kind.bound_id(names), Some(DistrictTypeId(index)));
                assert_eq!(district.construction, status);
                assert_eq!(serde_json::to_value(district).unwrap()["kind"], key);
            }
            assert_eq!(game.board.get(plot).unwrap().district, Some(*placed));
        };
        check(&managed.game);
        assert!(
            standalone
                .game
                .districts
                .iter()
                .all(|(_, district)| { matches!(district.kind.0, DistrictKindRepr::Named(_)) })
        );
        assert_eq!(
            serde_json::to_vec(&managed.game.districts).unwrap(),
            serde_json::to_vec(&standalone.game.districts).unwrap()
        );
        let snapshot = managed.snapshot_json().unwrap();
        let imported = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
        check(&imported.game);
        assert_eq!(imported.snapshot_json().unwrap(), snapshot);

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
                .bound_id(game.systems.district_types.as_ref().unwrap())
                .is_none()
        );
    }
}
