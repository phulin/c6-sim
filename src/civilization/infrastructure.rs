//! Checked district and building replacement ancestry, independent of ownership.
use super::ContentKind;
use crate::rules::{BuildingDef, Ruleset};
use std::fmt;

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
