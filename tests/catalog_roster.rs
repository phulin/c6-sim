use c6_sim::model::UnitKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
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
    for (key, c) in r.civilizations.iter() {
        civilization::validate_selection(
            &r,
            &CivilizationSelection {
                civilization: key,
                leader: c.default_leader.unwrap(),
            },
        )
        .unwrap();
        assert!(
            r.unique_content
                .items
                .values()
                .any(|u| u.civilization == Some(key)),
            "unique content for {key}"
        );
    }
    for l in r.leaders.values() {
        for civ in &l.civilizations {
            assert!(r.civilizations.contains_key(*civ));
        }
    }
    assert_eq!(
        r.leaders[LeaderKind::Eleanor].civilizations,
        vec![CivilizationKind::England, CivilizationKind::France]
    );
    assert_eq!(
        r.leaders[LeaderKind::KublaiKhan].civilizations,
        vec![CivilizationKind::China, CivilizationKind::Mongolia]
    );
}
#[test]
fn unique_replacements_and_generated_content_are_semantic() {
    let r = stock_ruleset();
    let roman = Player {
        civilization: Some(PlayerCivilization::Major(CivilizationKind::Rome)),
        leader: Some(LeaderKind::Trajan),
        ..Player::default()
    };
    let china = Player {
        civilization: Some(PlayerCivilization::Major(CivilizationKind::China)),
        leader: Some(LeaderKind::QinShiHuang),
        ..Player::default()
    };
    assert!(!civilization::content_available(
        &r,
        &roman,
        ContentKind::Unit,
        UnitKind::Swordsman
    ));
    assert!(civilization::content_available(
        &r,
        &roman,
        ContentKind::Unit,
        UnitKind::Legion
    ));
    assert!(!civilization::content_available(
        &r,
        &china,
        ContentKind::Unit,
        UnitKind::Legion
    ));
    assert!(civilization::content_available(
        &r,
        &china,
        ContentKind::Unit,
        UnitKind::Swordsman
    ));
    assert_eq!(
        civilization::district_for(&r, &roman, DistrictKind::Aqueduct),
        DistrictKind::Bath
    );
    let owner = |civilization: Option<CivilizationKind>, leader: Option<LeaderKind>| {
        let civilization = civilization.unwrap_or(CivilizationKind::Sweden);
        Player {
            civilization: Some(PlayerCivilization::Major(civilization)),
            leader: leader.or(r.civilizations[civilization].default_leader),
            ..Player::default()
        }
    };
    for kind in [
        ImprovementKind::RomanFort,
        ImprovementKind::Pa,
        ImprovementKind::QhapaqNan,
        ImprovementKind::Feitoria,
    ] {
        let unique = &r.unique_content.improvements[kind];
        assert!(!unique.constructible);
        assert!(!civilization::improvement_available(
            &r,
            &owner(unique.civilization, unique.leader),
            kind,
        ));
    }
    let general = &r.unique_content.items[UnitKind::ComandanteGeneral];
    assert!(!general.constructible);
    assert!(!civilization::content_available(
        &r,
        &owner(general.civilization, general.leader),
        ContentKind::Unit,
        UnitKind::ComandanteGeneral,
    ));
    // Kristina's Bibliotheque is a constructible tier-two Government Plaza
    // option, rather than a generated building or Intelligence Agency clone.
    let kristina = Player {
        civilization: Some(PlayerCivilization::Major(CivilizationKind::Sweden)),
        leader: Some(LeaderKind::Kristina),
        ..Player::default()
    };
    let library = &r.unique_content.buildings[BuildingKind::QueensBibliotheque];
    assert!(library.constructible);
    assert!(library.replaces.is_none());
    assert!(civilization::building_available(
        &r,
        &kristina,
        BuildingKind::QueensBibliotheque
    ));
    assert!(!civilization::building_available(
        &r,
        &roman,
        BuildingKind::QueensBibliotheque
    ));
    let library = &r.buildings[BuildingKind::QueensBibliotheque];
    assert_eq!(library.cost, 21700);
    assert_eq!(library.district, DistrictKind::GovernmentPlaza);
    assert_eq!(library.prerequisite_building_any.len(), 3);
    assert_eq!(library.mutually_exclusive_buildings.len(), 3);
    assert_eq!(
        r.improvements[ImprovementKind::Chemamull].yields.production,
        100
    );
    assert!(r.unique_content.buildings[BuildingKind::Marae].constructible);
    for kind in [ImprovementKind::Chemamull, ImprovementKind::OpenAirMuseum] {
        assert!(r.unique_content.improvements[kind].constructible);
    }
    for (id, u) in r.unique_content.items.iter() {
        let exists = match u.kind {
            ContentKind::Unit => r.units.contains_key(id),
        };
        assert!(exists, "catalog entry {id} has concrete typed definition");
        if let Some(base) = &u.replaces {
            let base_exists = match u.kind {
                ContentKind::Unit => r.units.contains_key(*base),
            };
            assert!(base_exists, "replacement base {base} for {id}");
        }
    }
    for (kind, unique) in r.unique_content.buildings.iter() {
        assert!(r.buildings.contains_key(kind));
        assert!(
            unique
                .replaces
                .is_none_or(|base| r.buildings.contains_key(base))
        );
    }

    for (kind, unique) in r.unique_content.improvements.iter() {
        assert!(
            r.improvements.contains_key(kind),
            "unique improvement {kind}"
        );
        if let Some(base) = unique.replaces {
            assert!(
                r.improvements.contains_key(base),
                "replacement base {base} for {kind}"
            );
        }
    }
    for (kind, unique) in r.unique_districts.iter() {
        assert!(r.districts.contains_key(kind), "unique district {kind}");
        let base = unique.replaces.unwrap();
        assert!(
            r.districts.contains_key(base),
            "replacement base {base} for {kind}"
        );
    }
}
#[test]
fn catalog_traits_have_real_consumers_and_fixed_point_values() {
    let r = stock_ruleset();
    let russian = Player {
        civilization: Some(PlayerCivilization::Major(CivilizationKind::Russia)),
        leader: Some(LeaderKind::Peter),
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
        civilization: Some(PlayerCivilization::Major(CivilizationKind::Greece)),
        leader: Some(LeaderKind::Gorgo),
        ..Player::default()
    };
    assert_eq!(civilization::kill_yields(&r, &gorgo, 20).culture, 1000);
    assert!(
        r.leaders[LeaderKind::QinShiHuang]
            .abilities
            .iter()
            .any(|a| matches!(a,Ability::UnitCharges{unit,extra:1} if *unit == UnitKind::Builder))
    );
    let chinese = Player {
        civilization: Some(PlayerCivilization::Major(CivilizationKind::China)),
        leader: Some(LeaderKind::QinShiHuang),
        ..Player::default()
    };
    assert_eq!(
        civilization::research_boost_percent(&r, &chinese, false),
        50
    );
    assert_eq!(civilization::research_boost_percent(&r, &chinese, true), 50);
}
