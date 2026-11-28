//! Replay checked player commands from an aligned c6-sim Gathering Storm snapshot.
//!
//! `cargo run --release --example replay_checkpoints -- start.json trace.json`
//!
//! Supply a complete c6-sim snapshot for the controlled starting state. Duel
//! Pangaea and Standard-size Continents use the same input format. Match the
//! board, seats, game state and relevant RNG state before replay, and translate
//! plot, player, city and unit IDs to simulator IDs. Supply commands for each
//! controlled activation and expected values measured in the stock trace. To
//! export a generated opening, run the c6-sim binary with matching setup
//! options and `--action-budget 0 --save start.json`.
//!
//! The trace is a JSON array, ordered by command. Each step has an explicit
//! actor, the serialized c6-sim Command, and at least one post-command check.
//! For example, when Settler 0 will found the first city for player 0:
//!
//! ```json
//! [{
//!   "actor": 0,
//!   "command": {"FoundCity": {"settler": 0, "name": "Capital"}},
//!   "checks": [
//!     {"field": {"subject": "city", "id": 0, "property": "population"}, "expected": 1},
//!     {"field": {"subject": "unit", "id": 0, "property": "exists"}, "expected": false}
//!   ]
//! }]
//! ```
//!
//! The field enums below list the supported observations. The property
//! `{"research_hundredths": "pottery"}` measures invested Science for Pottery.
//! Fixed-point field suffixes specify the multiplier (100, 256, or 4).
//! HP and population use whole points. Technology and Civic selections use
//! ruleset keys. Production measures the work invested in the current order.
//! Use `null` for an unset optional value and the `exists`
//! property for a missing city or unit.
//!
//! The first rejected command or mismatched check exits with an error and
//! identifies the command index (one-based), pre-command turn, actor and field.
//! Checks observe the state after the command and any automatic activation.

use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use c6_sim::{
    Command, Simulator,
    content::stock_ruleset,
    engine::Report,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::Phase,
    query,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::{env, fs, path::Path, process::ExitCode, sync::Arc};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    actor: PlayerId,
    command: Command,
    checks: Vec<Check>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    field: Field,
    #[serde(deserialize_with = "scalar")]
    expected: Value,
}

fn scalar<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Value, D::Error> {
    let value = Value::deserialize(deserializer)?;
    match value {
        Value::Null | Value::Bool(_) | Value::String(_) => Ok(value),
        Value::Number(ref number) if number.is_i64() || number.is_u64() => Ok(value),
        _ => Err(serde::de::Error::custom(
            "expected a JSON integer, boolean, string or null",
        )),
    }
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "subject", rename_all = "snake_case", deny_unknown_fields)]
enum Field {
    Game {
        property: GameProperty,
    },
    Player {
        id: PlayerId,
        property: PlayerProperty,
    },
    City {
        id: CityId,
        property: CityProperty,
    },
    Unit {
        id: UnitId,
        property: UnitProperty,
    },
    War {
        first: PlayerId,
        second: PlayerId,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum GameProperty {
    Turn,
    NextPlayer,
    Phase,
    Winner,
    VictoryKind,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum PlayerProperty {
    Alive,
    Capital,
    GoldHundredths,
    TechnologySelected,
    CivicSelected,
    ResearchHundredths(TechnologyId),
    ResearchOverflowHundredths,
    CivicHundredths(CivicId),
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum CityProperty {
    Exists,
    Owner,
    Plot,
    Population,
    WorkedPlot(PlotId),
    HitPoints,
    Food256ths,
    ProductionHundredths,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum UnitProperty {
    Exists,
    Owner,
    Plot,
    HitPoints,
    MovementQuarters,
    AttacksRemaining,
}

impl Field {
    fn observe(&self, sim: &Simulator, report: &Report) -> Option<Value> {
        let game = &sim.game;
        Some(match self {
            Self::Game { property } => match property {
                GameProperty::Turn => json!(report.round),
                GameProperty::NextPlayer => json!(report.next_player),
                GameProperty::Phase => json!(match game.phase {
                    Phase::Decisions => "Decisions",
                    Phase::WorldCongress(_) => "World Congress",
                    Phase::Finished => "Finished",
                }),
                GameProperty::Winner => json!(game.world.winner.as_ref().map(|win| win.player)),
                GameProperty::VictoryKind => json!(game.world.winner.as_ref().map(|win| win.kind)),
            },
            Self::Player { id, property } => {
                let player = game.players.get(*id)?;
                match property {
                    PlayerProperty::Alive => json!(player.alive),
                    PlayerProperty::Capital => json!(player.capital),
                    PlayerProperty::GoldHundredths => json!(player.gold.cents()),
                    PlayerProperty::TechnologySelected => json!(player.research.selected),
                    PlayerProperty::CivicSelected => json!(player.civic_research.selected),
                    PlayerProperty::ResearchHundredths(key) => {
                        sim.rules.technologies.get(&(*key).into())?;
                        json!(player.research.invested(&(*key).into()))
                    }
                    PlayerProperty::ResearchOverflowHundredths => {
                        json!(player.research.overflow.hundredths())
                    }
                    PlayerProperty::CivicHundredths(key) => {
                        sim.rules.civics.get(&(*key).into())?;
                        json!(player.civic_research.invested(&(*key).into()))
                    }
                }
            }
            Self::City { id, property } => {
                let city = game.cities.get(*id);
                match property {
                    CityProperty::Exists => json!(city.is_some()),
                    CityProperty::Owner => json!(city?.owner),
                    CityProperty::Plot => json!(city?.plot),
                    CityProperty::Population => json!(city?.population),
                    CityProperty::WorkedPlot(plot) => {
                        game.board.get(*plot)?;
                        json!(city?.worked_plots.contains(plot))
                    }
                    CityProperty::HitPoints => json!(city?.hp),
                    CityProperty::Food256ths => json!(city?.food.raw_q8()),
                    CityProperty::ProductionHundredths => {
                        let city = city?;
                        json!(
                            city.production
                                .as_ref()
                                .map(|order| city.production_bank.invested(order))
                        )
                    }
                }
            }
            Self::Unit { id, property } => {
                let unit = game.units.get(*id);
                match property {
                    UnitProperty::Exists => json!(unit.is_some()),
                    UnitProperty::Owner => json!(unit?.owner),
                    UnitProperty::Plot => json!(unit?.plot),
                    UnitProperty::HitPoints => json!(unit?.hp),
                    UnitProperty::MovementQuarters => json!(unit?.movement.quarters()),
                    UnitProperty::AttacksRemaining => json!(unit?.attacks_remaining),
                }
            }
            Self::War { first, second } => {
                game.players.get(*first)?;
                game.players.get(*second)?;
                json!(query::at_war(game, *first, *second))
            }
        })
    }
}

fn replay(snapshot: &str, trace: &str) -> Result<usize, String> {
    let steps: Vec<Step> = serde_json::from_str(trace).map_err(|err| format!("trace: {err}"))?;
    if steps.is_empty() {
        return Err("trace must contain at least one command".into());
    }
    let mut sim = Simulator::from_snapshot_json(Arc::new(stock_ruleset()), snapshot)
        .map_err(|err| format!("starting snapshot: {err}"))?;
    let count = steps.len();
    for (index, step) in steps.into_iter().enumerate() {
        let turn = sim.game.turn;
        let context = || {
            format!(
                "command {} ({:?}), turn {turn}, actor {}",
                index + 1,
                step.command,
                step.actor.0,
            )
        };
        if step.checks.is_empty() {
            return Err(format!("{} has no checkpoint fields", context()));
        }
        let report = sim
            .execute(step.actor, step.command.clone())
            .map_err(|err| format!("{} rejected: {err}", context()))?;
        for check in step.checks {
            let actual = check.field.observe(&sim, &report);
            if actual.as_ref() != Some(&check.expected) {
                let actual =
                    actual.map_or_else(|| "<unavailable>".into(), |value| value.to_string());
                let field = json!(check.field);
                return Err(format!(
                    "{} diverged at {field}: expected {}, observed {actual}",
                    context(),
                    check.expected,
                ));
            }
        }
    }
    Ok(count)
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))
}

fn main() -> ExitCode {
    const USAGE: &str = "Usage: replay_checkpoints START_SNAPSHOT.json TRACE.json";
    let args: Vec<_> = env::args_os().skip(1).collect();
    if matches!(args.as_slice(), [flag] if flag == "--help" || flag == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let [snapshot, trace] = args.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    let result = (|| replay(&read(Path::new(snapshot))?, &read(Path::new(trace))?))();
    match result {
        Ok(count) => {
            println!("{count} commands matched");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use c6_sim::model::ResourceKind;
    use c6_sim::{
        engine::{AttackMode, AttackTarget, Production},
        model::{BuildingKind, CivilizationKind, LeaderKind, MapSize, UnitKind},
        research::ResearchKey,
        setup::{GameConfig, MapProfile, new_game},
    };

    // These synthetic scenarios test the harness against real simulator
    // commands. The expected facts were chosen for the fixtures.
    fn fixture(config: GameConfig) -> Simulator {
        let rules = Arc::new(stock_ruleset());
        let game = new_game(&rules, config).unwrap();
        Simulator::new(rules, game).unwrap()
    }

    fn unit(sim: &Simulator, owner: PlayerId, kind: UnitKind) -> UnitId {
        sim.game
            .units
            .iter()
            .find(|(_, unit)| unit.owner == owner && unit.kind == kind)
            .unwrap()
            .0
    }

    #[test]
    fn standard_continents_settlement_and_activation() {
        let mut sim = fixture(GameConfig {
            map_size: MapSize::Standard,
            map_profile: MapProfile::Continents,
            width: 84,
            height: 54,
            seed: 591_941,
            map_seed: Some(917_431),
            major_players: 8,
            city_states: 12,
            tribal_villages: false,
            ..GameConfig::default()
        });
        let actor = sim.game.active_player;
        let settler = unit(&sim, actor, UnitKind::Settler);
        let city = CityId(u32::try_from(sim.game.cities.len()).unwrap());
        let plot = sim.game.units.get(settler).unwrap().plot;
        let next_actor = PlayerId(1);
        let incoming_warrior = unit(&sim, next_actor, UnitKind::Warrior);
        sim.game.units.get_mut(incoming_warrior).unwrap().movement = c6_sim::MovementPoints::ZERO;
        let turn = sim.game.turn;
        let trace = json!([
            {"actor": actor, "command": Command::FoundCity {settler, name: "Capital".into()}, "checks": [
                {"field": {"subject": "player", "id": actor, "property": "capital"}, "expected": city},
                {"field": {"subject": "city", "id": city, "property": "population"}, "expected": 1},
                {"field": {"subject": "city", "id": city, "property": "plot"}, "expected": plot},
                {"field": {"subject": "unit", "id": settler, "property": "exists"}, "expected": false}
            ]},
            {"actor": actor, "command": Command::SetProduction {city, production: Production::Building(BuildingKind::Monument)}, "checks": [
                {"field": {"subject": "city", "id": city, "property": "production_hundredths"}, "expected": 0}
            ]},
            {"actor": actor, "command": Command::ChooseResearch {technology: TechnologyId::Pottery}, "checks": [
                {"field": {"subject": "player", "id": actor, "property": "technology_selected"}, "expected": "pottery"},
                {"field": {"subject": "player", "id": actor, "property": "civic_selected"}, "expected": "code_of_laws"},
                {"field": {"subject": "player", "id": actor, "property": {"research_hundredths": "pottery"}}, "expected": 0}
            ]},
            {"actor": actor, "command": "EndTurn", "checks": [
                {"field": {"subject": "game", "property": "turn"}, "expected": turn},
                {"field": {"subject": "game", "property": "next_player"}, "expected": next_actor},
                {"field": {"subject": "unit", "id": incoming_warrior, "property": "movement_quarters"}, "expected": 8}
            ]}
        ]);
        assert_eq!(
            replay(&sim.snapshot_json().unwrap(), &trace.to_string()),
            Ok(4)
        );
    }

    #[test]
    fn duel_pangaea_combat_reports_first_divergence() {
        let mut sim = fixture(GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591_945,
            map_seed: Some(917_431),
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        });
        let actor = sim.game.active_player;
        let enemy = PlayerId(1);
        let attacker = unit(&sim, actor, UnitKind::Warrior);
        let defender = unit(&sim, enemy, UnitKind::Warrior);
        let from = sim.game.units.get(attacker).unwrap().plot;
        let to = sim
            .game
            .board
            .neighbors(from)
            .into_iter()
            .find(|&plot| {
                query::is_passable_land(sim.game.board.get(plot).unwrap())
                    && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
            })
            .expect("adjacent empty land");
        let wounded = sim.game.units.get_mut(defender).unwrap();
        wounded.plot = to;
        wounded.hp = 1;
        sim.game.diplomacy.relation_mut(actor, enemy).at_war = true;
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);

        let snapshot = sim.snapshot_json().unwrap();
        let mut trace = json!([{
            "actor": actor,
            "command": Command::Attack {mode: AttackMode::Melee, attacker, target: AttackTarget::Unit(defender)},
            "checks": [
                {"field": {"subject": "unit", "id": defender, "property": "exists"}, "expected": false},
                {"field": {"subject": "unit", "id": attacker, "property": "plot"}, "expected": to}
            ]
        }]);
        assert_eq!(replay(&snapshot, &trace.to_string()), Ok(1));

        trace[0]["checks"][0]["expected"] = json!(true);
        trace[0]["checks"][1]["expected"] = json!(from);
        let err = replay(&snapshot, &trace.to_string()).unwrap_err();
        assert!(err.contains("command 1 (Attack"), "{err}");
        assert!(
            err.contains(&format!("turn {}, actor {}", sim.game.turn, actor.0)),
            "{err}"
        );
        assert!(
            err.contains(&format!(
                r#"{{"id":{},"property":"exists","subject":"unit"}}"#,
                defender.0
            )),
            "{err}"
        );
        assert!(err.contains("expected true, observed false"), "{err}");
        assert!(!err.contains(r#""property":"plot""#), "{err}");

        trace[0]["actor"] = json!(enemy);
        let err = replay(&snapshot, &trace.to_string()).unwrap_err();
        assert!(err.contains("actor 1 rejected: WrongPlayer"), "{err}");
    }

    // Controlled native case 38257 measured Washington's first income on
    // Balanced Duel Pangaea with game seed 591941 and map seed 917431.
    #[test]
    fn balanced_duel_capital_matches_measured_first_activation_income() {
        use c6_sim::{
            civilization::CivilizationSelection,
            setup::{GameDifficulty, StartPosition, new_game_with_roster},
        };
        let rules = Arc::new(stock_ruleset());
        let game = new_game_with_roster(
            &rules,
            GameConfig {
                map_size: MapSize::Duel,
                map_profile: MapProfile::Pangaea,
                width: 44,
                height: 26,
                seed: 591_941,
                map_seed: Some(917_431),
                difficulty: Some(GameDifficulty::Prince),
                start_position: StartPosition::Balanced,
                major_players: 2,
                major_teams: Some(vec![Some(0), Some(1)]),
                city_states: 0,
                barbarians: true,
                tribal_villages: true,
                ..GameConfig::default()
            },
            &[
                CivilizationSelection {
                    civilization: CivilizationKind::America,
                    leader: LeaderKind::TeddyRoosevelt,
                },
                CivilizationSelection {
                    civilization: CivilizationKind::Japan,
                    leader: LeaderKind::HojoTokimune,
                },
            ],
        )
        .unwrap();
        let mut sim = Simulator::new(rules, game).unwrap();
        let owner = PlayerId(0);
        let other = PlayerId(1);
        let settler = unit(&sim, owner, UnitKind::Settler);
        let warrior = unit(&sim, owner, UnitKind::Warrior);
        let other_settler = unit(&sim, other, UnitKind::Settler);
        let other_warrior = unit(&sim, other, UnitKind::Warrior);
        let city = CityId(0);
        let city_plot = PlotId(502); // (18, 11) in a 44-plot row.
        let worked_plot = PlotId(459); // (19, 10).
        let capital = Command::FoundCity {
            settler,
            name: "Washington".into(),
        };
        let monument = Command::SetProduction {
            city,
            production: Production::Building(BuildingKind::Monument),
        };
        assert_eq!(sim.game.units.get(settler).unwrap().plot, city_plot);
        assert_eq!(sim.game.board.get(city_plot).unwrap().resource, None);
        assert_eq!(
            sim.game.board.get(worked_plot).unwrap().resource,
            Some(ResourceKind::Copper)
        );
        sim.execute(owner, capital).unwrap();
        let washington = sim.game.cities.get(city).unwrap();
        assert_eq!(washington.plot, city_plot);
        assert!(washington.worked_plots.contains(&worked_plot));
        sim.execute(owner, monument).unwrap();
        sim.execute(
            owner,
            Command::ChooseResearch {
                technology: TechnologyId::Pottery,
            },
        )
        .unwrap();
        let p = sim.game.players.get(owner).unwrap();
        if p.civic_research.selected != Some(ResearchKey::Civic(CivicId::CodeOfLaws)) {
            sim.execute(
                owner,
                Command::ChooseCivic {
                    civic: CivicId::CodeOfLaws,
                },
            )
            .unwrap();
        }
        // The native capture preloaded 20 Science and 17 Culture before
        // ending the opening turn.
        let p = sim.game.players.get_mut(owner).unwrap();
        p.research
            .investments
            .insert(ResearchKey::Technology(TechnologyId::Pottery), 2000);
        p.civic_research
            .investments
            .insert(ResearchKey::Civic(CivicId::CodeOfLaws), 1700);
        let trace = json!([
            {"actor": owner, "command": Command::SkipUnit {unit: warrior}, "checks": [
                {"field": {"subject": "city", "id": city, "property": {"worked_plot": worked_plot}}, "expected": true}
            ]},
            {"actor": owner, "command": "EndTurn", "checks": [
                {"field": {"subject": "game", "property": "next_player"}, "expected": other},
                {"field": {"subject": "city", "id": city, "property": "plot"}, "expected": city_plot},
                {"field": {"subject": "city", "id": city, "property": "population"}, "expected": 1},
                {"field": {"subject": "city", "id": city, "property": "food256ths"}, "expected": 0},
                {"field": {"subject": "city", "id": city, "property": "production_hundredths"}, "expected": 0},
                {"field": {"subject": "player", "id": owner, "property": "gold_hundredths"}, "expected": 1000},
                {"field": {"subject": "player", "id": owner, "property": {"research_hundredths": "pottery"}}, "expected": 2000},
                {"field": {"subject": "player", "id": owner, "property": {"civic_hundredths": "code_of_laws"}}, "expected": 1700},
                {"field": {"subject": "player", "id": owner, "property": "research_overflow_hundredths"}, "expected": 0}
            ]},
            {"actor": other, "command": Command::SkipUnit {unit: other_settler}, "checks": [
                {"field": {"subject": "game", "property": "next_player"}, "expected": other}
            ]},
            {"actor": other, "command": Command::SkipUnit {unit: other_warrior}, "checks": [
                {"field": {"subject": "game", "property": "next_player"}, "expected": other}
            ]},
            {"actor": other, "command": "EndTurn", "checks": [
                {"field": {"subject": "game", "property": "next_player"}, "expected": 2}
            ]},
            {"actor": 2, "command": "EndTurn", "checks": [
                {"field": {"subject": "game", "property": "next_player"}, "expected": 3}
            ]},
            {"actor": 3, "command": "EndTurn", "checks": [
                {"field": {"subject": "game", "property": "next_player"}, "expected": owner},
                {"field": {"subject": "game", "property": "turn"}, "expected": 2},
                {"field": {"subject": "city", "id": city, "property": "population"}, "expected": 1},
                {"field": {"subject": "city", "id": city, "property": "food256ths"}, "expected": 512},
                {"field": {"subject": "city", "id": city, "property": "production_hundredths"}, "expected": 400},
                {"field": {"subject": "player", "id": owner, "property": "gold_hundredths"}, "expected": 1700},
                {"field": {"subject": "player", "id": owner, "property": {"research_hundredths": "pottery"}}, "expected": 2250},
                {"field": {"subject": "player", "id": owner, "property": "research_overflow_hundredths"}, "expected": 0}
            ]}
        ]);
        assert_eq!(
            replay(&sim.snapshot_json().unwrap(), &trace.to_string()),
            Ok(7)
        );
    }
}
