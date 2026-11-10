use c6_sim::{
    civilization::{self, Ability, CivilizationSelection, ContentKind},
    content::stock_ruleset,
    model::{Player, Plot, Terrain},
    yields::Yields,
};

#[test]
fn official_roster_has_compatible_defaults_and_all_personas() {
    let r = stock_ruleset();
    assert_eq!(r.civilizations.len(), 50);
    assert_eq!(r.leaders.len(), 75);
    assert_eq!(
        r.leaders
            .values()
            .map(|l| l.civilizations.len())
            .sum::<usize>(),
        77
    );
    for (key, c) in &r.civilizations {
        civilization::validate_selection(
            &r,
            &CivilizationSelection {
                civilization: key.clone(),
                leader: c.default_leader.clone(),
            },
        )
        .unwrap();
        assert!(
            !c.unsupported.is_empty(),
            "coverage gap must remain explicit for {key}"
        );
        assert!(
            r.unique_content
                .values()
                .any(|u| u.civilization.as_ref() == Some(key)),
            "unique content for {key}"
        );
    }
    for (key, l) in &r.leaders {
        assert!(!l.unsupported.is_empty(), "leader coverage for {key}");
        for civ in &l.civilizations {
            assert!(r.civilizations.contains_key(civ));
        }
    }
    assert_eq!(
        r.leaders["eleanor"].civilizations,
        vec!["england", "france"]
    );
    assert_eq!(
        r.leaders["kublai_khan"].civilizations,
        vec!["china", "mongolia"]
    );
}
#[test]
fn unique_replacements_and_generated_content_are_semantic() {
    let r = stock_ruleset();
    let roman = Player {
        civilization: "rome".into(),
        leader: "trajan".into(),
        ..Player::default()
    };
    let china = Player {
        civilization: "china".into(),
        leader: "qin_shi_huang".into(),
        ..Player::default()
    };
    assert!(!civilization::content_available(
        &r,
        &roman,
        ContentKind::Unit,
        "swordsman"
    ));
    assert!(civilization::content_available(
        &r,
        &roman,
        ContentKind::Unit,
        "legion"
    ));
    assert!(!civilization::content_available(
        &r,
        &china,
        ContentKind::Unit,
        "legion"
    ));
    assert!(civilization::content_available(
        &r,
        &china,
        ContentKind::Unit,
        "swordsman"
    ));
    assert_eq!(
        civilization::replacement_for(&r, &roman, ContentKind::District, "aqueduct"),
        "bath"
    );
    for key in [
        "roman_fort",
        "pa",
        "qhapaq_nan",
        "feitoria",
        "comandante_general",
    ] {
        let u = &r.unique_content[key];
        assert!(!u.constructible);
        let civ = u.civilization.as_deref().unwrap_or("sweden");
        let player = Player {
            civilization: civ.into(),
            leader: u
                .leader
                .clone()
                .unwrap_or_else(|| r.civilizations[civ].default_leader.clone()),
            ..Player::default()
        };
        assert!(!civilization::content_available(&r, &player, u.kind, key));
    }
    // Kristina's Bibliotheque is a constructible tier-two Government Plaza
    // option, rather than a generated building or Intelligence Agency clone.
    let kristina = Player {
        civilization: "sweden".into(),
        leader: "kristina".into(),
        ..Player::default()
    };
    let library = &r.unique_content["queens_bibliotheque"];
    assert!(library.constructible);
    assert!(library.replaces.is_none());
    assert!(civilization::content_available(
        &r,
        &kristina,
        ContentKind::Building,
        "queens_bibliotheque"
    ));
    assert!(!civilization::content_available(
        &r,
        &roman,
        ContentKind::Building,
        "queens_bibliotheque"
    ));
    let library = &r.buildings["queens_bibliotheque"];
    assert_eq!(library.cost, 21700);
    assert_eq!(library.district, "government_plaza");
    assert_eq!(library.prerequisite_building_any.len(), 3);
    assert_eq!(library.mutually_exclusive_buildings.len(), 3);
    assert_eq!(r.improvements["chemamull"].yields.production, 100);
    for key in ["marae", "chemamull", "open_air_museum"] {
        assert!(r.unique_content[key].constructible);
    }
    for (id, u) in &r.unique_content {
        let exists = match u.kind {
            ContentKind::Unit => r.units.contains_key(id),
            ContentKind::Building => r.buildings.contains_key(id),
            ContentKind::District => r.districts.contains_key(id),
            ContentKind::Improvement => r.improvements.contains_key(id),
        };
        assert!(exists, "catalog entry {id} has concrete typed definition");
        if let Some(base) = &u.replaces {
            let base_exists = match u.kind {
                ContentKind::Unit => r.units.contains_key(base),
                ContentKind::Building => r.buildings.contains_key(base),
                ContentKind::District => r.districts.contains_key(base),
                ContentKind::Improvement => r.improvements.contains_key(base),
            };
            assert!(base_exists, "replacement base {base} for {id}");
        }
    }
}
#[test]
fn catalog_traits_have_real_consumers_and_fixed_point_values() {
    let r = stock_ruleset();
    let russian = Player {
        civilization: "russia".into(),
        leader: "peter".into(),
        ..Player::default()
    };
    assert_eq!(civilization::founding_extra_tiles(&r, &russian), 5);
    let plot = Plot {
        terrain: Terrain::Tundra,
        ..Plot::default()
    };
    assert_eq!(
        civilization::plot_yields(&r, &russian, &plot),
        Yields {
            production: 100,
            faith: 100,
            ..Yields::ZERO
        }
    );
    let gorgo = Player {
        civilization: "greece".into(),
        leader: "gorgo".into(),
        ..Player::default()
    };
    assert_eq!(civilization::kill_yields(&r, &gorgo, 20).culture, 1000);
    assert!(
        r.leaders["qin_shi_huang"]
            .abilities
            .iter()
            .any(|a| matches!(a,Ability::UnitCharges{unit,extra:1} if unit=="builder"))
    );
    let chinese = Player {
        civilization: "china".into(),
        leader: "qin_shi_huang".into(),
        ..Player::default()
    };
    assert_eq!(
        civilization::research_boost_percent(&r, &chinese, false),
        50
    );
    assert_eq!(civilization::research_boost_percent(&r, &chinese, true), 50);
}
