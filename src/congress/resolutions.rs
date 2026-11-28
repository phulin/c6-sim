//! Typed ordinary proposal/target construction; only world-rule agenda selection uses RNG.
use super::*;
use crate::model::BuildingKind;
#[cfg(test)]
use crate::model::CivilizationKind;
use crate::model::DistrictKind;
use crate::model::GovernmentKind;
use crate::model::LeaderKind;
#[cfg(test)]
use crate::model::PlayerCivilization;

use crate::{
    engine::Currency,
    espionage::Mission,
    rules::{ResourceAcquisition, ResourceClass, UnitClass},
    space_race::SpaceProject,
};
use std::collections::BTreeSet;

const MILITARY_CLASSES: [UnitClass; 7] = [
    UnitClass::Recon,
    UnitClass::Melee,
    UnitClass::Ranged,
    UnitClass::Siege,
    UnitClass::AntiCavalry,
    UnitClass::LightCavalry,
    UnitClass::HeavyCavalry,
];
const LEGACY_MILITARY_CLASSES: [UnitClass; 7] = [
    UnitClass::NavalMelee,
    UnitClass::NavalRanged,
    UnitClass::NavalRaider,
    UnitClass::NavalCarrier,
    UnitClass::GiantDeathRobot,
    UnitClass::AirFighter,
    UnitClass::AirBomber,
];
const MERCENARY_CURRENCIES: [MercenaryCurrency; 3] = [
    MercenaryCurrency::Production,
    MercenaryCurrency::Purchase(Currency::Gold),
    MercenaryCurrency::Purchase(Currency::Faith),
];
const POWER_PLANTS: [BuildingKind; 3] = [
    BuildingKind::NuclearPowerPlant,
    BuildingKind::CoalPowerPlant,
    BuildingKind::OilPowerPlant,
];
const DISTRICTS: [DistrictKind; 14] = [
    DistrictKind::CityCenter,
    DistrictKind::HolySite,
    DistrictKind::Campus,
    DistrictKind::Encampment,
    DistrictKind::Harbor,
    DistrictKind::Aerodrome,
    DistrictKind::CommercialHub,
    DistrictKind::EntertainmentComplex,
    DistrictKind::TheaterSquare,
    DistrictKind::IndustrialZone,
    DistrictKind::GovernmentPlaza,
    DistrictKind::WaterPark,
    // Optional districts follow their installation order.
    DistrictKind::DiplomaticQuarter,
    DistrictKind::Preserve,
];
const GOVERNMENTS: [GovernmentKind; 12] = [
    GovernmentKind::Autocracy,
    GovernmentKind::Oligarchy,
    GovernmentKind::ClassicalRepublic,
    GovernmentKind::Monarchy,
    GovernmentKind::Theocracy,
    GovernmentKind::MerchantRepublic,
    GovernmentKind::Fascism,
    GovernmentKind::Communism,
    GovernmentKind::Democracy,
    GovernmentKind::CorporateLibertarianism,
    GovernmentKind::DigitalDemocracy,
    GovernmentKind::SyntheticTechnocracy,
];
const PROJECTS: [ProjectKind; 10] = [
    SpaceProject::EarthSatellite.kind(),
    SpaceProject::MoonLanding.kind(),
    ProjectKind::ManhattanProject,
    ProjectKind::OperationIvy,
    ProjectKind::BuildNuclearDevice,
    ProjectKind::BuildThermonuclearDevice,
    SpaceProject::MarsColony.kind(),
    SpaceProject::ExoplanetExpedition.kind(),
    SpaceProject::LagrangeLaser.kind(),
    SpaceProject::TerrestrialLaser.kind(),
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
const LUXURIES: [ResourceKind; 27] = [
    ResourceKind::Citrus,
    ResourceKind::Cocoa,
    ResourceKind::Coffee,
    ResourceKind::Cotton,
    ResourceKind::Diamonds,
    ResourceKind::Dyes,
    ResourceKind::Furs,
    ResourceKind::Gypsum,
    ResourceKind::Incense,
    ResourceKind::Ivory,
    ResourceKind::Jade,
    ResourceKind::Marble,
    ResourceKind::Mercury,
    ResourceKind::Pearls,
    ResourceKind::Salt,
    ResourceKind::Silk,
    ResourceKind::Silver,
    ResourceKind::Spices,
    ResourceKind::Sugar,
    ResourceKind::Tea,
    ResourceKind::Tobacco,
    ResourceKind::Truffles,
    ResourceKind::Whales,
    ResourceKind::Wine,
    ResourceKind::Amber,
    ResourceKind::Olives,
    ResourceKind::Turtles,
];

fn district_available(rules: &Ruleset, key: DistrictKind, era: Era) -> bool {
    rules.districts.get(key).is_some_and(|district| {
        district.requirements.technology.as_ref().is_none_or(|key| {
            rules
                .technologies
                .get(&(*key).into())
                .is_some_and(|tech| tech.era <= era)
        }) && district.requirements.civic.as_ref().is_none_or(|key| {
            rules
                .civics
                .get(&(*key).into())
                .is_some_and(|civic| civic.era <= era)
        })
    })
}

fn map_luxury_targets(rules: &Ruleset, game: &Game) -> Vec<Target> {
    let present: BTreeSet<_> = game
        .board
        .plots
        .iter()
        .filter_map(|plot| plot.resource)
        .collect();
    LUXURIES
        .into_iter()
        .chain(rules.resources.keys().filter(|key| !LUXURIES.contains(key)))
        .filter(|key| {
            present.contains(key)
                && rules.resources.get(*key).is_some_and(|resource| {
                    resource.class == ResourceClass::Luxury
                        && resource.acquisition == ResourceAcquisition::Map
                        && !resource.valid_terrains.is_empty()
                })
        })
        .map(Target::Resource)
        .collect()
}

fn governor_eligible(game: &Game, kind: crate::diplomacy::GovernorKind) -> bool {
    kind != crate::diplomacy::GovernorKind::Ibrahim
        || game
            .players
            .iter()
            .any(|(_, p)| p.alive && p.leader == Some(LeaderKind::Suleiman))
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
            .map(Target::UnitClass)
            .collect(),
        Resolution::UrbanDevelopment => DISTRICTS
            .into_iter()
            .filter(|&key| district_available(rules, key, game.world.era))
            .map(|key| Target::District(key))
            .collect(),
        Resolution::MercenaryCompanies => MERCENARY_CURRENCIES
            .into_iter()
            .map(Target::Currency)
            .collect(),
        Resolution::Patronage => crate::culture::Class::ALL
            .into_iter()
            .filter(|class| crate::culture::candidate(game, *class).is_some())
            .map(Target::GreatPersonClass)
            .collect(),
        Resolution::LuxuryPolicy => game
            .systems
            .congress
            .luxury_targets
            .clone()
            .unwrap_or_else(|| map_luxury_targets(rules, game)),
        Resolution::PolicyTreaty => rules.policies.keys().map(Target::Policy).collect(),
        Resolution::PublicWorks => PROJECTS
            .into_iter()
            .filter(|key| rules.projects.contains_key(*key))
            .map(Target::Project)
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
            .map(Target::Government)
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
            .map(Target::Building)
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
fn ordinary_candidates(game: &Game, has_map_luxuries: bool) -> Vec<Resolution> {
    ROSTER
        .iter()
        .copied()
        .filter(|resolution| {
            resolution.available_in(game.world.era)
                && match resolution {
                    Resolution::LuxuryPolicy => has_map_luxuries,
                    Resolution::WorldReligion => !game.world.religions.is_empty(),
                    _ => true,
                }
        })
        .collect()
}

fn select_ordinary(
    rng: &mut crate::rng::Rng,
    mut candidates: Vec<Resolution>,
    previous: &[Resolution],
) -> Vec<Resolution> {
    let draw_count = candidates.len().min(3);
    let mut drawn: Vec<_> = (0..draw_count)
        .map(|_| {
            let index = rng.below(candidates.len() as u32).unwrap() as usize;
            candidates.remove(index)
        })
        .collect();
    if draw_count == 3
        && let Some(index) = drawn
            .iter()
            .position(|resolution| previous.contains(resolution))
    {
        drawn.remove(index);
    }
    drawn.truncate(2);
    drawn
}

pub(super) fn regular_agenda(rules: &Ruleset, game: &mut Game) -> Vec<Agenda> {
    let era = game.world.era;
    // Agenda eligibility reads the current map even after ballot choices have been cached.
    let current_luxuries = map_luxury_targets(rules, game);
    let candidates = ordinary_candidates(game, !current_luxuries.is_empty());
    let state = &mut game.systems.congress;
    let ordinary = select_ordinary(
        &mut game.rng.gameplay,
        candidates,
        &state.previous_ordinary_resolutions,
    );
    if ordinary.contains(&Resolution::LuxuryPolicy) && state.luxury_targets.is_none() {
        state.luxury_targets = Some(current_luxuries);
    }
    let mut agenda: Vec<_> = ordinary
        .iter()
        .map(|&resolution| Agenda {
            resolution,
            ballots: BTreeMap::new(),
        })
        .collect();
    state.previous_ordinary_resolutions = ordinary;
    if Resolution::DiplomaticVictory.available_in(era)
        && game
            .world
            .victory_conditions
            .is_enabled(VictoryKind::Diplomacy)
    {
        // The separate victory resolution pool has one candidate.
        let _ = game.rng.gameplay.below(1);
        agenda.push(Agenda {
            resolution: Resolution::DiplomaticVictory,
            ballots: BTreeMap::new(),
        });
    }
    if let Some(kind) = draw_scored_discussion(rules, game) {
        agenda.push(Agenda {
            resolution: Resolution::ScoredCompetition(kind),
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
        (Resolution::MilitaryAdvisory, Target::UnitClass(class)) => {
            MILITARY_CLASSES.contains(class) || LEGACY_MILITARY_CLASSES.contains(class)
        }
        (Resolution::UrbanDevelopment, Target::District(key)) => rules.districts.contains_key(*key),
        (Resolution::MercenaryCompanies, Target::Currency(_))
        | (Resolution::Patronage, Target::GreatPersonClass(_)) => true,
        (Resolution::LuxuryPolicy, Target::Resource(key)) => rules
            .resources
            .get(*key)
            .is_some_and(|resource| resource.class == ResourceClass::Luxury),
        (Resolution::PolicyTreaty, Target::Policy(key)) => rules.policies.contains_key(*key),
        (Resolution::PublicWorks, Target::Project(key)) => rules.projects.contains_key(*key),
        (Resolution::WorldReligion, Target::Religion(id)) => game.world.religions.contains(*id),
        (Resolution::GovernanceDoctrine, Target::Governor(_))
        | (Resolution::HeritageOrganization, Target::Work(_))
        | (Resolution::TreatyOrganization | Resolution::Sovereignty, Target::CityState(_))
        | (Resolution::DeforestationTreaty, Target::Feature(_)) => true,
        (Resolution::WorldIdeology, Target::Government(key)) => {
            rules.governments.contains_key(*key)
        }
        (Resolution::GlobalEnergyTreaty, Target::Building(key)) => {
            rules.buildings.contains_key(*key) && POWER_PLANTS.contains(key)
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
    use crate::research::membership::CivicId;
    use crate::{
        culture::{ArtKind, WorkKind},
        rng::Rng,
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
    fn ordinary_candidates_follow_stock_order_and_inclusive_era_ranges() {
        use Era::*;
        use Resolution::*;

        let (mut rules, mut game) = fixture();
        let stock_ranges = [
            (LuxuryPolicy, Ancient, Future),
            (TradePolicy, Ancient, Future),
            (WorldReligion, Ancient, Industrial),
            (MercenaryCompanies, Ancient, Future),
            (ArmsControl, Atomic, Future),
            (HeritageOrganization, Modern, Future),
            (WorldIdeology, Modern, Future),
            (UrbanDevelopment, Ancient, Modern),
            (BorderControl, Ancient, Modern),
            (PublicWorks, Atomic, Information),
            (Patronage, Ancient, Modern),
            (GlobalEnergyTreaty, Modern, Future),
            (Sovereignty, Ancient, Modern),
            (MigrationTreaty, Industrial, Future),
            (DeforestationTreaty, Atomic, Information),
            (PublicRelations, Ancient, Atomic),
            (EspionagePact, Industrial, Atomic),
            (MilitaryAdvisory, Ancient, Atomic),
        ];
        game.world.religions.insert(Religion::default());
        for era in [
            Ancient,
            Classical,
            Medieval,
            Renaissance,
            Industrial,
            Modern,
            Atomic,
            Information,
            Future,
        ] {
            game.world.era = era;
            let expected: Vec<_> = stock_ranges
                .into_iter()
                .filter_map(|(resolution, min, max)| {
                    (min <= era && era <= max).then_some(resolution)
                })
                .collect();
            assert_eq!(ordinary_candidates(&game, true), expected, "{era:?}");
        }

        game.world.era = Medieval;
        game.world.religions = Default::default();
        rules.districts.clear();
        assert!(targets(&rules, &game, UrbanDevelopment).is_empty());
        let candidates = ordinary_candidates(&game, false);
        assert!(candidates.contains(&UrbanDevelopment));
        assert!(!candidates.contains(&WorldReligion));
        assert!(!candidates.contains(&LuxuryPolicy));
    }

    #[test]
    fn small_ordinary_pools_keep_repeats_and_consume_singleton_draws() {
        use Resolution::*;

        let roster = [TradePolicy, MercenaryCompanies];
        for count in 0..=roster.len() {
            let mut rng = Rng::new(9);
            let mut expected_rng = rng.clone();
            let expected = match count {
                0 => vec![],
                1 => {
                    expected_rng.below(1);
                    vec![roster[0]]
                }
                2 => {
                    let first = expected_rng.below(2).unwrap() as usize;
                    expected_rng.below(1);
                    vec![roster[first], roster[1 - first]]
                }
                _ => unreachable!(),
            };
            assert_eq!(
                select_ordinary(&mut rng, roster[..count].to_vec(), &roster),
                expected
            );
            assert_eq!(rng, expected_rng);
        }
    }

    #[test]
    fn ordinary_selection_draws_three_and_skips_at_most_one_recent_repeat() {
        use Resolution::*;

        let candidates = vec![LuxuryPolicy, TradePolicy, WorldReligion, MercenaryCompanies];
        let (start, after) = (0..)
            .map(Rng::new)
            .find_map(|start| {
                let mut after = start.clone();
                let indices = [after.below(4), after.below(3), after.below(2)];
                (indices == [Some(1), Some(2), Some(0)]).then_some((start, after))
            })
            .unwrap();
        for (previous, expected) in [
            (vec![], [TradePolicy, MercenaryCompanies]),
            (
                vec![MercenaryCompanies, TradePolicy],
                [MercenaryCompanies, LuxuryPolicy],
            ),
            (vec![MercenaryCompanies], [TradePolicy, LuxuryPolicy]),
            (vec![LuxuryPolicy], [TradePolicy, MercenaryCompanies]),
            (vec![WorldReligion], [TradePolicy, MercenaryCompanies]),
        ] {
            let mut rng = start.clone();
            assert_eq!(
                select_ordinary(&mut rng, candidates.clone(), &previous),
                expected
            );
            assert_eq!(rng, after);
        }
    }

    #[test]
    fn diplomatic_victory_adds_one_draw_before_scored_competitions_when_enabled() {
        use Resolution::*;

        let (rules, mut game) = fixture();
        game.world.era = Era::Modern;
        for (_, player) in game.players.iter_mut() {
            player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        }
        let count = ordinary_candidates(&game, !map_luxury_targets(&rules, &game).is_empty()).len();
        let mut after_ordinary = game.rng.clone();
        for bound in (count - 2..=count).rev() {
            after_ordinary.gameplay.below(bound as u32);
        }
        let mut disabled = game.clone();
        disabled
            .world
            .victory_conditions
            .disable(VictoryKind::Diplomacy);
        let enabled_agenda = regular_agenda(&rules, &mut game);
        let disabled_agenda = regular_agenda(&rules, &mut disabled);

        assert_eq!(enabled_agenda[..2], disabled_agenda[..2]);
        assert_eq!(enabled_agenda[2].resolution, DiplomaticVictory);
        assert_eq!(
            enabled_agenda[3].resolution,
            ScoredCompetition(ScoredKind::WorldsFair)
        );
        assert_eq!(disabled_agenda[2..], enabled_agenda[3..]);

        // World's Fair is the sole existing competition candidate in this fixture.
        after_ordinary.gameplay.below(1);
        assert_eq!(disabled.rng, after_ordinary);
        after_ordinary.gameplay.below(1);
        assert_eq!(game.rng, after_ordinary);
    }

    #[test]
    fn stock_scored_draw_uses_definition_order_and_retains_pending_kinds_after_load() {
        use crate::civilization::{Ability, traits::Trait};
        use ScoredKind::*;

        let (mut rules, mut game) = fixture();
        let holder = majors(&game)[0];
        let mut prize_holder = rules.civilizations[CivilizationKind::Rome].clone();
        prize_holder
            .abilities
            .push(Ability::Rule(Trait::NobelPrize));
        rules
            .civilizations
            .insert(CivilizationKind::Canada, prize_holder);
        for (actor, player) in game.players.iter_mut() {
            player.civilization = Some(PlayerCivilization::Major(if actor == holder {
                CivilizationKind::Canada
            } else {
                CivilizationKind::Rome
            }));
            player.met.clear();
        }
        game.turn = 130;
        game.world.era = Era::Modern;
        game = (0..128)
            .find_map(|seed| {
                let mut replay = game.clone();
                replay.rng.gameplay = Rng::new(seed);
                let agenda = regular_agenda(&rules, &mut replay);
                (agenda.last().unwrap().resolution == Resolution::ScoredCompetition(NobelPhysics))
                    .then_some(replay)
            })
            .expect("Nobel Physics should appear in the Modern World Era");
        assert_eq!(game.systems.congress.scored_discussions.len(), 4);
        assert!(matches!(
            &game.systems.congress.scored_discussions[&WorldsFair],
            ScoredDiscussion::Pending { created: 130, members } if members == &majors(&game)
        ));
        crate::lifecycle::eliminate_player(&rules, &mut game, holder);
        game.world.era = Era::Future;
        game.turn += 30;
        let snapshot = serde_json::to_string(&game).unwrap();
        let game: Game = serde_json::from_str(&snapshot).unwrap();
        validate_state(&rules, &game).unwrap();

        let definition_order = [
            NobelLiterature,
            NobelPeace,
            NobelPhysics,
            ClimateAccords,
            WorldGames,
            InternationalSpaceStation,
            WorldsFair,
        ];
        let mut seen = BTreeSet::new();
        for seed in 0..128 {
            let mut replay = game.clone();
            replay.rng.gameplay = Rng::new(seed);
            let mut expected = replay.rng.clone();
            let has_luxuries = !map_luxury_targets(&rules, &replay).is_empty();
            let _ = select_ordinary(
                &mut expected.gameplay,
                ordinary_candidates(&replay, has_luxuries),
                &replay.systems.congress.previous_ordinary_resolutions,
            );
            expected.gameplay.below(1);
            let index = expected.gameplay.below(7).unwrap() as usize;
            let agenda = regular_agenda(&rules, &mut replay);
            assert_eq!(
                agenda.last().unwrap().resolution,
                Resolution::ScoredCompetition(definition_order[index])
            );
            assert_eq!(replay.rng, expected);
            seen.insert(index);
        }
        assert_eq!(seen.len(), definition_order.len());
    }

    #[test]
    fn ordinary_agenda_replays_with_the_immediately_preceding_agenda_after_load() {
        use Resolution::*;

        let (rules, mut game) = fixture();
        game.world.era = Era::Medieval;
        game.systems.congress.previous_ordinary_resolutions = vec![TradePolicy, MercenaryCompanies];
        let eligible = ordinary_candidates(&game, !map_luxury_targets(&rules, &game).is_empty());
        let seed = (0..)
            .find(|&seed| {
                select_ordinary(
                    &mut Rng::new(seed),
                    eligible.clone(),
                    &game.systems.congress.previous_ordinary_resolutions,
                ) != select_ordinary(&mut Rng::new(seed), eligible.clone(), &[])
            })
            .unwrap();
        game.rng.gameplay = Rng::new(seed);

        let mut snapshot = serde_json::to_value(&game).unwrap();
        let mut replay: Game = serde_json::from_value(snapshot.clone()).unwrap();
        snapshot["systems"]["congress"]
            .as_object_mut()
            .unwrap()
            .remove("previous_ordinary_resolutions");
        let mut older: Game = serde_json::from_value(snapshot).unwrap();
        assert!(
            older
                .systems
                .congress
                .previous_ordinary_resolutions
                .is_empty()
        );

        let agenda = regular_agenda(&rules, &mut game);
        assert_eq!(regular_agenda(&rules, &mut replay), agenda);
        assert_eq!(replay.rng, game.rng);
        assert_ne!(regular_agenda(&rules, &mut older), agenda);
        assert_eq!(
            game.systems.congress.previous_ordinary_resolutions,
            agenda.iter().map(|a| a.resolution).collect::<Vec<_>>()
        );
    }

    #[test]
    fn stock_targets_follow_native_core_order() {
        let (rules, mut game) = fixture();
        game.world.era = Era::Future;
        assert_eq!(
            serde_json::to_value(targets(&rules, &game, Resolution::MilitaryAdvisory)).unwrap(),
            serde_json::json!([
                {"UnitClass": "recon"}, {"UnitClass": "melee"}, {"UnitClass": "ranged"},
                {"UnitClass": "siege"}, {"UnitClass": "anti_cavalry"},
                {"UnitClass": "light_cavalry"}, {"UnitClass": "heavy_cavalry"}
            ])
        );
        assert_eq!(
            serde_json::to_value(targets(&rules, &game, Resolution::MercenaryCompanies)).unwrap(),
            serde_json::json!([
                {"Currency": "production"}, {"Currency": "gold"}, {"Currency": "faith"}
            ])
        );
        for (resolution, target, expected) in [
            (
                Resolution::UrbanDevelopment,
                (|key: String| Target::District(DistrictKind::from_key(&key).unwrap()))
                    as fn(String) -> Target,
                "city_center holy_site campus encampment harbor aerodrome commercial_hub \
                 entertainment_complex theater_square industrial_zone government_plaza water_park \
                 diplomatic_quarter preserve",
            ),
            (
                Resolution::GlobalEnergyTreaty,
                (|key: String| Target::Building(key.parse().unwrap())) as fn(String) -> Target,
                "nuclear_power_plant coal_power_plant oil_power_plant",
            ),
            (
                Resolution::WorldIdeology,
                (|key: String| Target::Government(key.parse().unwrap())) as fn(String) -> Target,
                "autocracy oligarchy classical_republic monarchy theocracy merchant_republic \
                 fascism communism democracy corporate_libertarianism digital_democracy synthetic_technocracy",
            ),
            (
                Resolution::PublicWorks,
                (|key: String| Target::Project(key.parse().unwrap())) as fn(String) -> Target,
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
        use crate::culture::Class;
        let person_targets = |classes: &[Class]| {
            classes
                .iter()
                .copied()
                .map(Target::GreatPersonClass)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            targets(&rules, &game, Resolution::Patronage),
            person_targets(&Class::ALL)
        );
        game.systems.culture.claimed.extend(
            crate::culture::roster()
                .iter()
                .filter(|person| person.class == crate::culture::Class::Prophet)
                .map(|person| person.id),
        );
        assert_eq!(
            targets(&rules, &game, Resolution::Patronage),
            person_targets(&[
                Class::General,
                Class::Admiral,
                Class::Engineer,
                Class::Merchant,
                Class::Scientist,
                Class::Writer,
                Class::Artist,
                Class::Musician,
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
        let campus = rules.districts.get_mut(DistrictKind::Campus).unwrap();
        campus.requirements.civic = Some(CivicId::NaturalHistory);
        let campus = Target::District(DistrictKind::Campus);
        let aerodrome = Target::District(DistrictKind::Aerodrome);
        let preserve = Target::District(DistrictKind::Preserve);
        game.world.era = Era::Classical;
        let early = targets(&rules, &game, Resolution::UrbanDevelopment);
        assert!(!early.contains(&campus));
        assert!(!early.contains(&aerodrome));
        assert!(early.contains(&preserve));
        game.world.era = Era::Modern;
        let late = targets(&rules, &game, Resolution::UrbanDevelopment);
        assert!(late.contains(&campus));
        assert!(late.contains(&aerodrome));
        rules.districts.remove(DistrictKind::Preserve);
        assert!(!targets(&rules, &game, Resolution::UrbanDevelopment).contains(&preserve));
    }

    #[test]
    fn luxury_policy_uses_map_presence_and_rebuilds_its_runtime_cache_after_load() {
        let (mut rules, mut game) = fixture();
        let authored = rules.resources[ResourceKind::Citrus].clone();
        rules.resources.insert(ResourceKind::Perfume, authored);
        rules.resources.insert(
            ResourceKind::Cosmetics,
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
            ResourceKind::Turtles,
            ResourceKind::Jeans,
            ResourceKind::Citrus,
            ResourceKind::Cocoa,
            ResourceKind::Citrus,
            ResourceKind::Perfume,
            ResourceKind::Cosmetics,
        ]) {
            plot.resource = Some(key);
        }
        let expected = [
            ResourceKind::Citrus,
            ResourceKind::Cocoa,
            ResourceKind::Turtles,
            ResourceKind::Perfume,
        ]
        .map(Target::Resource);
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
                serde_json::from_str(r#"{"UnitClass":"air_bomber"}"#).unwrap(),
            ),
            (
                Resolution::UrbanDevelopment,
                Target::District(DistrictKind::Aqueduct),
            ),
            (
                Resolution::WorldIdeology,
                Target::Government(GovernmentKind::Chiefdom),
            ),
            (
                Resolution::PublicWorks,
                Target::Project(ProjectKind::CampusResearchGrants),
            ),
            (
                Resolution::LuxuryPolicy,
                Target::Resource(ResourceKind::Jeans),
            ),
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

    #[test]
    fn military_advisory_rejects_nonmilitary_stored_targets() {
        let (rules, game) = fixture();
        for class in [
            UnitClass::Civilian,
            UnitClass::Religious,
            UnitClass::Support,
        ] {
            assert!(!stored_target_valid(
                &rules,
                &game,
                Resolution::MilitaryAdvisory,
                &Target::UnitClass(class),
            ));
        }
        assert!(serde_json::from_str::<Target>(r#"{"UnitClass":"unknown"}"#).is_err());
        assert!(serde_json::from_str::<Target>(r#"{"Currency":"science"}"#).is_err());
    }
}
