//! Game Difficulty configuration. See `docs/getting-started.md#game-difficulty`.
use crate::model::UnitKind;
use super::{GameConfig, StartEra};
use crate::model::DistrictKind;
use crate::{
    civilization::{self, ContentKind},
    ids::{CityId, PlayerId},
    model::{Era, Game, PlayerKind},
    research::{ResearchKey, ResearchKind},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GameDifficulty {
    Settler,
    Chieftain,
    Warlord,
    Prince,
    King,
    Emperor,
    Immortal,
    Deity,
}

impl FromStr for GameDifficulty {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "settler" => Ok(Self::Settler),
            "chieftain" => Ok(Self::Chieftain),
            "warlord" => Ok(Self::Warlord),
            "prince" => Ok(Self::Prince),
            "king" => Ok(Self::King),
            "emperor" => Ok(Self::Emperor),
            "immortal" => Ok(Self::Immortal),
            "deity" => Ok(Self::Deity),
            _ => Err(format!("unknown Game Difficulty {value:?}")),
        }
    }
}

/// One major seat receives the human-side rules. Other major seats receive opponent rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DifficultySettings {
    pub level: GameDifficulty,
    pub human_player: PlayerId,
}

/// A King district grant stays pending until a Builder can deploy in an owned city.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuilderGrant {
    Pending(CityId),
    Granted,
}

impl GameDifficulty {
    pub(crate) fn diplomacy_index(self) -> i8 {
        match self {
            Self::Settler => 0,
            Self::Chieftain => 1,
            Self::Warlord => 2,
            Self::Prince => 3,
            Self::King => 4,
            Self::Emperor => 5,
            Self::Immortal => 6,
            Self::Deity => 7,
        }
    }

    /// Number of opponent bonus steps, starting with one at Prince.
    fn opponent_steps(self) -> i32 {
        match self {
            Self::Settler | Self::Chieftain | Self::Warlord => 0,
            Self::Prince => 1,
            Self::King => 2,
            Self::Emperor => 3,
            Self::Immortal => 4,
            Self::Deity => 5,
        }
    }

    fn human_combat_bonus(self) -> i32 {
        match self {
            Self::Settler => 3,
            Self::Chieftain => 2,
            Self::Warlord => 1,
            _ => 0,
        }
    }

    pub(super) fn additional_ancient_roster(self) -> Option<&'static [(UnitKind, u32)]> {
        match self {
            Self::King => Some(&[(UnitKind::Settler, 1), (UnitKind::Warrior, 2)]),
            Self::Emperor => Some(&[
                (UnitKind::Settler, 2),
                (UnitKind::Warrior, 3),
                (UnitKind::Builder, 1),
            ]),
            Self::Immortal => Some(&[
                (UnitKind::Settler, 2),
                (UnitKind::Warrior, 4),
                (UnitKind::Builder, 2),
            ]),
            Self::Deity => Some(&[
                (UnitKind::Settler, 3),
                (UnitKind::Warrior, 5),
                (UnitKind::Builder, 2),
            ]),
            _ => None,
        }
    }

    pub(crate) fn city_state_walls(self) -> bool {
        matches!(self, Self::Immortal | Self::Deity)
    }
}

pub(super) struct CityStateRoster {
    pub units: Vec<(UnitKind, u32)>,
    pub founding_trader: bool,
}

pub(super) fn city_state_roster(
    start: StartEra,
    difficulty: Option<DifficultySettings>,
) -> CityStateRoster {
    use StartEra::*;
    let (units, extra_unit, founding_trader): (&[(UnitKind, u32)], UnitKind, bool) = match start {
        Ancient => (&[(UnitKind::Warrior, 2)], UnitKind::Warrior, false),
        Classical => (
            &[(UnitKind::Warrior, 1), (UnitKind::Spearman, 1)],
            UnitKind::Warrior,
            false,
        ),
        Medieval => (
            &[
                (UnitKind::Builder, 1),
                (UnitKind::Spearman, 1),
                (UnitKind::Archer, 1),
            ],
            UnitKind::Swordsman,
            false,
        ),
        Renaissance => (
            &[
                (UnitKind::Builder, 1),
                (UnitKind::Pikeman, 1),
                (UnitKind::Crossbowman, 1),
            ],
            UnitKind::Swordsman,
            false,
        ),
        Industrial => (
            &[
                (UnitKind::Builder, 1),
                (UnitKind::PikeAndShot, 1),
                (UnitKind::Crossbowman, 1),
            ],
            UnitKind::Musketman,
            true,
        ),
        Modern => (
            &[
                (UnitKind::Builder, 1),
                (UnitKind::PikeAndShot, 1),
                (UnitKind::FieldCannon, 1),
            ],
            UnitKind::Musketman,
            true,
        ),
        Atomic => (
            &[
                (UnitKind::Builder, 1),
                (UnitKind::Infantry, 1),
                (UnitKind::FieldCannon, 1),
            ],
            UnitKind::Infantry,
            true,
        ),
        Information => (
            &[
                (UnitKind::Builder, 1),
                (UnitKind::Infantry, 1),
                (UnitKind::MachineGun, 1),
            ],
            UnitKind::Infantry,
            true,
        ),
    };
    let extra = match difficulty.map(|settings| settings.level) {
        Some(GameDifficulty::Emperor) => 1,
        Some(GameDifficulty::Immortal) => 2,
        Some(GameDifficulty::Deity) => 3,
        _ => 0,
    };
    let mut units = units.to_vec();
    if extra > 0 {
        if let Some((_, count)) = units.iter_mut().find(|(unit, _)| *unit == extra_unit) {
            *count += extra;
        } else {
            units.push((extra_unit, extra));
        }
    }
    CityStateRoster {
        units,
        founding_trader,
    }
}

pub(super) fn resolve(config: &GameConfig) -> Result<Option<DifficultySettings>, String> {
    let Some(level) = config.difficulty else {
        if config.difficulty_human.is_some() {
            return Err("a Game Difficulty human seat requires a difficulty level".into());
        }
        return Ok(None);
    };
    let human_player = config.difficulty_human.unwrap_or(PlayerId(0));
    if human_player.0 >= config.major_players {
        return Err("the Game Difficulty human seat must be a major player ID".into());
    }
    Ok(Some(DifficultySettings {
        level,
        human_player,
    }))
}

pub(super) fn validate_catalog(
    rules: &Ruleset,
    config: &GameConfig,
    settings: Option<DifficultySettings>,
) -> Result<(), String> {
    let Some(settings) = settings else {
        return Ok(());
    };
    if config.city_states > 0
        && settings.level.city_state_walls()
        && !rules
            .buildings
            .get(crate::model::BuildingKind::AncientWalls)
            .is_some_and(|walls| walls.district == DistrictKind::CityCenter)
    {
        return Err("this Game Difficulty requires Ancient Walls for City-States".into());
    }
    Ok(())
}

fn major_level(game: &Game, actor: PlayerId) -> Option<DifficultySettings> {
    game.world.difficulty.filter(|_| {
        game.players
            .get(actor)
            .is_some_and(|p| p.kind == PlayerKind::Major)
    })
}

pub(crate) fn opponent_level(game: &Game, actor: PlayerId) -> Option<GameDifficulty> {
    major_level(game, actor)
        .filter(|settings| settings.human_player != actor)
        .map(|settings| settings.level)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Modifiers {
    pub combat: i32,
    pub experience: i32,
    pub production_gold: i32,
    pub science_culture_faith: i32,
}

pub(crate) fn modifiers(game: &Game, actor: PlayerId) -> Modifiers {
    let Some(settings) = major_level(game, actor) else {
        return Modifiers::default();
    };
    if settings.human_player == actor {
        let combat = settings.level.human_combat_bonus();
        Modifiers {
            combat,
            experience: 15 * combat,
            ..Modifiers::default()
        }
    } else {
        let steps = settings.level.opponent_steps();
        Modifiers {
            combat: steps - 1,
            experience: 10 * steps,
            production_gold: 20 * steps,
            science_culture_faith: 8 * steps,
        }
    }
}

pub(crate) fn camp_gold(game: &Game, actor: PlayerId) -> i32 {
    let gold = match major_level(game, actor)
        .filter(|settings| settings.human_player == actor)
        .map(|settings| settings.level)
    {
        Some(GameDifficulty::Settler) => 65,
        Some(GameDifficulty::Chieftain) => 60,
        Some(GameDifficulty::Warlord) => 55,
        Some(GameDifficulty::King) => 45,
        Some(GameDifficulty::Emperor) => 40,
        Some(GameDifficulty::Immortal) => 35,
        Some(GameDifficulty::Deity) => 30,
        Some(GameDifficulty::Prince) | None => 50,
    };
    gold * crate::environment::speed_percent(game) as i32
}

pub(super) fn grant_opening_boosts(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    level: GameDifficulty,
) -> Result<(), String> {
    let count = level.opponent_steps() as usize;
    if count == 0 {
        return Ok(());
    }
    let player = game.players.get(actor).unwrap();
    let candidates = |kind: ResearchKind, tree: &std::collections::BTreeMap<_, _>| {
        tree.iter()
            .filter_map(
                move |(key, def): (&ResearchKey, &crate::rules::ResearchDef)| {
                    (def.era == Era::Ancient
                        && kind.can_receive_boost(player, key)
                        && !matches!(
                            crate::research_boosts::catalog::condition(key, kind.is_civic()),
                            crate::research_boosts::Condition::Unavailable(_)
                        ))
                    .then_some((kind, *key))
                },
            )
            .collect::<Vec<_>>()
    };
    let techs = candidates(ResearchKind::Technology, &rules.technologies);
    let civics = candidates(ResearchKind::Civic, &rules.civics);
    let mut techs = techs.into_iter();
    let mut civics = civics.into_iter();
    for i in 0..count {
        let next = if i % 2 == 0 {
            techs.next().or_else(|| civics.next())
        } else {
            civics.next().or_else(|| techs.next())
        };
        let Some((kind, key)) = next else { break };
        super::start_era::prepare_boost(rules, game, actor, &key, kind)?;
    }
    Ok(())
}

pub(crate) fn district_completed(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    events: &mut Vec<String>,
) {
    if opponent_level(game, actor) != Some(GameDifficulty::King) {
        return;
    }
    game.world
        .king_builder_grants
        .entry(actor)
        .or_insert(BuilderGrant::Pending(city));
    deploy_pending_builder(rules, game, actor, events);
}

pub(crate) fn deploy_pending_builder(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
    let Some(&BuilderGrant::Pending(source)) = game.world.king_builder_grants.get(&actor) else {
        return;
    };
    let player = game.players.get(actor).unwrap();
    let key = civilization::replacement_for(rules, player, ContentKind::Unit, UnitKind::Builder);
    let deployment = std::iter::once(source)
        .chain(player.cities.iter().copied().filter(|&city| city != source))
        .filter(|&city| game.cities.get(city).is_some_and(|c| c.owner == actor))
        .find_map(|city| {
            crate::query::deployment_plot(rules, game, city, key).map(|plot| (city, plot))
        });
    if let Some((city, plot)) = deployment {
        crate::engine::create_unit_in_city(rules, game, actor, key, plot, city);
        game.world
            .king_builder_grants
            .insert(actor, BuilderGrant::Granted);
        events.push(format!(
            "Game Difficulty granted a Builder in City {}",
            city.0
        ));
    }
}
