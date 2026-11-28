//! Checked district and building replacement ancestry, independent of ownership.
use crate::{
    ids::Id,
    model::{BuildingInventory, BuildingKind, BuildingStatus, DistrictKind, Key, Player},
    rules::{BuildingDef, CivilizationKind, LeaderKind, Ruleset},
};
use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AncestryError<'a> {
    MissingDefinition { kind: &'static str, key: &'a str },
    Cycle { kind: &'static str, key: &'a str },
}

impl fmt::Display for AncestryError<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::MissingDefinition { kind, key } => {
                write!(f, "missing {kind} replacement definition: {key}")
            }
            Self::Cycle { kind, key } => write!(f, "cyclic {kind} replacement: {key}"),
        }
    }
}

/// Collect facts about the installed district and its ancestors. The result is
/// available only when the whole replacement chain is valid.
pub(crate) fn fold_district_ancestors<T>(
    rules: &Ruleset,
    kind: DistrictKind,
    mut facts: T,
    mut visit: impl FnMut(&mut T, DistrictKind),
) -> Result<(DistrictKind, T), AncestryError<'static>> {
    let label = "district";
    let mut current = kind;
    // Every edge belongs to a unique declaration. Following any more edges
    // must revisit a district. Continue past a match to validate the whole chain.
    for _ in 0..=rules.unique_districts.len() {
        if !rules.districts.contains_key(current) {
            return Err(AncestryError::MissingDefinition {
                kind: label,
                key: current.as_str(),
            });
        }
        visit(&mut facts, current);
        let Some(parent) = rules
            .unique_districts
            .get(current)
            .and_then(|declaration| declaration.replaces)
        else {
            return Ok((current, facts));
        };
        current = parent;
    }
    Err(AncestryError::Cycle {
        kind: label,
        key: kind.as_str(),
    })
}

pub(crate) fn district_root(
    rules: &Ruleset,
    kind: DistrictKind,
) -> Result<DistrictKind, AncestryError<'static>> {
    fold_district_ancestors(rules, kind, (), |_, _| {}).map(|(root, ())| root)
}

/// Whether the actual district is `required` or replaces it, directly or not.
pub(crate) fn district_matches(
    rules: &Ruleset,
    actual: DistrictKind,
    required: DistrictKind,
) -> bool {
    fold_district_ancestors(rules, actual, false, |matches, kind| {
        *matches |= kind == required;
    })
    .is_ok_and(|(_, matches)| matches)
}

pub(crate) fn same_district_family(rules: &Ruleset, a: DistrictKind, b: DistrictKind) -> bool {
    district_root(rules, a).is_ok_and(|a| district_root(rules, b).is_ok_and(|b| a == b))
}

/// Collect facts about the building and all ancestors in a valid chain.
pub(crate) fn fold_building_ancestors<T>(
    rules: &Ruleset,
    kind: BuildingKind,
    mut facts: T,
    mut visit: impl FnMut(&mut T, BuildingKind),
) -> Result<(BuildingKind, T), AncestryError<'static>> {
    let mut current = kind;
    for _ in 0..=rules.unique_content.buildings.len() {
        if !rules.buildings.contains_key(current) {
            return Err(AncestryError::MissingDefinition {
                kind: "building",
                key: current.as_str(),
            });
        }
        visit(&mut facts, current);
        let Some(parent) = rules
            .unique_content
            .buildings
            .get(current)
            .and_then(|u| u.replaces)
        else {
            return Ok((current, facts));
        };
        current = parent;
    }
    Err(AncestryError::Cycle {
        kind: "building",
        key: kind.as_str(),
    })
}

pub(crate) fn building_root(
    rules: &Ruleset,
    kind: BuildingKind,
) -> Result<BuildingKind, AncestryError<'static>> {
    fold_building_ancestors(rules, kind, (), |_, _| {}).map(|(root, ())| root)
}

pub(crate) fn building_matches(
    rules: &Ruleset,
    actual: BuildingKind,
    required: BuildingKind,
) -> bool {
    fold_building_ancestors(rules, actual, false, |matches, kind| {
        *matches |= kind == required
    })
    .is_ok_and(|(_, matches)| matches)
}

pub(crate) fn same_building_family(rules: &Ruleset, a: BuildingKind, b: BuildingKind) -> bool {
    building_root(rules, a).is_ok_and(|a| building_root(rules, b).is_ok_and(|b| a == b))
}

/// Infrastructure admission facts in the same ordinal domains as the installed definitions.
pub(crate) struct CompiledInfrastructure {
    installed_districts: Vec<bool>,
    buildings: Vec<DefinitionAvailability<BuildingKind, BuildingRequirements>>,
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

struct BuildingRequirements {
    ancestry: Ancestry<BuildingKind>,
    district: Option<DistrictKind>,
    // Outer option records whether the definition specified a requirement.
    prerequisite: Option<Option<BuildingKind>>,
    alternatives: Option<Vec<BuildingKind>>,
    exclusions: Vec<BuildingKind>,
    hydroelectric_dam: bool,
}

fn compile_district_ancestry(
    rules: &Ruleset,
    kind: DistrictKind,
) -> Option<Ancestry<DistrictKind>> {
    let (root, parents) = fold_district_ancestors(rules, kind, Vec::new(), |parents, current| {
        if current != kind {
            parents.push(current);
        }
    })
    .ok()?;
    Some(Ancestry { root, parents })
}

struct DistrictAncestry {
    ancestry: Ancestry<DistrictKind>,
    canal_family: bool,
}

pub(crate) struct CompiledBuildingAdmission<'a> {
    infrastructure: &'a CompiledInfrastructure,
    id: BuildingKind,
}

#[derive(Clone, Copy)]
pub(crate) struct DistrictAvailability {
    pub(crate) available: bool,
    pub(crate) canal_family: bool,
}

impl CompiledInfrastructure {
    pub(crate) fn new(rules: &Ruleset) -> Self {
        let installed = |kind: DistrictKind| rules.districts.contains_key(kind).then_some(kind);
        let installed_building = |kind| rules.buildings.contains_key(kind).then_some(kind);
        let mut buildings = BuildingKind::ALL
            .iter()
            .map(|&kind| {
                let facts = || {
                    let def = rules.buildings.get(kind)?;
                    let (root, parents) =
                        fold_building_ancestors(rules, kind, Vec::new(), |parents, current| {
                            if current != kind {
                                parents.push(current);
                            }
                        })
                        .ok()?;
                    Some(BuildingRequirements {
                        ancestry: Ancestry { root, parents },
                        district: installed(def.district),
                        prerequisite: def.prerequisite_building.map(installed_building),
                        alternatives: (!def.prerequisite_building_any.is_empty()).then(|| {
                            def.prerequisite_building_any
                                .iter()
                                .copied()
                                .filter_map(installed_building)
                                .collect()
                        }),
                        exclusions: def
                            .mutually_exclusive_buildings
                            .iter()
                            .copied()
                            .filter_map(installed_building)
                            .collect(),
                        hydroelectric_dam: kind == BuildingKind::HydroelectricDam,
                    })
                };
                DefinitionAvailability {
                    ancestry: facts(),
                    unique: None,
                    replacements: Vec::new(),
                }
            })
            .collect::<Vec<_>>();
        // Even an uninstalled or nonconstructible replacement hides its base.
        // Declarations stay in building order, so the first one an owner has wins.
        for (kind, unique) in rules.unique_content.buildings.iter() {
            let id = installed_building(kind);
            let base = unique.replaces.and_then(installed_building);
            if id.is_none() && base.is_none() {
                continue;
            }
            let owner = ContentOwner::new(rules, &unique.civilization, &unique.leader);
            if let Some(id) = id {
                buildings[id.index()].unique = Some((unique.constructible, owner.clone()));
            }
            if let Some(base) = base {
                buildings[base.index()].replacements.push((id, owner));
            }
        }
        let canal = installed(DistrictKind::Canal);
        let mut districts = DistrictKind::ALL
            .iter()
            .map(|&id| DefinitionAvailability {
                ancestry: compile_district_ancestry(rules, id).map(|ancestry| DistrictAncestry {
                    canal_family: canal.is_some_and(|canal| ancestry.includes(id, canal)),
                    ancestry,
                }),
                unique: None,
                replacements: Vec::new(),
            })
            .collect::<Vec<_>>();
        // Even an uninstalled or nonconstructible replacement hides its base.
        // Declarations stay in district order, so the first one an owner has wins.
        for (kind, unique) in rules.unique_districts.iter() {
            let id = installed(kind);
            let base = unique.replaces.and_then(installed);
            if id.is_none() && base.is_none() {
                continue;
            }
            let owner = ContentOwner::new(rules, &unique.civilization, &unique.leader);
            if let Some(id) = id {
                districts[id.index()].unique = Some((unique.constructible, owner.clone()));
            }
            if let Some(base) = base {
                districts[base.index()].replacements.push((id, owner));
            }
        }
        Self {
            installed_districts: DistrictKind::ALL
                .iter()
                .map(|&kind| installed(kind).is_some())
                .collect(),
            buildings,
            districts,
        }
    }

    pub(crate) fn building(&self, id: BuildingKind) -> CompiledBuildingAdmission<'_> {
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
    fn entry(&self) -> &DefinitionAvailability<BuildingKind, BuildingRequirements> {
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
        buildings.installed().any(|actual| {
            actual != self.id
                && self.infrastructure.buildings[actual.index()]
                    .ancestry
                    .as_ref()
                    .is_some_and(|other| other.ancestry.root == facts.ancestry.root)
        })
    }

    fn has_building(
        &self,
        buildings: &BuildingInventory,
        scheduled: impl Iterator<Item = BuildingKind>,
        required: &[BuildingKind],
        include_pillaged: bool,
    ) -> bool {
        if required.is_empty() {
            return false;
        }
        buildings
            .entries()
            .filter_map(|(id, status)| {
                (include_pillaged || status == BuildingStatus::Intact).then_some(id)
            })
            .chain(scheduled)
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

    pub(crate) fn missing_prerequisite(
        &self,
        buildings: &BuildingInventory,
        scheduled: impl Iterator<Item = BuildingKind>,
    ) -> bool {
        self.entry()
            .ancestry
            .as_ref()
            .and_then(|facts| facts.prerequisite)
            .is_some_and(|id| !self.has_building(buildings, scheduled, id.as_slice(), false))
    }

    pub(crate) fn missing_alternative(
        &self,
        buildings: &BuildingInventory,
        scheduled: impl Iterator<Item = BuildingKind>,
    ) -> bool {
        self.entry()
            .ancestry
            .as_ref()
            .and_then(|facts| facts.alternatives.as_deref())
            .is_some_and(|ids| !self.has_building(buildings, scheduled, ids, false))
    }

    pub(crate) fn has_conflict(
        &self,
        buildings: &BuildingInventory,
        scheduled: impl Iterator<Item = BuildingKind>,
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
    fn new(rules: &Ruleset, civilization: &Option<Key>, leader: &Option<Key>) -> Self {
        let civilization = civilization.as_deref().map(|name| {
            let mut kind = CivilizationKind::from(name);
            rules.civilizations.bind_kind(&mut kind);
            kind
        });
        let leader = leader.as_deref().map(|name| {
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

/// An installed family takes precedence as a no-op. Other exclusions name ancestors.
pub(crate) fn check_building_grant(
    rules: &Ruleset,
    key: BuildingKind,
    definition: &BuildingDef,
    installed: impl Iterator<Item = BuildingKind>,
) -> Result<bool, String> {
    let family = building_root(rules, key).map_err(|error| error.to_string())?;
    let mut conflict = false;
    for actual in installed {
        if building_root(rules, actual).ok() == Some(family) {
            return Ok(false);
        }
        conflict |= definition
            .mutually_exclusive_buildings
            .iter()
            .any(|required| building_matches(rules, actual, *required));
    }
    if conflict {
        return Err("grant conflicts with existing building".into());
    }
    Ok(true)
}

pub(crate) fn validate_rules(rules: &Ruleset) -> Result<(), String> {
    for kind in rules.unique_districts.keys() {
        district_root(rules, kind).map_err(|error| error.to_string())?;
    }
    for key in rules.unique_content.buildings.keys() {
        let family = building_root(rules, key).map_err(|error| error.to_string())?;
        let installed = rules.buildings[key].district;
        let original = rules.buildings[family].district;
        if district_root(rules, installed).map_err(|error| error.to_string())?
            != district_root(rules, original).map_err(|error| error.to_string())?
        {
            return Err(format!("incompatible building district family: {key}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        civilization::{ContentAccess, UniqueBuilding, UniqueDistrict},
        rules::DistrictDef,
    };

    fn compile(rules: &Ruleset) -> CompiledInfrastructure {
        CompiledInfrastructure::new(rules)
    }

    fn building_admission<'a>(
        compiled: &'a CompiledInfrastructure,
        key: BuildingKind,
    ) -> CompiledBuildingAdmission<'a> {
        compiled.building(key)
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

    fn building(member: &str) -> BuildingKind {
        match member {
            "base" => BuildingKind::University,
            "mid" => BuildingKind::Madrasa,
            "child" => BuildingKind::NavigationSchool,
            "sibling" => BuildingKind::Airport,
            "cycle_a" => BuildingKind::Arena,
            "cycle_b" => BuildingKind::Aquarium,
            "missing" => BuildingKind::Armory,
            "undefined" => BuildingKind::Barracks,
            _ => unreachable!("{member}"),
        }
    }

    #[test]
    fn compiled_building_admission_matches_full_ancestry_and_rejects_invalid_chains() {
        let mut rules = Ruleset::default();
        for (key, parent) in [
            ("mid", "base"),
            ("child", "mid"),
            ("sibling", "base"),
            ("cycle_a", "cycle_b"),
            ("cycle_b", "cycle_a"),
            ("missing", "undefined"),
        ] {
            rules.unique_content.buildings.insert(
                building(key),
                UniqueBuilding {
                    constructible: true,
                    civilization: None,
                    leader: None,
                    replaces: Some(building(parent)),
                },
            );
            rules.unique_districts.insert(
                district(key),
                UniqueDistrict {
                    constructible: true,
                    civilization: None,
                    leader: None,
                    replaces: Some(district(parent)),
                },
            );
        }
        for key in [
            "base", "mid", "child", "sibling", "cycle_a", "cycle_b", "missing",
        ] {
            rules
                .buildings
                .insert(building(key), BuildingDef::default());
            rules
                .districts
                .insert(district(key), DistrictDef::default());
        }
        for (key, district, required) in [
            (BuildingKind::Monument, district("mid"), building("mid")),
            (
                BuildingKind::Granary,
                district("cycle_b"),
                building("cycle_b"),
            ),
            (
                BuildingKind::Library,
                district("missing"),
                building("missing"),
            ),
            (
                BuildingKind::Market,
                district("undefined"),
                building("undefined"),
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
            (BuildingKind::Monument, "child", true),
            (BuildingKind::Monument, "sibling", false),
            (BuildingKind::Granary, "cycle_a", false),
            (BuildingKind::Library, "missing", false),
            (BuildingKind::Market, "undefined", false),
        ] {
            let admission = building_admission(&compiled, candidate);
            assert_eq!(admission.matches_district(&district(member)), expected);
            let mut inventory = BuildingInventory::default();
            inventory.install(building(member));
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
            DistrictKind::Oppidum,
            DistrictKind::WaterPark,
        ] {
            rules.districts.insert(key, DistrictDef::default());
        }
        for key in [
            BuildingKind::Workshop,
            BuildingKind::Factory,
            BuildingKind::OilPowerPlant,
        ] {
            rules.buildings.insert(key.into(), BuildingDef::default());
        }
        let bespoke = || Some("bespoke".into());
        let leader = || Some("unregistered_leader".into());
        for (kind, base, civilization, leader, constructible) in [
            (
                DistrictKind::Aerodrome,
                DistrictKind::Aqueduct,
                bespoke(),
                leader(),
                false,
            ),
            (
                DistrictKind::Canal,
                DistrictKind::Acropolis,
                bespoke(),
                None,
                true,
            ),
            (
                DistrictKind::Dam,
                DistrictKind::Encampment,
                None,
                None,
                true,
            ),
            (
                DistrictKind::Encampment,
                DistrictKind::Dam,
                None,
                None,
                true,
            ),
            (
                DistrictKind::Hansa,
                DistrictKind::Encampment,
                None,
                None,
                true,
            ),
            // Mbanza is not installed in this ruleset.
            (
                DistrictKind::Oppidum,
                DistrictKind::Mbanza,
                None,
                None,
                true,
            ),
            (
                DistrictKind::WaterPark,
                DistrictKind::Canal,
                bespoke(),
                leader(),
                true,
            ),
        ] {
            rules.unique_districts.insert(
                kind,
                UniqueDistrict {
                    civilization,
                    leader,
                    constructible,
                    replaces: Some(base),
                },
            );
        }
        for (name, civilization, leader, constructible) in [
            (BuildingKind::Factory, Some("foreign".into()), None, true),
            (BuildingKind::OilPowerPlant, bespoke(), leader(), false),
        ] {
            rules.unique_content.buildings.insert(
                name.into(),
                UniqueBuilding {
                    civilization,
                    leader,
                    constructible,
                    replaces: Some(BuildingKind::Workshop.into()),
                },
            );
        }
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
            DistrictKind::Oppidum,
        ] {
            assert_eq!(
                district_available(invalid),
                Some((false, false)),
                "{invalid}"
            );
        }
        assert_eq!(district_available(DistrictKind::Aerodrome), None);
        assert!(!building_admission(&compiled, BuildingKind::Workshop).available(&player));
        assert!(!building_admission(&compiled, BuildingKind::OilPowerPlant).available(&player));
        assert!(!building_admission(&compiled, BuildingKind::Factory).available(&player));

        let base = BuildingKind::Workshop;
        let order = compiled.buildings[base.index()]
            .replacements
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        assert_eq!(
            order,
            [
                Some(BuildingKind::Factory),
                Some(BuildingKind::OilPowerPlant)
            ]
        );

        let other_leader = Player {
            leader: "other_leader".into(),
            ..player
        };
        assert!(building_admission(&compiled, BuildingKind::Workshop).available(&other_leader));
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

        // Thanh is not installed in this ruleset.
        rules
            .unique_districts
            .get_mut(DistrictKind::Canal)
            .unwrap()
            .replaces = Some(DistrictKind::Thanh);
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
        let owner = |civilization: &Option<Key>, leader: &Option<Key>| Player {
            civilization: civilization.as_deref().unwrap_or_default().into(),
            leader: leader.as_deref().unwrap_or_default().into(),
            ..Player::default()
        };
        players.extend(
            rules
                .unique_content
                .buildings
                .values()
                .map(|unique| owner(&unique.civilization, &unique.leader)),
        );
        players.extend(
            rules
                .unique_districts
                .values()
                .map(|unique| owner(&unique.civilization, &unique.leader)),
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
                        named.building_available(key),
                        "{key}"
                    );
                }
                for kind in rules.districts.keys() {
                    let actual = compiled.district_availability(&player, &kind).unwrap();
                    assert_eq!(actual.available, named.district_available(kind), "{kind}");
                    assert_eq!(
                        actual.canal_family,
                        district_matches(&rules, kind, DistrictKind::Canal),
                        "{kind}"
                    );
                }
            }
        }
    }
}
