//! Gathering Storm-inspired space race and expedition settlement.
use crate::{
    ids::{CityId, PlayerId},
    model::{City, Game, Player, PlayerKind, Production, ProjectKind},
    research_boosts::{self, Event as BoostEvent, Historical},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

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
        matches!(self, Self::Expedition(e) if e.light_years >= destination.whole_light_years())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expedition {
    pub light_years: u32,
    /// Lifetime Lagrange Laser Station completions.
    pub lagrange_stations: u32,
}

/// How to read the city's completed space projects for a launched expedition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpeditionProjectSources {
    #[default]
    Legacy,
    CityProjects,
    CityProjectsWithLegacySpeed {
        lagrange_stations: u32,
    },
}

impl ExpeditionProjectSources {
    pub(crate) fn is_legacy(&self) -> bool {
        *self == Self::Legacy
    }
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

    pub const fn kind(self) -> ProjectKind {
        match self {
            Self::EarthSatellite => ProjectKind::LaunchEarthSatellite,
            Self::MoonLanding => ProjectKind::LaunchMoonLanding,
            Self::MarsColony => ProjectKind::LaunchMarsColony,
            Self::ExoplanetExpedition => ProjectKind::LaunchExoplanetExpedition,
            Self::TerrestrialLaser => ProjectKind::TerrestrialLaserStation,
            Self::LagrangeLaser => ProjectKind::LagrangeLaserStation,
        }
    }

    pub fn from_kind(kind: ProjectKind) -> Option<Self> {
        Some(match kind {
            ProjectKind::LaunchEarthSatellite => Self::EarthSatellite,
            ProjectKind::LaunchMoonLanding => Self::MoonLanding,
            ProjectKind::LaunchMarsColony => Self::MarsColony,
            ProjectKind::LaunchExoplanetExpedition => Self::ExoplanetExpedition,
            ProjectKind::TerrestrialLaserStation => Self::TerrestrialLaser,
            ProjectKind::LagrangeLaserStation => Self::LagrangeLaser,
            _ => return None,
        })
    }

    /// Whether the stock space race phase allows this project.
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
    }

    /// Whether the phase allows this project in a ruleset that stops at arrival.
    pub fn allows_at(self, player: &Player, destination: ExpeditionDestination) -> bool {
        self.allows(player) && !player.space_race.has_arrived_at(destination)
    }

    pub(crate) fn allows_in_ruleset(
        self,
        _rules: &Ruleset,
        player: &Player,
        _destination: ExpeditionDestination,
    ) -> bool {
        self.allows(player)
    }
}

pub(crate) fn terrestrial_power_demand(city: &City) -> u32 {
    city_projects(city, SpaceProject::TerrestrialLaser).saturating_mul(TERRESTRIAL_POWER)
}

fn city_projects(city: &City, project: SpaceProject) -> u32 {
    city.completed_projects
        .get(&project.kind())
        .copied()
        .unwrap_or_default()
}

/// Speed from installed city project effects and the current paid Power.
pub fn expedition_speed(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<u32> {
    let player = game.players.get(actor)?;
    let SpaceRacePhase::Expedition(expedition) = player.space_race else {
        return None;
    };

    let sources = { player.expedition_project_sources };
    let legacy_speed = match sources {
        ExpeditionProjectSources::Legacy => 1u32.saturating_add(expedition.lagrange_stations),
        ExpeditionProjectSources::CityProjects => 0,
        ExpeditionProjectSources::CityProjectsWithLegacySpeed { lagrange_stations } => {
            1u32.saturating_add(lagrange_stations)
        }
    };
    let mut speed =
        legacy_speed.saturating_add(crate::congress::expedition_speed_bonus(game, actor));
    let power = crate::environment::actor_power_lookup(rules, game, actor);
    for &id in &player.cities {
        let Some(city) = game.cities.get(id).filter(|city| city.owner == actor) else {
            continue;
        };
        if !sources.is_legacy() {
            speed = speed
                .saturating_add(city_projects(city, SpaceProject::ExoplanetExpedition))
                .saturating_add(city_projects(city, SpaceProject::LagrangeLaser));
        }
        let stations = city_projects(city, SpaceProject::TerrestrialLaser);
        if stations > 0
            && city
                .power
                .terrestrial_lasers_powered
                .unwrap_or_else(|| power(id).is_powered())
        {
            speed = speed.saturating_add(stations);
        }
    }
    Some(speed)
}

/// Advance from the speed sampled before the owner's city turns.
pub(crate) fn settle_expedition(
    _rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    speed: Option<u32>,
) {
    let Some(speed) = speed else {
        return;
    };
    let threshold = expedition_destination(game).whole_light_years();
    let Some(player) = game.players.get_mut(actor) else {
        return;
    };
    let SpaceRacePhase::Expedition(expedition) = &mut player.space_race else {
        return;
    };
    let before = expedition.light_years;
    expedition.light_years = before.saturating_add(speed);
    if before < threshold && expedition.light_years >= threshold {
        crate::systems::retest_science_after_arrival(game, actor);
    }
}

fn track_city_projects(game: &mut Game, actor: PlayerId, city: CityId, project: SpaceProject) {
    let player = game.players.get_mut(actor).unwrap();
    if !player.expedition_project_sources.is_legacy() {
        return;
    }
    player.expedition_project_sources = if project == SpaceProject::ExoplanetExpedition {
        ExpeditionProjectSources::CityProjects
    } else {
        let SpaceRacePhase::Expedition(expedition) = player.space_race else {
            unreachable!("validated expedition prerequisite")
        };
        ExpeditionProjectSources::CityProjectsWithLegacySpeed {
            lagrange_stations: expedition.lagrange_stations,
        }
    };
    // Older city records can follow a transferred city. Keep the old player
    // credit and start tracking city sources with this verified completion.
    for &id in &player.cities {
        let completed = &mut game.cities.get_mut(id).unwrap().completed_projects;
        for source in [
            SpaceProject::ExoplanetExpedition,
            SpaceProject::LagrangeLaser,
        ] {
            if id == city && source == project {
                *completed
                    .get_mut(&source.kind())
                    .expect("city completed project") = 1;
            } else {
                completed.remove(&source.kind());
            }
        }
    }
}

pub(crate) fn clear_captured_project_effects(_rules: &Ruleset, city: &mut City) {
    let completed = &mut city.completed_projects;
    completed.remove(&SpaceProject::TerrestrialLaser.kind());
    {
        completed.remove(&SpaceProject::ExoplanetExpedition.kind());
        completed.remove(&SpaceProject::LagrangeLaser.kind());
    }
}

pub(crate) fn complete_project(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    project: SpaceProject,
) {
    use SpaceRacePhase as Phase;
    let player = game.players.get(actor).expect("known project owner");
    debug_assert!(project.allows_in_ruleset(rules, player, expedition_destination(game)));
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
    if matches!(
        project,
        SpaceProject::ExoplanetExpedition | SpaceProject::LagrangeLaser
    ) {
        track_city_projects(game, actor, city, project);
    }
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
        let item = Production::Project(project.kind());
        let cities = game.players.get(actor).unwrap().cities.clone();
        for id in cities {
            if game.cities.get(id).unwrap().production.as_ref() == Some(&item) {
                crate::production::retire_active(rules, game, id);
            }
            game.cities
                .get_mut(id)
                .unwrap()
                .production_bank
                .remove(&item);
        }
    }
}

pub(crate) fn validate_player(
    _rules: &Ruleset,
    player: &Player,
    _destination: ExpeditionDestination,
) -> Result<(), String> {
    if player.kind != PlayerKind::Major && player.space_race != SpaceRacePhase::BeforeLaunch {
        return Err("non-major player has a space race phase".into());
    }
    Ok(())
}
