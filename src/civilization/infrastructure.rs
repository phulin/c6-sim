//! Checked district and building replacement ancestry, independent of ownership.
use super::{ContentKind, UniqueContent};
use crate::{
    ids::Id,
    model::{BuildingInventory, BuildingKind, BuildingStatus, DistrictKind, Key, Player},
    rules::{
        BuildingDef, CivilizationKind, LeaderKind, Ruleset,
        compiled_buildings::{BuildingNames, BuildingTypeId},
    },
};
use std::{fmt, sync::Arc};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AncestryError<'a> {
    UnsupportedKind(ContentKind),
    MissingDefinition { kind: ContentKind, key: &'a str },
    IncompatibleDeclaration { kind: ContentKind, key: &'a str },
    Cycle { kind: ContentKind, key: &'a str },
}

impl fmt::Display for AncestryError<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = |kind| match kind {
            ContentKind::District => "district",
            ContentKind::Building => "building",
            ContentKind::Unit => "unit",
            ContentKind::Improvement => "improvement",
        };
        match *self {
            Self::UnsupportedKind(kind) => {
                write!(f, "unsupported infrastructure kind: {}", label(kind))
            }
            Self::MissingDefinition { kind, key } => {
                write!(f, "missing {} replacement definition: {key}", label(kind))
            }
            Self::IncompatibleDeclaration { kind, key } => {
                write!(
                    f,
                    "incompatible {} replacement declaration: {key}",
                    label(kind)
                )
            }
            Self::Cycle { kind, key } => write!(f, "cyclic {} replacement: {key}", label(kind)),
        }
    }
}

/// Collect facts about the installed key and its ancestors. The result is
/// available only when the whole replacement chain is valid.
pub(crate) fn fold_ancestors<'a, T>(
    rules: &'a Ruleset,
    kind: ContentKind,
    key: &'a str,
    mut facts: T,
    mut visit: impl FnMut(&mut T, &'a str),
) -> Result<(&'a str, T), AncestryError<'a>> {
    let exists = |current: &str| match kind {
        ContentKind::District => {
            DistrictKind::from_key(current).is_some_and(|kind| rules.districts.contains_key(kind))
        }
        ContentKind::Building => rules.buildings.contains_key(current),
        _ => false,
    };
    if !matches!(kind, ContentKind::District | ContentKind::Building) {
        return Err(AncestryError::UnsupportedKind(kind));
    }
    let mut current = key;
    // Every edge belongs to a unique declaration. Following any more edges
    // must revisit a key. Continue past a match to validate the whole chain.
    for _ in 0..=rules.unique_content.len() {
        if !exists(current) {
            return Err(AncestryError::MissingDefinition { kind, key: current });
        }
        visit(&mut facts, current);
        let Some(declaration) = rules.unique_content.get(current) else {
            return Ok((current, facts));
        };
        if declaration.kind != kind {
            return Err(AncestryError::IncompatibleDeclaration { kind, key: current });
        }
        let Some(parent) = declaration.replaces.as_deref() else {
            return Ok((current, facts));
        };
        current = parent;
    }
    Err(AncestryError::Cycle { kind, key })
}

pub(crate) fn root<'a>(
    rules: &'a Ruleset,
    kind: ContentKind,
    key: &'a str,
) -> Result<&'a str, AncestryError<'a>> {
    fold_ancestors(rules, kind, key, (), |_, _| {}).map(|(root, ())| root)
}

pub(crate) fn matches_ancestor(
    rules: &Ruleset,
    kind: ContentKind,
    actual: &str,
    required: &str,
) -> bool {
    fold_ancestors(rules, kind, actual, false, |matches, key| {
        *matches |= key == required;
    })
    .is_ok_and(|(_, matches)| matches)
}

pub(crate) fn same_family(rules: &Ruleset, kind: ContentKind, a: &str, b: &str) -> bool {
    root(rules, kind, a).is_ok_and(|a| root(rules, kind, b).is_ok_and(|b| a == b))
}

/// Infrastructure admission facts in the same ordinal domains as the installed definitions.
pub(crate) struct CompiledInfrastructure {
    building_names: Arc<BuildingNames>,
    installed_districts: Vec<bool>,
    buildings: Vec<DefinitionAvailability<BuildingTypeId, BuildingRequirements>>,
    districts: Vec<DefinitionAvailability<DistrictKind, DistrictAncestry>>,
}

struct Ancestry<I> {
    root: I,
    parents: Vec<I>,
}

impl<I: Id> Ancestry<I> {
    fn includes(&self, actual: I, required: I) -> bool {
        actual == required || self.parents.contains(&required)
    }
}

fn compile_ancestry<I: Id>(
    rules: &Ruleset,
    kind: ContentKind,
    key: &str,
    id: I,
    resolve: impl Fn(&str) -> Option<I>,
) -> Option<Ancestry<I>> {
    let (_, parents) = fold_ancestors(rules, kind, key, Vec::new(), |parents, current| {
        if current != key {
            parents.push(resolve(current));
        }
    })
    .ok()?;
    let parents = parents.into_iter().collect::<Option<Vec<_>>>()?;
    Some(Ancestry {
        root: parents.last().copied().unwrap_or(id),
        parents,
    })
}

struct BuildingRequirements {
    ancestry: Ancestry<BuildingTypeId>,
    district: Option<DistrictKind>,
    // Outer option records whether the definition specified a requirement.
    prerequisite: Option<Option<BuildingTypeId>>,
    alternatives: Option<Vec<BuildingTypeId>>,
    exclusions: Vec<BuildingTypeId>,
    hydroelectric_dam: bool,
}

struct DistrictAncestry {
    ancestry: Ancestry<DistrictKind>,
    canal_family: bool,
}

pub(crate) struct CompiledBuildingAdmission<'a> {
    infrastructure: &'a CompiledInfrastructure,
    id: BuildingTypeId,
}

#[derive(Clone, Copy)]
pub(crate) struct DistrictAvailability {
    pub(crate) available: bool,
    pub(crate) canal_family: bool,
}

impl CompiledInfrastructure {
    pub(crate) fn new(rules: &Ruleset, building_names: Arc<BuildingNames>) -> Self {
        let installed = |kind: DistrictKind| rules.districts.contains_key(kind).then_some(kind);
        let district_keys: Vec<Key> = DistrictKind::ALL
            .iter()
            .map(|kind| kind.as_str().into())
            .collect();
        let buildings = compile_availability(
            rules,
            ContentKind::Building,
            building_names.keys(),
            |key| building_names.resolve(key),
            |id, key| {
                let resolve = |key: &str| building_names.resolve(key);
                let ancestry = compile_ancestry(rules, ContentKind::Building, key, id, resolve)?;
                let def = &rules.buildings[key];
                Some(BuildingRequirements {
                    ancestry,
                    district: installed(def.district),
                    prerequisite: def.prerequisite_building.as_deref().map(resolve),
                    alternatives: (!def.prerequisite_building_any.is_empty()).then(|| {
                        def.prerequisite_building_any
                            .iter()
                            .filter_map(|key| resolve(key))
                            .collect()
                    }),
                    exclusions: def
                        .mutually_exclusive_buildings
                        .iter()
                        .filter_map(|key| resolve(key))
                        .collect(),
                    hydroelectric_dam: key == "hydroelectric_dam",
                })
            },
        );
        let canal = installed(DistrictKind::Canal);
        let resolve = |key: &str| DistrictKind::from_key(key).and_then(installed);
        let districts = compile_availability(
            rules,
            ContentKind::District,
            &district_keys,
            resolve,
            |id, key| {
                let ancestry = compile_ancestry(rules, ContentKind::District, key, id, resolve)?;
                Some(DistrictAncestry {
                    canal_family: canal.is_some_and(|canal| ancestry.includes(id, canal)),
                    ancestry,
                })
            },
        );
        Self {
            building_names,
            installed_districts: DistrictKind::ALL
                .iter()
                .map(|&kind| installed(kind).is_some())
                .collect(),
            buildings,
            districts,
        }
    }

    pub(crate) fn building(&self, id: BuildingTypeId) -> CompiledBuildingAdmission<'_> {
        CompiledBuildingAdmission {
            infrastructure: self,
            id,
        }
    }

    pub(crate) fn matches_district(&self, kind: &DistrictKind, required: DistrictKind) -> bool {
        let actual = *kind;
        self.districts[actual.index()]
            .ancestry
            .as_ref()
            .is_some_and(|facts| facts.ancestry.includes(actual, required))
    }

    pub(crate) fn district_availability(
        &self,
        player: &Player,
        kind: &DistrictKind,
    ) -> Option<DistrictAvailability> {
        let id = *kind;
        if !self.installed_districts[id.index()] {
            return None;
        }
        let entry = &self.districts[id.index()];
        Some(DistrictAvailability {
            available: entry.available_to(player, id),
            canal_family: entry
                .ancestry
                .as_ref()
                .is_some_and(|facts| facts.canal_family),
        })
    }
}

impl CompiledBuildingAdmission<'_> {
    fn entry(&self) -> &DefinitionAvailability<BuildingTypeId, BuildingRequirements> {
        &self.infrastructure.buildings[self.id.index()]
    }

    pub(crate) fn available(&self, player: &Player) -> bool {
        self.entry().available_to(player, self.id)
    }

    pub(crate) fn hydroelectric_dam(&self) -> bool {
        self.entry()
            .ancestry
            .as_ref()
            .is_some_and(|facts| facts.hydroelectric_dam)
    }

    pub(crate) fn matches_district(&self, kind: &DistrictKind) -> bool {
        self.entry()
            .ancestry
            .as_ref()
            .and_then(|facts| facts.district)
            .is_some_and(|required| self.infrastructure.matches_district(kind, required))
    }

    pub(crate) fn has_other_family_member(&self, buildings: &BuildingInventory) -> bool {
        let Some(facts) = &self.entry().ancestry else {
            return false;
        };
        buildings
            .installed_ids(&self.infrastructure.building_names)
            .any(|(actual, _)| {
                actual != self.id
                    && self.infrastructure.buildings[actual.index()]
                        .ancestry
                        .as_ref()
                        .is_some_and(|other| other.ancestry.root == facts.ancestry.root)
            })
    }

    fn has_building<'a>(
        &self,
        buildings: &BuildingInventory,
        scheduled: impl Iterator<Item = &'a BuildingKind>,
        required: &[BuildingTypeId],
        include_pillaged: bool,
    ) -> bool {
        if required.is_empty() {
            return false;
        }
        let names = &self.infrastructure.building_names;
        buildings
            .installed_ids(names)
            .filter_map(|(id, status)| {
                (include_pillaged || status == BuildingStatus::Intact).then_some(id)
            })
            .chain(scheduled.filter_map(|kind| kind.id_for(names)))
            .any(|actual| {
                self.infrastructure.buildings[actual.index()]
                    .ancestry
                    .as_ref()
                    .is_some_and(|facts| {
                        required
                            .iter()
                            .any(|&id| facts.ancestry.includes(actual, id))
                    })
            })
    }

    pub(crate) fn missing_prerequisite<'a>(
        &self,
        buildings: &BuildingInventory,
        scheduled: impl Iterator<Item = &'a BuildingKind>,
    ) -> bool {
        self.entry()
            .ancestry
            .as_ref()
            .and_then(|facts| facts.prerequisite)
            .is_some_and(|id| !self.has_building(buildings, scheduled, id.as_slice(), false))
    }

    pub(crate) fn missing_alternative<'a>(
        &self,
        buildings: &BuildingInventory,
        scheduled: impl Iterator<Item = &'a BuildingKind>,
    ) -> bool {
        self.entry()
            .ancestry
            .as_ref()
            .and_then(|facts| facts.alternatives.as_deref())
            .is_some_and(|ids| !self.has_building(buildings, scheduled, ids, false))
    }

    pub(crate) fn has_conflict<'a>(
        &self,
        buildings: &BuildingInventory,
        scheduled: impl Iterator<Item = &'a BuildingKind>,
    ) -> bool {
        self.entry()
            .ancestry
            .as_ref()
            .is_some_and(|facts| self.has_building(buildings, scheduled, &facts.exclusions, true))
    }
}

#[derive(Clone)]
struct ContentOwner {
    civilization: Option<CivilizationKind>,
    leader: Option<LeaderKind>,
}

impl ContentOwner {
    fn new(rules: &Ruleset, unique: &UniqueContent) -> Self {
        let civilization = unique.civilization.as_deref().map(|name| {
            let mut kind = CivilizationKind::from(name);
            rules.civilizations.bind_kind(&mut kind);
            kind
        });
        let leader = unique.leader.as_deref().map(|name| {
            let mut kind = LeaderKind::from(name);
            rules.leaders.bind_kind(&mut kind);
            kind
        });
        Self {
            civilization,
            leader,
        }
    }

    fn matches(&self, player: &Player) -> bool {
        self.civilization
            .as_ref()
            .is_none_or(|kind| *kind == player.civilization)
            && self
                .leader
                .as_ref()
                .is_none_or(|kind| *kind == player.leader)
    }
}

struct DefinitionAvailability<I, A> {
    ancestry: Option<A>,
    unique: Option<(bool, ContentOwner)>,
    replacements: Vec<(Option<I>, ContentOwner)>,
}

impl<I: Id, A> DefinitionAvailability<I, A> {
    fn available_to(&self, player: &Player, id: I) -> bool {
        self.ancestry.is_some()
            && self
                .unique
                .as_ref()
                .is_none_or(|(constructible, owner)| *constructible && owner.matches(player))
            && self
                .replacements
                .iter()
                .find(|(_, owner)| owner.matches(player))
                .is_none_or(|(replacement, _)| *replacement == Some(id))
    }
}

fn compile_availability<I: Id, A>(
    rules: &Ruleset,
    kind: ContentKind,
    keys: &[Key],
    resolve: impl Fn(&str) -> Option<I>,
    ancestry: impl Fn(I, &str) -> Option<A>,
) -> Vec<DefinitionAvailability<I, A>> {
    let mut entries = keys
        .iter()
        .enumerate()
        .map(|(index, key)| DefinitionAvailability {
            ancestry: ancestry(I::from_index(index), key),
            unique: None,
            replacements: Vec::new(),
        })
        .collect::<Vec<_>>();
    // Even an uninstalled or nonconstructible replacement hides its base. Keep
    // declarations in lexical order so the first replacement an owner has wins.
    for (key, unique) in &rules.unique_content {
        if unique.kind != kind {
            continue;
        }
        let id = resolve(key);
        let base = unique.replaces.as_deref().and_then(&resolve);
        if id.is_none() && base.is_none() {
            continue;
        }
        let owner = ContentOwner::new(rules, unique);
        if let Some(id) = id {
            entries[id.index()].unique = Some((unique.constructible, owner.clone()));
        }
        if let Some(base) = base {
            entries[base.index()].replacements.push((id, owner));
        }
    }
    entries
}

/// An installed family takes precedence as a no-op. Other exclusions name ancestors.
pub(crate) fn check_building_grant<'a>(
    rules: &Ruleset,
    key: &str,
    definition: &BuildingDef,
    installed: impl Iterator<Item = &'a str>,
) -> Result<bool, String> {
    let family = root(rules, ContentKind::Building, key).map_err(|error| error.to_string())?;
    let mut conflict = false;
    for actual in installed {
        if root(rules, ContentKind::Building, actual).ok() == Some(family) {
            return Ok(false);
        }
        conflict |= definition
            .mutually_exclusive_buildings
            .iter()
            .any(|required| matches_ancestor(rules, ContentKind::Building, actual, required));
    }
    if conflict {
        return Err("grant conflicts with existing building".into());
    }
    Ok(true)
}

pub(crate) fn validate_rules(rules: &Ruleset) -> Result<(), String> {
    for (key, declaration) in &rules.unique_content {
        if !matches!(
            declaration.kind,
            ContentKind::District | ContentKind::Building
        ) {
            continue;
        }
        let family = root(rules, declaration.kind, key).map_err(|error| error.to_string())?;
        if declaration.kind == ContentKind::Building {
            let installed = &rules.buildings[key].district;
            let original = &rules.buildings[family].district;
            if root(rules, ContentKind::District, installed.as_str())
                .map_err(|error| error.to_string())?
                != root(rules, ContentKind::District, original.as_str())
                    .map_err(|error| error.to_string())?
            {
                return Err(format!("incompatible building district family: {key}"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{civilization::ContentAccess, rules::DistrictDef};

    fn compile(rules: &Ruleset) -> CompiledInfrastructure {
        CompiledInfrastructure::new(rules, BuildingNames::new(rules))
    }

    fn building_admission<'a>(
        compiled: &'a CompiledInfrastructure,
        key: &str,
    ) -> CompiledBuildingAdmission<'a> {
        compiled.building(compiled.building_names.resolve(key).unwrap())
    }

    /// Stock districts standing in for each member of the synthetic chains.
    fn district(member: &str) -> DistrictKind {
        match member {
            "base" => DistrictKind::Aqueduct,
            "mid" => DistrictKind::Bath,
            "child" => DistrictKind::Campus,
            "sibling" => DistrictKind::Dam,
            "cycle_a" => DistrictKind::Encampment,
            "cycle_b" => DistrictKind::Hansa,
            "missing" => DistrictKind::Lavra,
            "undefined" => DistrictKind::Mbanza,
            _ => unreachable!("{member}"),
        }
    }

    #[test]
    fn compiled_building_admission_matches_full_ancestry_and_rejects_invalid_chains() {
        let mut rules = Ruleset::default();
        for (kind, replacements) in [
            (
                ContentKind::Building,
                [
                    ("building_mid", "building_base"),
                    ("building_child", "building_mid"),
                    ("building_sibling", "building_base"),
                    ("building_cycle_a", "building_cycle_b"),
                    ("building_cycle_b", "building_cycle_a"),
                    ("building_missing", "building_undefined"),
                ],
            ),
            (
                ContentKind::District,
                [
                    ("mid", "base"),
                    ("child", "mid"),
                    ("sibling", "base"),
                    ("cycle_a", "cycle_b"),
                    ("cycle_b", "cycle_a"),
                    ("missing", "undefined"),
                ]
                .map(|(key, parent)| (district(key).as_str(), district(parent).as_str())),
            ),
        ] {
            for (key, parent) in replacements {
                rules.unique_content.insert(
                    key.into(),
                    UniqueContent {
                        kind,
                        constructible: true,
                        civilization: None,
                        leader: None,
                        replaces: Some(parent.into()),
                    },
                );
            }
        }
        for key in [
            "base", "mid", "child", "sibling", "cycle_a", "cycle_b", "missing",
        ] {
            rules
                .buildings
                .insert(format!("building_{key}"), BuildingDef::default());
            rules
                .districts
                .insert(district(key), DistrictDef::default());
        }
        for (key, district, required) in [
            ("candidate", district("mid"), "building_mid"),
            ("cycle_candidate", district("cycle_b"), "building_cycle_b"),
            ("missing_candidate", district("missing"), "building_missing"),
            (
                "undefined_candidate",
                district("undefined"),
                "building_undefined",
            ),
        ] {
            rules.buildings.insert(
                key.into(),
                BuildingDef {
                    district,
                    prerequisite_building: Some(required.into()),
                    prerequisite_building_any: vec![required.into()],
                    mutually_exclusive_buildings: vec![required.into()],
                    ..BuildingDef::default()
                },
            );
        }
        let compiled = compile(&rules);
        for (candidate, member, expected) in [
            ("candidate", "child", true),
            ("candidate", "sibling", false),
            ("cycle_candidate", "cycle_a", false),
            ("missing_candidate", "missing", false),
            ("undefined_candidate", "undefined", false),
        ] {
            let admission = building_admission(&compiled, candidate);
            assert_eq!(admission.matches_district(&district(member)), expected);
            let mut inventory = BuildingInventory::default();
            inventory.install(format!("building_{member}"));
            inventory.bind(&compiled.building_names);
            assert_eq!(
                admission.missing_prerequisite(&inventory, std::iter::empty()),
                !expected
            );
            assert_eq!(
                admission.missing_alternative(&inventory, std::iter::empty()),
                !expected
            );
            assert_eq!(
                admission.has_conflict(&inventory, std::iter::empty()),
                expected
            );
        }
    }

    #[test]
    fn authored_availability_keeps_ownership_order_and_checks_the_whole_chain() {
        let mut rules = Ruleset::default();
        rules
            .civilizations
            .insert("bespoke".into(), Default::default());
        for key in [
            DistrictKind::Acropolis,
            DistrictKind::Aqueduct,
            DistrictKind::Canal,
            DistrictKind::Dam,
            DistrictKind::Encampment,
            DistrictKind::Hansa,
            DistrictKind::Lavra,
            DistrictKind::Oppidum,
            DistrictKind::WaterPark,
        ] {
            rules.districts.insert(key, DistrictDef::default());
        }
        for key in ["base_building", "foreign_building", "own_building"] {
            rules.buildings.insert(key.into(), BuildingDef::default());
        }
        let mut replace = |name: &str, kind, base: &str, civilization, leader, constructible| {
            rules.unique_content.insert(
                name.into(),
                UniqueContent {
                    kind,
                    civilization,
                    leader,
                    constructible,
                    replaces: Some(base.into()),
                },
            );
        };
        let district = ContentKind::District;
        let building = ContentKind::Building;
        let bespoke = || Some("bespoke".into());
        let leader = || Some("unregistered_leader".into());
        replace(
            DistrictKind::Aerodrome.as_str(),
            district,
            DistrictKind::Aqueduct.as_str(),
            bespoke(),
            leader(),
            false,
        );
        replace(
            DistrictKind::Canal.as_str(),
            district,
            DistrictKind::Acropolis.as_str(),
            bespoke(),
            None,
            true,
        );
        replace(
            DistrictKind::Dam.as_str(),
            district,
            DistrictKind::Encampment.as_str(),
            None,
            None,
            true,
        );
        replace(
            DistrictKind::Encampment.as_str(),
            district,
            DistrictKind::Dam.as_str(),
            None,
            None,
            true,
        );
        replace(
            DistrictKind::Hansa.as_str(),
            district,
            DistrictKind::Encampment.as_str(),
            None,
            None,
            true,
        );
        replace(
            DistrictKind::Lavra.as_str(),
            building,
            "base_building",
            None,
            leader(),
            true,
        );
        replace(
            DistrictKind::Oppidum.as_str(),
            district,
            "nonexistent_district",
            None,
            None,
            true,
        );
        replace(
            DistrictKind::WaterPark.as_str(),
            district,
            DistrictKind::Canal.as_str(),
            bespoke(),
            leader(),
            true,
        );
        replace(
            "foreign_building",
            building,
            "base_building",
            Some("foreign".into()),
            None,
            true,
        );
        replace(
            "own_building",
            building,
            "base_building",
            bespoke(),
            leader(),
            false,
        );
        let mut player = Player {
            civilization: "bespoke".into(),
            leader: "unregistered_leader".into(),
            ..Player::default()
        };
        rules.civilizations.bind_kind(&mut player.civilization);
        let compiled = compile(&rules);
        let district_available = |kind: DistrictKind| {
            compiled
                .district_availability(&player, &kind)
                .map(|facts| (facts.available, facts.canal_family))
        };
        assert_eq!(
            district_available(DistrictKind::Acropolis),
            Some((false, false))
        );
        assert_eq!(
            district_available(DistrictKind::Aqueduct),
            Some((false, false))
        );
        assert_eq!(district_available(DistrictKind::Canal), Some((false, true)));
        assert_eq!(
            district_available(DistrictKind::WaterPark),
            Some((true, true))
        );
        for invalid in [
            DistrictKind::Dam,
            DistrictKind::Encampment,
            DistrictKind::Hansa,
            DistrictKind::Lavra,
            DistrictKind::Oppidum,
        ] {
            assert_eq!(
                district_available(invalid),
                Some((false, false)),
                "{invalid}"
            );
        }
        assert_eq!(district_available(DistrictKind::Aerodrome), None);
        assert!(!building_admission(&compiled, "base_building").available(&player));
        assert!(!building_admission(&compiled, "own_building").available(&player));
        assert!(!building_admission(&compiled, "foreign_building").available(&player));

        let base = compiled.building_names.resolve("base_building").unwrap();
        let order = compiled.buildings[base.index()]
            .replacements
            .iter()
            .map(|(id, _)| id.map(|id| compiled.building_names.key(id).as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            order,
            [Some("foreign_building"), None, Some("own_building")]
        );

        let other_leader = Player {
            leader: "other_leader".into(),
            ..player
        };
        assert!(building_admission(&compiled, "base_building").available(&other_leader));
        assert!(
            compiled
                .district_availability(&other_leader, &DistrictKind::Aqueduct)
                .unwrap()
                .available
        );
        assert!(
            !compiled
                .district_availability(&other_leader, &DistrictKind::WaterPark)
                .unwrap()
                .available
        );

        rules
            .unique_content
            .get_mut(DistrictKind::Canal.as_str())
            .unwrap()
            .replaces = Some("absent".into());
        let compiled = compile(&rules);
        let extension = compiled
            .district_availability(&other_leader, &DistrictKind::WaterPark)
            .unwrap();
        assert!(!extension.available);
        assert!(!extension.canal_family);
    }

    #[test]
    fn stock_availability_matches_named_admission_for_registered_and_legacy_owners() {
        let rules = Ruleset::stock();
        let compiled = compile(&rules);
        let mut players = vec![Player::default()];
        players.extend(
            rules
                .unique_content
                .values()
                .filter(|unique| {
                    matches!(unique.kind, ContentKind::Building | ContentKind::District)
                })
                .map(|unique| Player {
                    civilization: unique.civilization.as_deref().unwrap_or_default().into(),
                    leader: unique.leader.as_deref().unwrap_or_default().into(),
                    ..Player::default()
                }),
        );
        for mut player in players {
            for bind in [false, true] {
                if bind {
                    rules.civilizations.bind_kind(&mut player.civilization);
                    rules.leaders.bind_kind(&mut player.leader);
                }
                let named = ContentAccess::new(&rules, &player);
                for key in rules.buildings.keys() {
                    assert_eq!(
                        building_admission(&compiled, key).available(&player),
                        named.available(ContentKind::Building, key),
                        "{key}"
                    );
                }
                for kind in rules.districts.keys() {
                    let key = kind.as_str();
                    let actual = compiled.district_availability(&player, &kind).unwrap();
                    assert_eq!(
                        actual.available,
                        named.available(ContentKind::District, key),
                        "{key}"
                    );
                    assert_eq!(
                        actual.canal_family,
                        matches_ancestor(
                            &rules,
                            ContentKind::District,
                            key,
                            DistrictKind::Canal.as_str()
                        ),
                        "{key}"
                    );
                }
            }
        }
    }
}
