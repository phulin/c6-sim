//! Gathering Storm-inspired space race and expedition settlement.
use crate::{
    ids::{CityId, PlayerId},
    model::{Game, Player, PlayerKind, Production},
    research_boosts::{self, Event as BoostEvent, Historical},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

pub const SPACEPORT: &str = "spaceport";
pub const EXPEDITION_DESTINATION: u32 = 50;
const TERRESTRIAL_POWER: u32 = 5;
const MOON_CULTURE_MULTIPLIER: i32 = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpaceRacePhase {
    #[default]
    BeforeLaunch,
    EarthSatellite,
    MoonLanding,
    MarsColony,
    Expedition(Expedition),
}

impl SpaceRacePhase {
    pub fn has_arrived(self) -> bool {
        matches!(self, Self::Expedition(e) if e.light_years == EXPEDITION_DESTINATION)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expedition {
    pub light_years: u32,
    pub lagrange_stations: u32,
}

/// The stable stock project identities whose effects belong to the space race.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpaceProject {
    EarthSatellite,
    MoonLanding,
    MarsColony,
    ExoplanetExpedition,
    TerrestrialLaser,
    LagrangeLaser,
}

impl SpaceProject {
    pub const ALL: [Self; 6] = [
        Self::EarthSatellite,
        Self::MoonLanding,
        Self::MarsColony,
        Self::ExoplanetExpedition,
        Self::TerrestrialLaser,
        Self::LagrangeLaser,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::EarthSatellite => "launch_earth_satellite",
            Self::MoonLanding => "launch_moon_landing",
            Self::MarsColony => "launch_mars_colony",
            Self::ExoplanetExpedition => "launch_exoplanet_expedition",
            Self::TerrestrialLaser => "terrestrial_laser_station",
            Self::LagrangeLaser => "lagrange_laser_station",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|project| project.key() == key)
    }

    pub fn allows(self, player: &Player) -> bool {
        use SpaceRacePhase as Phase;
        player.alive
            && player.kind == PlayerKind::Major
            && matches!(
                (self, player.space_race),
                (Self::EarthSatellite, Phase::BeforeLaunch)
                    | (Self::MoonLanding, Phase::EarthSatellite)
                    | (Self::MarsColony, Phase::MoonLanding)
                    | (Self::ExoplanetExpedition, Phase::MarsColony)
                    | (
                        Self::TerrestrialLaser | Self::LagrangeLaser,
                        Phase::Expedition(_)
                    )
            )
            && !player.space_race.has_arrived()
    }
}

pub(crate) fn terrestrial_power_demand(game: &Game, city: CityId) -> u32 {
    terrestrial_stations(game, city).saturating_mul(TERRESTRIAL_POWER)
}

fn terrestrial_stations(game: &Game, city: CityId) -> u32 {
    let Some(city) = game.cities.get(city) else {
        return 0;
    };
    let completed = city
        .completed_projects
        .get(SpaceProject::TerrestrialLaser.key())
        .copied()
        .unwrap_or_default();
    if completed > 0
        && city.districts.iter().any(|&id| {
            game.districts
                .get(id)
                .is_some_and(|d| d.kind == SPACEPORT && crate::production::district_operational(d))
        })
    {
        completed
    } else {
        0
    }
}

/// Speed at the current paid power state. Recomputed after power settlement.
pub fn expedition_speed(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<u32> {
    let power = crate::environment::actor_power_lookup(rules, game, actor);
    expedition_speed_with_power(game, actor, |city| power(city).is_powered())
}

pub(crate) fn expedition_speed_with_power(
    game: &Game,
    actor: PlayerId,
    is_powered: impl Fn(CityId) -> bool,
) -> Option<u32> {
    let player = game.players.get(actor)?;
    let SpaceRacePhase::Expedition(expedition) = player.space_race else {
        return None;
    };
    let mut speed = 1u32
        .saturating_add(expedition.lagrange_stations)
        .saturating_add(crate::congress::expedition_speed_bonus(game, actor));
    for &city in &player.cities {
        let stations = terrestrial_stations(game, city);
        if stations > 0 && is_powered(city) {
            speed = speed.saturating_add(stations);
        }
    }
    Some(speed)
}

/// Use the pre-production power settlement so a new launch starts at zero.
pub(crate) fn settle_expedition(game: &mut Game, actor: PlayerId, speed: Option<u32>) {
    let Some(speed) = speed else {
        return;
    };
    if let SpaceRacePhase::Expedition(expedition) = &mut game
        .players
        .get_mut(actor)
        .expect("known expedition owner")
        .space_race
    {
        expedition.light_years = expedition
            .light_years
            .saturating_add(speed)
            .min(EXPEDITION_DESTINATION);
    }
}

pub(crate) fn complete_project(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    project: SpaceProject,
) {
    use SpaceRacePhase as Phase;
    let player = game.players.get(actor).expect("known project owner");
    debug_assert!(project.allows(player));
    let (phase, history) = match project {
        SpaceProject::EarthSatellite => {
            (Phase::EarthSatellite, Some(Historical::SatelliteLaunched))
        }
        SpaceProject::MoonLanding => (Phase::MoonLanding, Some(Historical::MoonLanding)),
        SpaceProject::MarsColony => (Phase::MarsColony, Some(Historical::MarsColony)),
        SpaceProject::ExoplanetExpedition => (Phase::Expedition(Expedition::default()), None),
        SpaceProject::LagrangeLaser => {
            let Phase::Expedition(mut expedition) = player.space_race else {
                unreachable!("validated expedition prerequisite")
            };
            expedition.lagrange_stations = expedition.lagrange_stations.saturating_add(1);
            (Phase::Expedition(expedition), None)
        }
        // The city's canonical completed-project count supplies this effect.
        SpaceProject::TerrestrialLaser => return,
    };
    game.players.get_mut(actor).unwrap().space_race = phase;
    if let Some(history) = history {
        research_boosts::record(game, actor, BoostEvent::Occurred(history));
    }
    match project {
        SpaceProject::EarthSatellite => crate::visibility::reveal_explored_map(game, actor),
        SpaceProject::MoonLanding => {
            let culture = game
                .players
                .get(actor)
                .unwrap()
                .cities
                .iter()
                .map(|&city| crate::query::city_yields(rules, game, city).science)
                .fold(0i32, i32::saturating_add)
                .saturating_mul(MOON_CULTURE_MULTIPLIER);
            crate::research::credit_yields(rules, game, actor, 0, culture);
        }
        _ => {}
    }
    if project != SpaceProject::LagrangeLaser {
        let item = Production::Project(project.key().into());
        for &id in &game.players.get(actor).unwrap().cities {
            let city = game.cities.get_mut(id).unwrap();
            if city.production.as_ref() == Some(&item) {
                city.production = None;
            }
            city.production_bank.remove(&item);
        }
    }
}

pub(crate) fn validate_player(player: &Player) -> Result<(), String> {
    if player.kind != PlayerKind::Major && player.space_race != SpaceRacePhase::BeforeLaunch {
        return Err("non-major player has a space race phase".into());
    }
    if let SpaceRacePhase::Expedition(expedition) = player.space_race
        && expedition.light_years > EXPEDITION_DESTINATION
    {
        return Err("expedition distance exceeds its destination".into());
    }
    Ok(())
}
