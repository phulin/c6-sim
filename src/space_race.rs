//! Gathering Storm-inspired space race and expedition settlement.
use crate::{
    ids::{CityId, PlayerId},
    model::{Game, Player, PlayerKind, Production},
    research_boosts::{self, Event as BoostEvent, Historical},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

pub const SPACEPORT: &str = "spaceport";
/// The Exoplanet Expedition destination in light-years at Standard Game Speed.
pub const EXPEDITION_DESTINATION: u32 = 50;
const TERRESTRIAL_POWER: u32 = 5;
const MOON_CULTURE_MULTIPLIER: i32 = 10;

/// A destination quoted in hundredths of a light-year.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExpeditionDestination(u32);

impl ExpeditionDestination {
    pub const STANDARD: Self = Self(EXPEDITION_DESTINATION * 100);

    pub const fn hundredths(self) -> u32 {
        self.0
    }

    /// The first whole-light-year distance that reaches this destination.
    pub const fn whole_light_years(self) -> u32 {
        self.0.div_ceil(100)
    }
}

/// The destination based on the Game Speed saved in the match.
pub fn expedition_destination(game: &Game) -> ExpeditionDestination {
    ExpeditionDestination(
        EXPEDITION_DESTINATION.saturating_mul(crate::environment::speed_percent(game)),
    )
}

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
    /// Whether the expedition has arrived at the Standard Game Speed destination.
    pub fn has_arrived(self) -> bool {
        self.has_arrived_at(ExpeditionDestination::STANDARD)
    }

    pub fn has_arrived_at(self, destination: ExpeditionDestination) -> bool {
        matches!(self, Self::Expedition(e) if e.light_years == destination.whole_light_years())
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

    /// Whether the phase allows this project at Standard Game Speed.
    pub fn allows(self, player: &Player) -> bool {
        self.allows_at(player, ExpeditionDestination::STANDARD)
    }

    pub fn allows_at(self, player: &Player, destination: ExpeditionDestination) -> bool {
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
            && !player.space_race.has_arrived_at(destination)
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
    let destination = expedition_destination(game).whole_light_years();
    if let SpaceRacePhase::Expedition(expedition) = &mut game
        .players
        .get_mut(actor)
        .expect("known expedition owner")
        .space_race
    {
        expedition.light_years = expedition
            .light_years
            .saturating_add(speed)
            .min(destination);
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
    debug_assert!(project.allows_at(player, expedition_destination(game)));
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
        SpaceProject::EarthSatellite => {
            crate::visibility::reveal_explored_map(game, actor);
            crate::geography::discover_satellite_wonders(rules, game, actor);
        }
        SpaceProject::MoonLanding => {
            let culture = crate::query::player_recurring_science(rules, game, actor)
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

pub(crate) fn validate_player(
    player: &Player,
    destination: ExpeditionDestination,
) -> Result<(), String> {
    if player.kind != PlayerKind::Major && player.space_race != SpaceRacePhase::BeforeLaunch {
        return Err("non-major player has a space race phase".into());
    }
    if let SpaceRacePhase::Expedition(expedition) = player.space_race
        && expedition.light_years > destination.whole_light_years()
    {
        return Err("expedition distance exceeds its destination".into());
    }
    Ok(())
}
