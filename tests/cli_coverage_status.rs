//! Catalog descriptions are bounded simulator status, never native parity evidence.
use c6_sim::content::stock_ruleset;
use std::process::Command;

#[test]
fn catalog_counts_declared_entries_without_claiming_execution_coverage() {
    let rules = stock_ruleset();
    for (flag, count) in [
        ("--list-civilizations", rules.civilizations.len()),
        ("--list-leaders", rules.leaders.len()),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_c6-sim"))
            .arg(flag)
            .output()
            .unwrap();
        assert!(output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains(
            "registration and declared entry counts do not establish execution coverage"
        ));
        assert!(text.contains("no complete official-rules claim"));
        assert!(!text.contains("executable ability/modifier entries="));
        assert_eq!(
            text.matches("declared ability/modifier entries=").count(),
            count
        );
        let entries: Vec<_> = if flag == "--list-civilizations" {
            rules
                .civilizations
                .iter()
                .map(|(id, def)| (id, def.abilities.len() + def.modifiers.len()))
                .collect()
        } else {
            rules
                .leaders
                .iter()
                .map(|(id, def)| (id, def.abilities.len() + def.modifiers.len()))
                .collect()
        };
        for (id, entries) in entries {
            let line = text
                .lines()
                .find(|line| line.starts_with(&format!("{id}: ")))
                .unwrap();
            assert!(line.contains(&format!("declared ability/modifier entries={entries} |")));
        }
    }
}

#[test]
fn implemented_projects_and_wonder_rush_do_not_retain_stale_blanket_gaps() {
    let rules = stock_ruleset();
    assert!(
        !rules.leaders["yongle"]
            .unsupported
            .iter()
            .any(|gap| gap.starts_with("Lijia:"))
    );
    assert!(
        !rules.leaders["qin_shi_huang"]
            .unsupported
            .iter()
            .any(|gap| gap == "The First Emperor: Builder wonder-rush action unsupported")
    );
    // Unrelated, still documented limitations remain visible.
    assert!(
        rules.leaders["kublai_khan"]
            .unsupported
            .iter()
            .any(|gap| gap.contains("unsupported"))
    );
}
