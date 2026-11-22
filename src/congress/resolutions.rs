//! Typed ordinary proposal/target construction; only world-rule agenda selection uses RNG.
use super::*;

const MILITARY_CLASSES: [&str; 14] = [
    "melee",
    "ranged",
    "anti_cavalry",
    "light_cavalry",
    "heavy_cavalry",
    "siege",
    "recon",
    "naval_melee",
    "naval_ranged",
    "naval_raider",
    "naval_carrier",
    "giant_death_robot",
    "air_fighter",
    "air_bomber",
];
const MERCENARY_CURRENCIES: [&str; 3] = ["production", "gold", "faith"];
const POWER_PLANTS: [&str; 3] = ["coal_power_plant", "oil_power_plant", "nuclear_power_plant"];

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
        Resolution::UrbanDevelopment => rules
            .districts
            .keys()
            .cloned()
            .map(Target::District)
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
        Resolution::LuxuryPolicy => rules
            .resources
            .iter()
            .filter(|(_, resource)| resource.class == crate::rules::ResourceClass::Luxury)
            .map(|(key, _)| Target::Resource(key.clone()))
            .collect(),
        Resolution::PolicyTreaty => rules.policies.keys().cloned().map(Target::Policy).collect(),
        Resolution::PublicWorks => rules
            .projects
            .keys()
            .cloned()
            .map(Target::Project)
            .collect(),
        Resolution::WorldReligion => game.world.religions.ids().map(Target::Religion).collect(),
        Resolution::GovernanceDoctrine => crate::diplomacy::GovernorKind::ALL
            .into_iter()
            .filter(|kind| governor_eligible(game, *kind))
            .map(Target::Governor)
            .collect(),
        Resolution::HeritageOrganization => [
            WorkType::Writing,
            WorkType::Art,
            WorkType::Music,
            WorkType::Artifact,
            WorkType::Relic,
        ]
        .into_iter()
        .map(Target::Work)
        .collect(),
        Resolution::WorldIdeology => rules
            .governments
            .keys()
            .cloned()
            .map(Target::Government)
            .collect(),
        Resolution::TreatyOrganization | Resolution::Sovereignty => living_city_state_types(game)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(Target::CityState)
            .collect(),
        Resolution::GlobalEnergyTreaty => POWER_PLANTS
            .into_iter()
            .filter(|key| rules.buildings.contains_key(*key))
            .map(|key| Target::Building(key.into()))
            .collect(),
        Resolution::DeforestationTreaty => ClearableFeature::ALL
            .into_iter()
            .map(Target::Feature)
            .collect(),
        Resolution::EspionagePact => crate::espionage::MISSIONS
            .iter()
            .filter(|definition| definition.base_success < 100)
            .map(|definition| Target::Mission(definition.mission))
            .collect(),
        Resolution::ScoredCompetition(kind) => vec![Target::Competition(kind)],
    }
}
pub(super) fn regular_agenda(rules: &Ruleset, game: &mut Game) -> Vec<Agenda> {
    let era = game.world.era;
    let mut roster: Vec<_> = ROSTER
        .iter()
        .copied()
        .filter(|resolution| {
            resolution.supported()
                && resolution.available_in(era)
                && !targets(rules, game, *resolution).is_empty()
        })
        .collect();
    let mut agenda = vec![];
    for _ in 0..2.min(roster.len()) {
        let n = game.rng.gameplay.below(roster.len() as u32).unwrap() as usize;
        agenda.push(Agenda {
            resolution: roster.remove(n),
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

pub(super) fn live_target_valid(
    rules: &Ruleset,
    game: &Game,
    resolution: Resolution,
    target: &Target,
) -> bool {
    stored_target_valid(rules, game, resolution, target)
        && match target {
            Target::Player(id) => game.players.get(*id).is_some_and(is_living_major),
            Target::GreatPersonClass(key) => crate::culture::Class::ALL
                .into_iter()
                .find(|class| class.key() == key)
                .is_some_and(|class| crate::culture::candidate(game, class).is_some()),
            Target::Governor(kind) => governor_eligible(game, *kind),
            Target::CityState(category) => {
                living_city_state_types(game).any(|kind| kind == *category)
            }
            _ => true,
        }
}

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
            .is_some_and(|resource| resource.class == crate::rules::ResourceClass::Luxury),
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
