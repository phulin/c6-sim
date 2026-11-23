//! Typed ordinary proposal/target construction; only world-rule agenda selection uses RNG.
use super::*;

use crate::{
    espionage::Mission,
    rules::{ResourceAcquisition, ResourceClass},
    space_race::SpaceProject,
};
use std::collections::BTreeSet;

const MILITARY_CLASSES: [&str; 7] = [
    "recon",
    "melee",
    "ranged",
    "siege",
    "anti_cavalry",
    "light_cavalry",
    "heavy_cavalry",
];
const LEGACY_MILITARY_CLASSES: [&str; 7] = [
    "naval_melee",
    "naval_ranged",
    "naval_raider",
    "naval_carrier",
    "giant_death_robot",
    "air_fighter",
    "air_bomber",
];
const MERCENARY_CURRENCIES: [&str; 3] = ["production", "gold", "faith"];
const POWER_PLANTS: [&str; 3] = ["nuclear_power_plant", "coal_power_plant", "oil_power_plant"];
const DISTRICTS: [&str; 14] = [
    "city_center",
    "holy_site",
    "campus",
    "encampment",
    "harbor",
    "aerodrome",
    "commercial_hub",
    "entertainment_complex",
    "theater_square",
    "industrial_zone",
    "government_plaza",
    "water_park",
    // Optional districts follow their installation order.
    "diplomatic_quarter",
    "preserve",
];
const GOVERNMENTS: [&str; 12] = [
    "autocracy",
    "oligarchy",
    "classical_republic",
    "monarchy",
    "theocracy",
    "merchant_republic",
    "fascism",
    "communism",
    "democracy",
    "corporate_libertarianism",
    "digital_democracy",
    "synthetic_technocracy",
];
const PROJECTS: [&str; 10] = [
    SpaceProject::EarthSatellite.key(),
    SpaceProject::MoonLanding.key(),
    "manhattan_project",
    "operation_ivy",
    "build_nuclear_device",
    "build_thermonuclear_device",
    SpaceProject::MarsColony.key(),
    SpaceProject::ExoplanetExpedition.key(),
    SpaceProject::LagrangeLaser.key(),
    SpaceProject::TerrestrialLaser.key(),
];
const MISSIONS: [Mission; 10] = [
    Mission::DisruptRocketry,
    Mission::GreatWorkHeist,
    Mission::RecruitPartisans,
    Mission::SabotageProduction,
    Mission::SiphonFunds,
    Mission::StealTechBoost,
    Mission::FabricateScandal,
    Mission::FomentUnrest,
    Mission::NeutralizeGovernor,
    Mission::BreachDam,
];
const LUXURIES: [&str; 27] = [
    "citrus", "cocoa", "coffee", "cotton", "diamonds", "dyes", "furs", "gypsum", "incense",
    "ivory", "jade", "marble", "mercury", "pearls", "salt", "silk", "silver", "spices", "sugar",
    "tea", "tobacco", "truffles", "whales", "wine", "amber", "olives", "turtles",
];

fn district_available(rules: &Ruleset, key: &str, era: Era) -> bool {
    rules.districts.get(key).is_some_and(|district| {
        district.requirements.technology.as_ref().is_none_or(|key| {
            rules
                .technologies
                .get(key)
                .is_some_and(|tech| tech.era <= era)
        }) && district
            .requirements
            .civic
            .as_ref()
            .is_none_or(|key| rules.civics.get(key).is_some_and(|civic| civic.era <= era))
    })
}

fn map_luxury_targets(rules: &Ruleset, game: &Game) -> Vec<Target> {
    let present: BTreeSet<_> = game
        .board
        .plots
        .iter()
        .filter_map(|plot| plot.resource.as_deref())
        .collect();
    LUXURIES
        .into_iter()
        .chain(
            rules
                .resources
                .keys()
                .map(String::as_str)
                .filter(|key| !LUXURIES.contains(key)),
        )
        .filter(|key| {
            present.contains(key)
                && rules.resources.get(*key).is_some_and(|resource| {
                    resource.class == ResourceClass::Luxury
                        && resource.acquisition == ResourceAcquisition::Map
                        && !resource.valid_terrains.is_empty()
                })
        })
        .map(|key| Target::Resource(key.into()))
        .collect()
}

fn governor_eligible(game: &Game, kind: crate::diplomacy::GovernorKind) -> bool {
    kind != crate::diplomacy::GovernorKind::Ibrahim
        || game
            .players
            .iter()
            .any(|(_, p)| p.alive && p.leader == "suleiman")
}

fn living_city_state_types(game: &Game) -> impl Iterator<Item = CityStateType> + '_ {
    game.systems
        .diplomacy
        .city_states
        .iter()
        .filter(|(id, _)| game.players.get(**id).is_some_and(|p| p.alive))
        .map(|(_, state)| CityStateType::from(state.category))
}

/// Ordered proposal choices before voter-specific restrictions.
pub fn targets(rules: &Ruleset, game: &Game, resolution: Resolution) -> Vec<Target> {
    match resolution {
        Resolution::DiplomaticVictory
        | Resolution::TradePolicy
        | Resolution::ArmsControl
        | Resolution::BorderControl
        | Resolution::MigrationTreaty
        | Resolution::PublicRelations => majors(game).into_iter().map(Target::Player).collect(),
        Resolution::MilitaryAdvisory => MILITARY_CLASSES
            .into_iter()
            .map(|key| Target::UnitClass(key.into()))
            .collect(),
        Resolution::UrbanDevelopment => DISTRICTS
            .into_iter()
            .filter(|key| district_available(rules, key, game.world.era))
            .map(|key| Target::District(key.into()))
            .collect(),
        Resolution::MercenaryCompanies => MERCENARY_CURRENCIES
            .into_iter()
            .map(|key| Target::Currency(key.into()))
            .collect(),
        Resolution::Patronage => crate::culture::Class::ALL
            .into_iter()
            .filter(|class| crate::culture::candidate(game, *class).is_some())
            .map(|class| Target::GreatPersonClass(class.key().into()))
            .collect(),
        Resolution::LuxuryPolicy => game
            .systems
            .congress
            .luxury_targets
            .clone()
            .unwrap_or_else(|| map_luxury_targets(rules, game)),
        Resolution::PolicyTreaty => rules.policies.keys().cloned().map(Target::Policy).collect(),
        Resolution::PublicWorks => PROJECTS
            .into_iter()
            .filter(|key| rules.projects.contains_key(*key))
            .map(|key| Target::Project(key.into()))
            .collect(),
        Resolution::WorldReligion => game.world.religions.ids().map(Target::Religion).collect(),
        Resolution::GovernanceDoctrine => crate::diplomacy::GovernorKind::ALL
            .into_iter()
            .filter(|kind| governor_eligible(game, *kind))
            .map(Target::Governor)
            .collect(),
        Resolution::HeritageOrganization => [
            WorkType::Sculpture,
            WorkType::Portrait,
            WorkType::Landscape,
            WorkType::ReligiousArt,
            WorkType::Artifact,
            WorkType::Writing,
            WorkType::Music,
            WorkType::Relic,
        ]
        .into_iter()
        .map(Target::Work)
        .collect(),
        Resolution::WorldIdeology => GOVERNMENTS
            .into_iter()
            .filter(|key| {
                rules
                    .governments
                    .get(*key)
                    .is_some_and(|g| g.wildcard_slots > 0)
            })
            .map(|key| Target::Government(key.into()))
            .collect(),
        Resolution::Sovereignty => [
            CityStateType::Scientific,
            CityStateType::Religious,
            CityStateType::Trade,
            CityStateType::Cultural,
            CityStateType::Militaristic,
            CityStateType::Industrial,
        ]
        .into_iter()
        .map(Target::CityState)
        .collect(),
        Resolution::TreatyOrganization => living_city_state_types(game)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(Target::CityState)
            .collect(),
        Resolution::GlobalEnergyTreaty => POWER_PLANTS
            .into_iter()
            .filter(|key| rules.buildings.contains_key(*key))
            .map(|key| Target::Building(key.into()))
            .collect(),
        Resolution::DeforestationTreaty => [
            ClearableFeature::Rainforest,
            ClearableFeature::Woods,
            ClearableFeature::Marsh,
        ]
        .into_iter()
        .map(Target::Feature)
        .collect(),
        Resolution::EspionagePact => MISSIONS.into_iter().map(Target::Mission).collect(),
        Resolution::ScoredCompetition(kind) => vec![Target::Competition(kind)],
    }
}
pub(super) fn regular_agenda(rules: &Ruleset, game: &mut Game) -> Vec<Agenda> {
    let era = game.world.era;
    // Agenda eligibility reads the current map even after ballot choices have been cached.
    let current_luxuries = map_luxury_targets(rules, game);
    let mut roster: Vec<_> = ROSTER
        .iter()
        .copied()
        .filter(|resolution| {
            resolution.supported()
                && resolution.available_in(era)
                && match resolution {
                    Resolution::LuxuryPolicy => !current_luxuries.is_empty(),
                    _ => !targets(rules, game, *resolution).is_empty(),
                }
        })
        .collect();
    let mut agenda = vec![];
    for _ in 0..2.min(roster.len()) {
        let n = game.rng.gameplay.below(roster.len() as u32).unwrap() as usize;
        let resolution = roster.remove(n);
        if resolution == Resolution::LuxuryPolicy && game.systems.congress.luxury_targets.is_none()
        {
            game.systems.congress.luxury_targets = Some(current_luxuries.clone());
        }
        agenda.push(Agenda {
            resolution,
            ballots: BTreeMap::new(),
        });
    }
    if era >= Era::Modern {
        agenda.push(Agenda {
            resolution: Resolution::DiplomaticVictory,
            ballots: BTreeMap::new(),
        });
    }
    let sweden = game
        .players
        .iter()
        .any(|(_, p)| p.alive && p.kind == PlayerKind::Major && p.civilization == "sweden");
    let competitions: Vec<_> = ScoredKind::ALL
        .into_iter()
        .filter(|kind| {
            Resolution::ScoredCompetition(*kind).supported()
                && kind.available_in(era, sweden)
                && !game.systems.congress.scored.iter().any(|c| {
                    c.kind == *kind
                        && (!c.resolved
                            || game.turn < c.opened.saturating_add(scaled_turns(game, 60)))
                })
        })
        .collect();
    if let Some(n) = game.rng.gameplay.below(competitions.len() as u32) {
        agenda.push(Agenda {
            resolution: Resolution::ScoredCompetition(competitions[n as usize]),
            ballots: BTreeMap::new(),
        });
    }
    agenda
}

/// Recognize identities in saved votes and enactments, including older target domains.
pub(super) fn stored_target_valid(
    rules: &Ruleset,
    game: &Game,
    resolution: Resolution,
    target: &Target,
) -> bool {
    match (resolution, target) {
        (
            Resolution::DiplomaticVictory
            | Resolution::TradePolicy
            | Resolution::ArmsControl
            | Resolution::BorderControl
            | Resolution::MigrationTreaty
            | Resolution::PublicRelations,
            Target::Player(id),
        ) => game.players.contains(*id),
        (Resolution::MilitaryAdvisory, Target::UnitClass(key)) => {
            MILITARY_CLASSES.contains(&key.as_str())
                || LEGACY_MILITARY_CLASSES.contains(&key.as_str())
        }
        (Resolution::UrbanDevelopment, Target::District(key)) => rules.districts.contains_key(key),
        (Resolution::MercenaryCompanies, Target::Currency(key)) => {
            MERCENARY_CURRENCIES.contains(&key.as_str())
        }
        (Resolution::Patronage, Target::GreatPersonClass(key)) => crate::culture::Class::ALL
            .iter()
            .any(|class| class.key() == key),
        (Resolution::LuxuryPolicy, Target::Resource(key)) => rules
            .resources
            .get(key)
            .is_some_and(|resource| resource.class == ResourceClass::Luxury),
        (Resolution::PolicyTreaty, Target::Policy(key)) => rules.policies.contains_key(key),
        (Resolution::PublicWorks, Target::Project(key)) => rules.projects.contains_key(key),
        (Resolution::WorldReligion, Target::Religion(id)) => game.world.religions.contains(*id),
        (Resolution::GovernanceDoctrine, Target::Governor(_))
        | (Resolution::HeritageOrganization, Target::Work(_))
        | (Resolution::TreatyOrganization | Resolution::Sovereignty, Target::CityState(_))
        | (Resolution::DeforestationTreaty, Target::Feature(_)) => true,
        (Resolution::WorldIdeology, Target::Government(key)) => rules.governments.contains_key(key),
        (Resolution::GlobalEnergyTreaty, Target::Building(key)) => {
            rules.buildings.contains_key(key) && POWER_PLANTS.contains(&key.as_str())
        }
        (Resolution::EspionagePact, Target::Mission(mission)) => crate::espionage::MISSIONS
            .iter()
            .any(|definition| definition.mission == *mission && definition.base_success < 100),
        (Resolution::ScoredCompetition(kind), Target::Competition(target)) => kind == *target,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        culture::{ArtKind, WorkKind},
        setup::{GameConfig, new_game},
    };

    fn fixture() -> (Ruleset, Game) {
        let rules = Ruleset::stock();
        let game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                ..Default::default()
            },
        )
        .unwrap();
        (rules, game)
    }

    #[test]
    fn stock_targets_follow_native_core_order() {
        let (rules, mut game) = fixture();
        game.world.era = Era::Future;
        for (resolution, target, expected) in [
            (
                Resolution::MilitaryAdvisory,
                Target::UnitClass as fn(String) -> Target,
                "recon melee ranged siege anti_cavalry light_cavalry heavy_cavalry",
            ),
            (
                Resolution::UrbanDevelopment,
                Target::District,
                "city_center holy_site campus encampment harbor aerodrome commercial_hub \
                 entertainment_complex theater_square industrial_zone government_plaza water_park \
                 diplomatic_quarter preserve",
            ),
            (
                Resolution::MercenaryCompanies,
                Target::Currency,
                "production gold faith",
            ),
            (
                Resolution::GlobalEnergyTreaty,
                Target::Building,
                "nuclear_power_plant coal_power_plant oil_power_plant",
            ),
            (
                Resolution::WorldIdeology,
                Target::Government,
                "autocracy oligarchy classical_republic monarchy theocracy merchant_republic \
                 fascism communism democracy corporate_libertarianism digital_democracy synthetic_technocracy",
            ),
            (
                Resolution::PublicWorks,
                Target::Project,
                "launch_earth_satellite launch_moon_landing manhattan_project operation_ivy \
                 build_nuclear_device build_thermonuclear_device launch_mars_colony \
                 launch_exoplanet_expedition lagrange_laser_station terrestrial_laser_station",
            ),
        ] {
            assert_eq!(
                targets(&rules, &game, resolution),
                expected
                    .split_whitespace()
                    .map(|key| target(key.into()))
                    .collect::<Vec<_>>(),
                "{resolution:?}"
            );
        }
        assert_eq!(
            targets(&rules, &game, Resolution::Sovereignty),
            [
                CityStateType::Scientific,
                CityStateType::Religious,
                CityStateType::Trade,
                CityStateType::Cultural,
                CityStateType::Militaristic,
                CityStateType::Industrial,
            ]
            .map(Target::CityState)
        );
        assert_eq!(
            targets(&rules, &game, Resolution::DeforestationTreaty),
            [
                ClearableFeature::Rainforest,
                ClearableFeature::Woods,
                ClearableFeature::Marsh
            ]
            .map(Target::Feature)
        );
        assert_eq!(
            targets(&rules, &game, Resolution::EspionagePact),
            [
                Mission::DisruptRocketry,
                Mission::GreatWorkHeist,
                Mission::RecruitPartisans,
                Mission::SabotageProduction,
                Mission::SiphonFunds,
                Mission::StealTechBoost,
                Mission::FabricateScandal,
                Mission::FomentUnrest,
                Mission::NeutralizeGovernor,
                Mission::BreachDam,
            ]
            .map(Target::Mission)
        );
        for resolution in [
            Resolution::PolicyTreaty,
            Resolution::GovernanceDoctrine,
            Resolution::TreatyOrganization,
        ] {
            assert!(resolution.supported());
            assert!(!ROSTER.contains(&resolution));
        }
    }

    #[test]
    fn patronage_and_world_religion_keep_live_candidates_in_core_order() {
        let (rules, mut game) = fixture();
        let expected = [
            "general",
            "admiral",
            "engineer",
            "merchant",
            "prophet",
            "scientist",
            "writer",
            "artist",
            "musician",
        ];
        let person_targets = |keys: &[&str]| {
            keys.iter()
                .map(|key| Target::GreatPersonClass((*key).into()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            targets(&rules, &game, Resolution::Patronage),
            person_targets(&expected)
        );
        game.systems.culture.claimed.extend(
            crate::culture::roster()
                .iter()
                .filter(|person| person.class == crate::culture::Class::Prophet)
                .map(|person| person.id.clone()),
        );
        assert_eq!(
            targets(&rules, &game, Resolution::Patronage),
            person_targets(&[
                "general",
                "admiral",
                "engineer",
                "merchant",
                "scientist",
                "writer",
                "artist",
                "musician",
            ])
        );

        let religion_targets = ["Zulu", "Alpha"].map(|name| {
            Target::Religion(game.world.religions.insert(Religion {
                name: name.into(),
                ..Default::default()
            }))
        });
        assert_eq!(
            targets(&rules, &game, Resolution::WorldReligion),
            religion_targets
        );
    }

    #[test]
    fn urban_development_checks_both_prerequisite_eras_and_installed_districts() {
        let (mut rules, mut game) = fixture();
        let campus = rules.districts.get_mut("campus").unwrap();
        campus.requirements.civic = Some("natural_history".into());
        let campus = Target::District("campus".into());
        let aerodrome = Target::District("aerodrome".into());
        let preserve = Target::District("preserve".into());
        game.world.era = Era::Classical;
        let early = targets(&rules, &game, Resolution::UrbanDevelopment);
        assert!(!early.contains(&campus));
        assert!(!early.contains(&aerodrome));
        assert!(early.contains(&preserve));
        game.world.era = Era::Modern;
        let late = targets(&rules, &game, Resolution::UrbanDevelopment);
        assert!(late.contains(&campus));
        assert!(late.contains(&aerodrome));
        rules.districts.remove("preserve");
        assert!(!targets(&rules, &game, Resolution::UrbanDevelopment).contains(&preserve));
    }

    #[test]
    fn luxury_policy_uses_map_presence_and_rebuilds_its_runtime_cache_after_load() {
        let (mut rules, mut game) = fixture();
        let authored = rules.resources["citrus"].clone();
        rules.resources.insert("authored_luxury".into(), authored);
        rules.resources.insert(
            "placed_only".into(),
            crate::rules::ResourceDef {
                class: ResourceClass::Luxury,
                ..Default::default()
            },
        );
        for plot in &mut game.board.plots {
            plot.resource = None;
        }
        let has_no_targets =
            |game: &Game| targets(&rules, game, Resolution::LuxuryPolicy).is_empty();
        assert!(has_no_targets(&game));
        for (plot, key) in game.board.plots.iter_mut().zip([
            "turtles",
            "jeans",
            "citrus",
            "cocoa",
            "citrus",
            "authored_luxury",
            "placed_only",
        ]) {
            plot.resource = Some(key.into());
        }
        let expected = ["citrus", "cocoa", "turtles", "authored_luxury"]
            .map(|key| Target::Resource(key.into()));
        assert_eq!(targets(&rules, &game, Resolution::LuxuryPolicy), expected);
        assert!(game.systems.congress.luxury_targets.is_none());
        game.world.era = Era::Medieval;
        let mut drought = game.clone();
        for plot in &mut drought.board.plots {
            plot.resource = None;
        }
        assert!(
            !regular_agenda(&rules, &mut drought)
                .iter()
                .any(|entry| entry.resolution == Resolution::LuxuryPolicy)
        );
        assert!(drought.systems.congress.luxury_targets.is_none());

        let selected_seed = (0..128)
            .find(|&seed| {
                game.rng.gameplay = crate::rng::Rng::new(seed);
                let selected = regular_agenda(&rules, &mut game)
                    .iter()
                    .any(|entry| entry.resolution == Resolution::LuxuryPolicy);
                assert_eq!(game.systems.congress.luxury_targets.is_some(), selected);
                selected
            })
            .unwrap();
        assert_eq!(
            game.systems.congress.luxury_targets.as_deref(),
            Some(expected.as_slice())
        );
        for plot in &mut game.board.plots {
            plot.resource = None;
        }
        assert_eq!(targets(&rules, &game, Resolution::LuxuryPolicy), expected);
        game.rng.gameplay = crate::rng::Rng::new(selected_seed);
        assert!(
            !regular_agenda(&rules, &mut game)
                .iter()
                .any(|entry| entry.resolution == Resolution::LuxuryPolicy)
        );
        let restored: Game = serde_json::from_value(serde_json::to_value(&game).unwrap()).unwrap();
        assert!(has_no_targets(&restored));
    }

    #[test]
    fn heritage_subtypes_apply_separately_and_legacy_art_effects_restore() {
        let (rules, mut game) = fixture();
        assert_eq!(
            targets(&rules, &game, Resolution::HeritageOrganization),
            [
                WorkType::Sculpture,
                WorkType::Portrait,
                WorkType::Landscape,
                WorkType::ReligiousArt,
                WorkType::Artifact,
                WorkType::Writing,
                WorkType::Music,
                WorkType::Relic,
            ]
            .map(Target::Work)
        );
        for (target, kind) in [
            (WorkType::Sculpture, ArtKind::Sculpture),
            (WorkType::Portrait, ArtKind::Portrait),
            (WorkType::Landscape, ArtKind::Landscape),
            (WorkType::ReligiousArt, ArtKind::Religious),
        ] {
            let law = Enactment {
                resolution: Resolution::HeritageOrganization,
                target: Target::Work(target),
                side: Side::A,
                expires: game.turn + 30,
            };
            game.systems.congress.active = vec![law];
            for art in [
                ArtKind::Sculpture,
                ArtKind::Portrait,
                ArtKind::Landscape,
                ArtKind::Religious,
                ArtKind::Unclassified,
            ] {
                assert_eq!(
                    work_tourism_percent(&game, WorkKind::Art(art)),
                    if art == kind { 100 } else { 0 }
                );
            }
        }
        game.systems.congress.active[0].target = Target::Work(WorkType::Art);
        let restored = serde_json::from_value(serde_json::to_value(&game).unwrap()).unwrap();
        validate_state(&rules, &restored).unwrap();
        assert_eq!(
            work_tourism_percent(&restored, WorkKind::Art(ArtKind::Portrait)),
            100
        );
        assert_eq!(
            work_tourism_percent(&restored, WorkKind::Art(ArtKind::Religious)),
            100
        );
        assert_eq!(work_tourism_percent(&restored, WorkKind::Writing), 0);
    }

    #[test]
    fn historical_targets_are_recognized_even_when_outside_current_choices() {
        let (rules, mut game) = fixture();
        game.world.era = Era::Modern;
        let voter = game.active_player;
        let agenda = [
            (
                Resolution::MilitaryAdvisory,
                Target::UnitClass("air_bomber".into()),
            ),
            (
                Resolution::UrbanDevelopment,
                Target::District("aqueduct".into()),
            ),
            (
                Resolution::WorldIdeology,
                Target::Government("chiefdom".into()),
            ),
            (
                Resolution::PublicWorks,
                Target::Project("campus_research_grants".into()),
            ),
            (Resolution::LuxuryPolicy, Target::Resource("jeans".into())),
            (
                Resolution::HeritageOrganization,
                Target::Work(WorkType::Art),
            ),
        ]
        .into_iter()
        .map(|(resolution, target)| {
            assert!(!targets(&rules, &game, resolution).contains(&target));
            Agenda {
                resolution,
                ballots: [(
                    voter,
                    Some(Ballot {
                        side: Side::A,
                        target,
                        votes: 1,
                        cost: 0,
                        favor_before: 0,
                    }),
                )]
                .into(),
            }
        })
        .collect();
        game.systems.congress.session = Some(Session {
            opened: game.turn,
            participants: vec![voter],
            agenda,
        });
        let restored = serde_json::from_value(serde_json::to_value(&game).unwrap()).unwrap();
        validate_state(&rules, &restored).unwrap();
    }
}
