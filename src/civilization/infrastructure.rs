//! Checked district and building replacement ancestry, independent of ownership.
use super::{ContentKind, UniqueContent};
use crate::{
    ids::Id,
    model::{BuildingKind, DistrictKind, Key, Player},
    rules::{
        BuildingDef, CivilizationKind, LeaderKind, Ruleset,
        compiled_buildings::{BuildingNames, BuildingTypeId},
        compiled_districts::{DistrictTypeId, DistrictTypeNames},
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
        ContentKind::District => rules.districts.contains_key(current),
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
    district_names: Arc<DistrictTypeNames>,
    buildings: Vec<DefinitionAvailability<BuildingTypeId, ()>>,
    districts: Vec<DefinitionAvailability<DistrictTypeId, bool>>,
}

#[derive(Clone, Copy)]
pub(crate) struct DistrictAvailability {
    pub(crate) available: bool,
    pub(crate) canal_family: bool,
}

impl CompiledInfrastructure {
    pub(crate) fn new(
        rules: &Ruleset,
        building_names: Arc<BuildingNames>,
        district_names: Arc<DistrictTypeNames>,
    ) -> Self {
        let buildings = compile_availability(
            rules,
            ContentKind::Building,
            building_names.keys(),
            |key| building_names.resolve(key),
            |key| root(rules, ContentKind::Building, key).ok().map(|_| ()),
        );
        let districts = compile_availability(
            rules,
            ContentKind::District,
            district_names.keys(),
            |key| district_names.resolve(key),
            |key| {
                fold_ancestors(rules, ContentKind::District, key, false, |canal, key| {
                    *canal |= key == "canal";
                })
                .ok()
                .map(|(_, canal)| canal)
            },
        );
        Self {
            building_names,
            district_names,
            buildings,
            districts,
        }
    }

    pub(crate) fn building_available(&self, player: &Player, kind: &BuildingKind) -> bool {
        kind.id_for(&self.building_names)
            .is_some_and(|id| self.buildings[id.index()].available_to(player, id))
    }

    pub(crate) fn district_availability(
        &self,
        player: &Player,
        kind: &DistrictKind,
    ) -> Option<DistrictAvailability> {
        let id = kind.id_for(&self.district_names)?;
        let entry = &self.districts[id.index()];
        Some(DistrictAvailability {
            available: entry.available_to(player, id),
            canal_family: entry.ancestry.unwrap_or(false),
        })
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
    ancestry: impl Fn(&str) -> Option<A>,
) -> Vec<DefinitionAvailability<I, A>> {
    let mut entries = keys
        .iter()
        .map(|key| DefinitionAvailability {
            ancestry: ancestry(key),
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
            if root(rules, ContentKind::District, installed).map_err(|error| error.to_string())?
                != root(rules, ContentKind::District, original)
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
        CompiledInfrastructure::new(
            rules,
            BuildingNames::new(rules),
            DistrictTypeNames::new(rules),
        )
    }

    #[test]
    fn authored_availability_keeps_ownership_order_and_checks_the_whole_chain() {
        let mut rules = Ruleset::default();
        rules
            .civilizations
            .insert("bespoke".into(), Default::default());
        for key in [
            "a_ordinary",
            "b_base",
            "canal",
            "cycle_a",
            "cycle_b",
            "cycle_child",
            "kind_conflict",
            "missing_parent",
            "z_extension",
        ] {
            rules.districts.insert(key.into(), DistrictDef::default());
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
        replace("a_missing", district, "b_base", bespoke(), leader(), false);
        replace("canal", district, "a_ordinary", bespoke(), None, true);
        replace("cycle_a", district, "cycle_b", None, None, true);
        replace("cycle_b", district, "cycle_a", None, None, true);
        replace("cycle_child", district, "cycle_b", None, None, true);
        replace(
            "kind_conflict",
            building,
            "base_building",
            None,
            leader(),
            true,
        );
        replace(
            "missing_parent",
            district,
            "nonexistent_district",
            None,
            None,
            true,
        );
        replace("z_extension", district, "canal", bespoke(), leader(), true);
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
        let district_available = |key: &str| {
            compiled
                .district_availability(&player, &key.into())
                .map(|facts| (facts.available, facts.canal_family))
        };
        assert_eq!(district_available("a_ordinary"), Some((false, false)));
        assert_eq!(district_available("b_base"), Some((false, false)));
        assert_eq!(district_available("canal"), Some((false, true)));
        assert_eq!(district_available("z_extension"), Some((true, true)));
        for invalid in [
            "cycle_a",
            "cycle_b",
            "cycle_child",
            "kind_conflict",
            "missing_parent",
        ] {
            assert_eq!(
                district_available(invalid),
                Some((false, false)),
                "{invalid}"
            );
        }
        assert_eq!(district_available("a_missing"), None);
        assert!(!compiled.building_available(&player, &"base_building".into()));
        assert!(!compiled.building_available(&player, &"own_building".into()));
        assert!(!compiled.building_available(&player, &"foreign_building".into()));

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

        let foreign_domain = {
            let mut other_rules = Ruleset::default();
            other_rules
                .districts
                .insert("z_extension".into(), DistrictDef::default());
            DistrictTypeNames::new(&other_rules)
        };
        let bound_elsewhere = foreign_domain.kind(foreign_domain.resolve("z_extension").unwrap());
        assert!(
            compiled
                .district_availability(&player, &bound_elsewhere)
                .unwrap()
                .available
        );
        assert_eq!(
            serde_json::to_string(&bound_elsewhere).unwrap(),
            "\"z_extension\""
        );

        let other_leader = Player {
            leader: "other_leader".into(),
            ..player
        };
        assert!(compiled.building_available(&other_leader, &"base_building".into()));
        assert!(
            compiled
                .district_availability(&other_leader, &"b_base".into())
                .unwrap()
                .available
        );
        assert!(
            !compiled
                .district_availability(&other_leader, &"z_extension".into())
                .unwrap()
                .available
        );

        rules.unique_content.get_mut("canal").unwrap().replaces = Some("absent".into());
        let compiled = compile(&rules);
        let extension = compiled
            .district_availability(&other_leader, &"z_extension".into())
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
                    let kind = compiled
                        .building_names
                        .kind(compiled.building_names.resolve(key).unwrap());
                    assert_eq!(
                        compiled.building_available(&player, &kind),
                        named.available(ContentKind::Building, key),
                        "{key}"
                    );
                }
                for key in rules.districts.keys() {
                    let kind = compiled
                        .district_names
                        .kind(compiled.district_names.resolve(key).unwrap());
                    let actual = compiled.district_availability(&player, &kind).unwrap();
                    assert_eq!(
                        actual.available,
                        named.available(ContentKind::District, key),
                        "{key}"
                    );
                    assert_eq!(
                        actual.canal_family,
                        matches_ancestor(&rules, ContentKind::District, key, "canal"),
                        "{key}"
                    );
                }
            }
        }
    }
}
