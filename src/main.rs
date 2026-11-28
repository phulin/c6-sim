use c6_sim::{
    civilization::CivilizationSelection,
    content::stock_ruleset,
    engine::Simulator,
    ids::PlayerId,
    model::{CivilizationKind, LeaderKind, VictoryConditions, VictoryKind},
    policy::{ArenaSummary, run_self_play, run_self_play_with_action_budget},
    setup::{GameConfig, TurnLimitMode, new_game, new_game_with_roster},
};
use serde::Serialize;
use std::{path::PathBuf, sync::Arc, time::Instant};

const HELP: &str = "c6-sim: approximate Civilization-inspired self-play\n\
Usage: c6-sim [--seed N] [--map-seed N] [--turns speed|N|none] [--width N] [--height N]\n\
              [--game-speed online|quick|standard|epic|marathon]\n\
              [--difficulty settler|chieftain|warlord|prince|king|emperor|immortal|deity]\n\
              [--difficulty-human ID]\n\
              [--start-era ancient|classical|medieval|renaissance|industrial|modern|atomic|information]\n\
              [--disaster-intensity 0|1|2|3|4]\n\
              [--map-profile continents|continents-and-islands|pangaea|island-plates|fractal|splintered-fractal|terra|inland-sea|lakes|seven-seas|small-continents|primordial|tilted-axis]\n\
              [--world-age new|standard|old|random] [--temperature cold|standard|hot|random]\n\
              [--rainfall arid|standard|wet|random] [--sea-level low|standard|high|random]\n\
              [--resources sparse|standard|abundant|random]\n\
              [--start-position standard|balanced|legendary]\n\
              [--map-size duel|tiny|small|standard|large|huge] [--max-religions N]\n\
              [--players N] [--city-states N] [--barbarians true|false] [--tribal-villages true|false]\n\
              [--teams IDS] [--teams-share-visibility true|false]\n\
              [--city-state-picker none|KEYS] [--natural-wonder-picker none|KEYS]\n\
              [--victories all|none|TYPES]\n\
              [--monopolies-and-corporations]\n\
              [--civilizations KEYS] [--leaders KEYS]\n\
              [--list-civilizations] [--list-leaders]\n\
              [--games N] [--action-budget N] [--json] [--load FILE] [--save FILE] [--benchmark]\n\
Major players use placeholder random policies; NPCs use simple deliberate strategies.\n\
--json emits a summary; --save writes the full versioned simulator snapshot.\n\
--seed sets the Game Random Seed. --map-seed sets the Map Random Seed for new games.\n\
--games increments the Game Random Seed and keeps an explicit Map Random Seed fixed.\n\
--turns sets the turn limit for a new game. By Game Speed (speed) is the default.\n\
Use a positive number of rounds for Custom or none for No Turn Limit, which disables Score Victory.\n\
--start-era sets the opening era for a new game (default ancient).\n\
--difficulty enables human-side and opponent bonuses for a new game (default symmetric).\n\
--difficulty-human selects the zero-based major roster ID (default 0).\n\
--teams takes one comma-separated team ID or none per major, in roster order.\n\
Stock setup gives each unset seat its own team.\n\
--teams-share-visibility sets Teams Share Visibility for a new game (default true).\n\
Inland Sea requires Standard Sea Level.\n\
--city-state-picker sets the pool for a new game using comma-separated keys or none.\n\
--city-states sets the requested count (default 3), capped by the selected pool size.\n\
--natural-wonder-picker sets the eligible pool for a new game using comma-separated keys or none.\n\
--action-budget stops self-play after N actions per game and can save an unfinished match.\n\
--victories selects enabled conditions for a new game (default all).\n\
TYPES is a comma-separated list of domination, science, culture, religious, diplomatic, score.\n\
--disaster-intensity sets natural disaster frequency and severity for a new game.\n\
Levels are 0 Minimal, 1 Light, 2 Moderate (default), 3 Heavy, and 4 Hyperreal.\n\
--monopolies-and-corporations enables the optional mode for a new game.\n\
--benchmark includes policy selection, player queries, legal queries, and simulation.\n\
This is an approximate standalone model; it does not load Civilization VI saves.";
struct Args {
    config: GameConfig,
    games: u32,
    action_budget: Option<u64>,
    json: bool,
    load: Option<PathBuf>,
    save: Option<PathBuf>,
    benchmark: bool,
    civilizations: Option<Vec<String>>,
    leaders: Option<Vec<String>>,
    list_civilizations: bool,
    list_leaders: bool,
}
fn parse_victory_conditions(value: &str) -> Result<VictoryConditions, String> {
    let value = value.trim();
    if value == "all" {
        return Ok(VictoryConditions::default());
    }
    if value == "none" {
        return Ok(VictoryConditions::from_enabled([]));
    }
    let kinds = value
        .split(',')
        .map(|kind| match kind.trim() {
            "domination" => Ok(VictoryKind::Domination),
            "science" => Ok(VictoryKind::Science),
            "culture" => Ok(VictoryKind::Culture),
            "religious" => Ok(VictoryKind::Religion),
            "diplomatic" => Ok(VictoryKind::Diplomacy),
            "score" => Ok(VictoryKind::Score),
            kind => Err(format!("unknown victory type {kind:?}. See --help")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(VictoryConditions::from_enabled(kinds))
}

fn parse() -> Result<Option<Args>, String> {
    let mut out = Args {
        config: GameConfig::default(),
        games: 1,
        action_budget: None,
        json: false,
        load: None,
        save: None,
        benchmark: false,
        civilizations: None,
        leaders: None,
        list_civilizations: false,
        list_leaders: false,
    };
    let mut map_profile = None;
    let mut world_age = None;
    let mut temperature = None;
    let mut rainfall = None;
    let mut sea_level = None;
    let mut resources = None;
    let mut start_position = None;
    let mut victory_conditions = None;
    let mut game_speed = None;
    let mut start_era = None;
    let mut turn_limit_mode = None;
    let mut disaster_intensity = None;
    let mut city_states = None;
    let mut teams_share_visibility = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("{HELP}");
            return Ok(None);
        }
        match arg.as_str() {
            "--game-speed" => {
                game_speed = Some(args.next().ok_or("missing game speed")?.parse()?);
            }
            "--difficulty" => {
                out.config.difficulty =
                    Some(args.next().ok_or("missing Game Difficulty")?.parse()?);
            }
            "--difficulty-human" => {
                let value = args.next().ok_or("missing difficulty human player ID")?;
                out.config.difficulty_human =
                    Some(PlayerId(value.parse().map_err(
                        |_| "--difficulty-human requires a major player ID",
                    )?));
            }
            "--start-era" => {
                start_era = Some(args.next().ok_or("missing start era")?.parse()?);
            }
            "--turns" => {
                let value = args.next().ok_or("missing value for --turns")?;
                turn_limit_mode = Some(match value.as_str() {
                    "speed" => TurnLimitMode::ByGameSpeed,
                    "none" => TurnLimitMode::NoTurnLimit,
                    _ => TurnLimitMode::Custom(
                        value
                            .parse()
                            .map_err(|_| "--turns requires speed, a positive u32, or none")?,
                    ),
                });
            }
            "--action-budget" => {
                let value = args.next().ok_or("missing value for --action-budget")?;
                out.action_budget = Some(
                    value
                        .parse()
                        .map_err(|_| "--action-budget requires a nonnegative u64")?,
                );
            }
            "--disaster-intensity" => {
                disaster_intensity = Some(
                    args.next()
                        .ok_or("missing value for --disaster-intensity")?
                        .parse()?,
                );
            }
            "--map-profile" => {
                map_profile = Some(args.next().ok_or("missing map profile")?.parse()?);
            }
            "--world-age" => {
                world_age = Some(args.next().ok_or("missing world age")?.parse()?);
            }
            "--temperature" => {
                temperature = Some(args.next().ok_or("missing temperature")?.parse()?);
            }
            "--rainfall" => {
                rainfall = Some(args.next().ok_or("missing rainfall")?.parse()?);
            }
            "--sea-level" => {
                sea_level = Some(args.next().ok_or("missing sea level")?.parse()?);
            }
            "--resources" => {
                resources = Some(args.next().ok_or("missing resources setting")?.parse()?);
            }
            "--start-position" => {
                start_position = Some(args.next().ok_or("missing start position")?.parse()?);
            }
            "--victories" => {
                let value = args.next().ok_or("missing value for --victories")?;
                victory_conditions = Some(parse_victory_conditions(&value)?);
            }
            "--teams" => {
                let value = args.next().ok_or("missing value for --teams")?;
                let teams = value
                    .split(',')
                    .map(|team| match team.trim() {
                        "none" => Ok(None),
                        id => id.parse::<u32>().map(Some).map_err(
                            |_| "--teams requires comma-separated nonnegative team IDs or none",
                        ),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                out.config.major_teams = Some(teams);
            }
            "--map-size" => out.config.map_size = args.next().ok_or("missing map size")?.parse()?,
            "--max-religions" => {
                out.config.max_religions = Some(
                    args.next()
                        .ok_or("missing religion limit")?
                        .parse()
                        .map_err(|_| "invalid religion limit")?,
                )
            }
            "--json" => out.json = true,
            "--benchmark" => out.benchmark = true,
            "--monopolies-and-corporations" => out.config.monopolies_and_corporations = true,
            "--list-civilizations" => out.list_civilizations = true,
            "--list-leaders" => out.list_leaders = true,
            "--civilizations" | "--leaders" | "--city-state-picker" | "--natural-wonder-picker" => {
                let value = args
                    .next()
                    .ok_or_else(|| format!("missing value for {arg}"))?;
                {
                    let keys = if matches!(
                        arg.as_str(),
                        "--city-state-picker" | "--natural-wonder-picker"
                    ) && value.trim() == "none"
                    {
                        Vec::new()
                    } else {
                        let keys: Vec<_> =
                            value.split(',').map(str::trim).map(str::to_owned).collect();
                        if keys.iter().any(String::is_empty) {
                            return Err(format!("{arg} requires comma-separated nonempty keys"));
                        }
                        keys
                    };
                    match arg.as_str() {
                        "--civilizations" => out.civilizations = Some(keys),
                        "--leaders" => out.leaders = Some(keys),
                        "--city-state-picker" => out.config.city_state_pool = Some(keys),
                        "--natural-wonder-picker" => out.config.natural_wonder_pool = Some(keys),
                        _ => unreachable!(),
                    }
                }
            }
            "--seed"
            | "--map-seed"
            | "--width"
            | "--height"
            | "--players"
            | "--city-states"
            | "--games"
            | "--load"
            | "--save"
            | "--barbarians"
            | "--tribal-villages"
            | "--teams-share-visibility" => {
                let v = args
                    .next()
                    .ok_or_else(|| format!("missing value for {arg}"))?;
                if arg == "--load" {
                    out.load = Some(v.into());
                    continue;
                }
                if arg == "--save" {
                    out.save = Some(v.into());
                    continue;
                }
                if matches!(
                    arg.as_str(),
                    "--barbarians" | "--tribal-villages" | "--teams-share-visibility"
                ) {
                    let enabled = match v.as_str() {
                        "true" | "yes" | "1" => true,
                        "false" | "no" | "0" => false,
                        _ => return Err(format!("{arg} requires true or false")),
                    };
                    match arg.as_str() {
                        "--barbarians" => out.config.barbarians = enabled,
                        "--tribal-villages" => out.config.tribal_villages = enabled,
                        "--teams-share-visibility" => teams_share_visibility = Some(enabled),
                        _ => unreachable!(),
                    }
                    continue;
                }
                let number = v
                    .parse::<u64>()
                    .map_err(|_| format!("invalid integer for {arg}: {v}"))?;
                if arg == "--seed" {
                    out.config.seed = number;
                    continue;
                }
                if arg == "--map-seed" {
                    out.config.map_seed = Some(number);
                    continue;
                }
                let number =
                    u32::try_from(number).map_err(|_| format!("{arg} exceeds u32 range"))?;
                match arg.as_str() {
                    "--width" => out.config.width = number,
                    "--height" => out.config.height = number,
                    "--players" => out.config.major_players = number,
                    "--city-states" => city_states = Some(number),
                    "--games" => out.games = number,
                    _ => unreachable!(),
                }
            }
            _ => return Err(format!("unknown argument {arg}; use --help")),
        }
    }
    if out.games == 0 {
        return Err("--games must be positive".into());
    }
    if out.load.is_some() && out.games != 1 {
        return Err("--load supports exactly one game".into());
    }
    if out.save.is_some() && out.games != 1 {
        return Err("--save supports exactly one game".into());
    }
    if out.load.is_some() && (out.civilizations.is_some() || out.leaders.is_some()) {
        return Err("--load uses the saved roster; roster flags only apply to new games".into());
    }
    if out.load.is_some() && out.config.major_teams.is_some() {
        return Err("--teams only applies to new games".into());
    }
    if let Some(enabled) = teams_share_visibility {
        if out.load.is_some() {
            return Err("--teams-share-visibility only applies to new games".into());
        }
        out.config.teams_share_visibility = enabled;
    }
    if out.load.is_some() && out.config.city_state_pool.is_some() {
        return Err("--city-state-picker only applies to new games".into());
    }
    if out.load.is_some() && out.config.natural_wonder_pool.is_some() {
        return Err("--natural-wonder-picker only applies to new games".into());
    }
    if let Some(count) = city_states {
        if out.load.is_some() {
            return Err("--city-states only applies to new games".into());
        }
        out.config.city_states = count;
    }
    if out.load.is_some() && out.config.map_seed.is_some() {
        return Err("--map-seed only applies to new games".into());
    }
    if out.load.is_some()
        && (out.config.difficulty.is_some() || out.config.difficulty_human.is_some())
    {
        return Err("Game Difficulty and human seat flags only apply to new games".into());
    }
    if let Some(speed) = game_speed {
        if out.load.is_some() {
            return Err("--game-speed only applies to new games".into());
        }
        out.config.game_speed = speed;
    }
    if let Some(era) = start_era {
        if out.load.is_some() {
            return Err("--start-era only applies to new games".into());
        }
        out.config.start_era = era;
    }
    if let Some(mode) = turn_limit_mode {
        if out.load.is_some() {
            return Err("--load uses the saved turn limit. --turns applies to new games".into());
        }
        out.config.set_turn_limit_mode(mode);
    }
    if let Some(intensity) = disaster_intensity {
        if out.load.is_some() {
            return Err("--disaster-intensity only applies to new games".into());
        }
        out.config.disaster_intensity = intensity;
    }
    if let Some(profile) = map_profile {
        if out.load.is_some() {
            return Err("--map-profile only applies to new games".into());
        }
        out.config.map_profile = profile;
    }
    if let Some(age) = world_age {
        if out.load.is_some() {
            return Err("--world-age only applies to new games".into());
        }
        out.config.world_age = age;
    }
    if let Some(setting) = temperature {
        if out.load.is_some() {
            return Err("--temperature only applies to new games".into());
        }
        out.config.temperature = setting;
    }
    if let Some(setting) = rainfall {
        if out.load.is_some() {
            return Err("--rainfall only applies to new games".into());
        }
        out.config.rainfall = setting;
    }
    if let Some(setting) = sea_level {
        if out.load.is_some() {
            return Err("--sea-level only applies to new games".into());
        }
        out.config.sea_level = setting;
    }
    if let Some(setting) = resources {
        if out.load.is_some() {
            return Err("--resources only applies to new games".into());
        }
        out.config.resources = setting;
    }
    if let Some(setting) = start_position {
        if out.load.is_some() {
            return Err("--start-position only applies to new games".into());
        }
        out.config.start_position = setting;
    }
    if let Some(conditions) = victory_conditions {
        if out.load.is_some() {
            return Err(
                "--load uses the saved victory conditions. --victories applies to new games".into(),
            );
        }
        out.config.victory_conditions = conditions;
    }
    if out.load.is_some() && out.config.monopolies_and_corporations {
        return Err(
            "--load uses the saved mode; --monopolies-and-corporations applies to new games".into(),
        );
    }
    Ok(Some(out))
}
fn selected_roster(
    rules: &c6_sim::rules::Ruleset,
    args: &Args,
) -> Result<Option<Vec<CivilizationSelection>>, String> {
    if args.civilizations.is_none() && args.leaders.is_none() {
        return Ok(None);
    }
    let count = args
        .civilizations
        .as_ref()
        .map_or_else(|| args.leaders.as_ref().unwrap().len(), Vec::len);
    if args
        .civilizations
        .as_ref()
        .is_some_and(|v| v.len() != count)
        || args.leaders.as_ref().is_some_and(|v| v.len() != count)
    {
        return Err("--civilizations and --leaders must have the same length".into());
    }
    if count != args.config.major_players as usize {
        return Err("roster length must match --players".into());
    }
    let mut roster = Vec::new();
    for i in 0..count {
        let requested_leader = args
            .leaders
            .as_ref()
            .map(|keys| keys[i].parse::<LeaderKind>())
            .transpose()?;
        let civilization = if let Some(keys) = &args.civilizations {
            keys[i].parse::<CivilizationKind>()?
        } else {
            let leader = requested_leader.unwrap();
            rules
                .leaders
                .get(leader)
                .ok_or_else(|| format!("unknown leader {leader}"))?
                .civilizations
                .first()
                .cloned()
                .ok_or_else(|| format!("leader {leader} has no civilization"))?
        };
        let definition = rules
            .civilizations
            .get(civilization)
            .ok_or_else(|| format!("unknown civilization {civilization}"))?;
        let leader = requested_leader
            .or(definition.default_leader)
            .ok_or_else(|| format!("missing default leader for {civilization}"))?;
        let selection = CivilizationSelection {
            civilization,
            leader,
        };
        c6_sim::civilization::validate_selection(rules, &selection)?;
        roster.push(selection);
    }
    Ok(Some(roster))
}
#[derive(Serialize)]
struct BatchSummary {
    model: &'static str,
    games: Vec<ArenaSummary>,
    total_actions: u64,
    total_turns: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    elapsed_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    actions_per_second: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    benchmark_includes: Option<&'static str>,
}
fn run() -> Result<(), String> {
    let Some(args) = parse()? else {
        return Ok(());
    };
    let rules = Arc::new(stock_ruleset());
    if args.list_civilizations || args.list_leaders {
        println!(
            "Approximate catalog: registered identities and partial abilities; registration and declared entry counts do not establish execution coverage; no complete official-rules claim."
        );
        if args.list_civilizations {
            for (key, def) in rules.civilizations.iter() {
                println!(
                    "{key}: {} | default leader={} | status={} | declared ability/modifier entries={} | unsupported={}",
                    def.name,
                    def.default_leader.map_or("", LeaderKind::as_str),
                    if def.abilities.is_empty() && def.modifiers.is_empty() {
                        "registered identity"
                    } else {
                        "partial abilities"
                    },
                    def.abilities.len() + def.modifiers.len(),
                    def.unsupported.join("; ")
                );
            }
        }
        if args.list_leaders {
            for (key, def) in rules.leaders.iter() {
                println!(
                    "{key}: {} | civilizations={} | status={} | declared ability/modifier entries={} | unsupported={}",
                    def.name,
                    def.civilizations
                        .iter()
                        .map(|kind| kind.as_str())
                        .collect::<Vec<_>>()
                        .join(","),
                    if def.abilities.is_empty() && def.modifiers.is_empty() {
                        "registered identity"
                    } else {
                        "partial abilities"
                    },
                    def.abilities.len() + def.modifiers.len(),
                    def.unsupported.join("; ")
                );
            }
        }
        return Ok(());
    }
    let roster = selected_roster(&rules, &args)?;
    let started = Instant::now();
    let mut summaries = Vec::new();
    for i in 0..args.games {
        let mut sim = if let Some(path) = &args.load {
            let source =
                std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            Simulator::from_snapshot_json(rules.clone(), &source).map_err(|e| e.to_string())?
        } else {
            let mut config = args.config.clone();
            config.seed = config.seed.wrapping_add(u64::from(i));
            let game = if let Some(roster) = &roster {
                new_game_with_roster(&rules, config, roster)?
            } else {
                new_game(&rules, config)?
            };
            Simulator::new(rules.clone(), game).map_err(|e| e.to_string())?
        };
        let summary = match args.action_budget {
            Some(budget) => run_self_play_with_action_budget(&mut sim, budget)?,
            None => run_self_play(&mut sim)?,
        };
        summaries.push(summary);
        if let Some(path) = &args.save {
            std::fs::write(path, sim.snapshot_json().map_err(|e| e.to_string())?)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    let elapsed = started.elapsed().as_secs_f64();
    let total_actions = summaries.iter().map(|s| s.actions).sum();
    let total_turns = summaries.iter().map(|s| u64::from(s.turn)).sum();
    let batch = BatchSummary {
        model: "approximate; no native parity",
        games: summaries,
        total_actions,
        total_turns,
        elapsed_seconds: args.benchmark.then_some(elapsed),
        actions_per_second: args.benchmark.then_some(total_actions as f64 / elapsed.max(f64::MIN_POSITIVE)),
        benchmark_includes: args.benchmark.then_some("setup/load, policies, player queries, legal-action queries, simulation, optional snapshot writing"),
    };
    if args.json {
        println!(
            "{}",
            serde_json::to_string(&batch).map_err(|e| e.to_string())?
        );
    } else {
        for summary in &batch.games {
            println!(
                "seed={} turn={} finished={} actions={} cities={} units={} winner={:?}",
                summary.seed,
                summary.turn,
                summary.finished,
                summary.actions,
                summary.cities,
                summary.units,
                summary.winner
            );
        }
        if args.benchmark {
            println!(
                "{} games, {} turns, {} actions in {:.3}s ({:.0} actions/s); includes {}",
                batch.games.len(),
                batch.total_turns,
                batch.total_actions,
                batch.elapsed_seconds.unwrap(),
                batch.actions_per_second.unwrap(),
                batch.benchmark_includes.unwrap()
            );
        }
    }
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(2);
    }
}
