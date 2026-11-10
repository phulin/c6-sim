use c6_sim::{
    content::stock_ruleset,
    engine::Simulator,
    policy::{ArenaSummary, run_self_play},
    setup::{GameConfig, new_game},
};
use serde::Serialize;
use std::{path::PathBuf, sync::Arc, time::Instant};

const HELP: &str = "c6-sim: approximate Civilization-inspired self-play\n\
Usage: c6-sim [--seed N] [--turns N] [--width N] [--height N]\n\
              [--players N] [--city-states N] [--barbarians true|false]\n\
              [--games N] [--json] [--load FILE] [--save FILE] [--benchmark]\n\
Major players use placeholder random policies; NPCs use simple deliberate strategies.\n\
--json emits a summary; --save writes the full versioned simulator snapshot.\n\
--benchmark includes policy selection, observations, legal queries, and simulation.\n\
This is an approximate standalone model; it does not load Civilization VI saves.";
struct Args {
    config: GameConfig,
    games: u32,
    json: bool,
    load: Option<PathBuf>,
    save: Option<PathBuf>,
    benchmark: bool,
}
fn parse() -> Result<Option<Args>, String> {
    let mut out = Args {
        config: GameConfig::default(),
        games: 1,
        json: false,
        load: None,
        save: None,
        benchmark: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("{HELP}");
            return Ok(None);
        }
        match arg.as_str() {
            "--json" => out.json = true,
            "--benchmark" => out.benchmark = true,
            "--seed" | "--turns" | "--width" | "--height" | "--players" | "--city-states"
            | "--games" | "--load" | "--save" | "--barbarians" => {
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
                if arg == "--barbarians" {
                    out.config.barbarians = match v.as_str() {
                        "true" | "yes" | "1" => true,
                        "false" | "no" | "0" => false,
                        _ => return Err("--barbarians requires true or false".into()),
                    };
                    continue;
                }
                let number = v
                    .parse::<u64>()
                    .map_err(|_| format!("invalid integer for {arg}: {v}"))?;
                if arg == "--seed" {
                    out.config.seed = number;
                    continue;
                }
                let number =
                    u32::try_from(number).map_err(|_| format!("{arg} exceeds u32 range"))?;
                match arg.as_str() {
                    "--turns" => out.config.turn_limit = number,
                    "--width" => out.config.width = number,
                    "--height" => out.config.height = number,
                    "--players" => out.config.major_players = number,
                    "--city-states" => out.config.city_states = number,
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
    Ok(Some(out))
}
#[derive(Serialize)]
struct BatchSummary {
    model: &'static str,
    ruleset: String,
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
            Simulator::new(rules.clone(), new_game(&rules, config)?).map_err(|e| e.to_string())?
        };
        summaries.push(run_self_play(&mut sim)?);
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
        ruleset: rules.id.clone(),
        games: summaries,
        total_actions,
        total_turns,
        elapsed_seconds: args.benchmark.then_some(elapsed),
        actions_per_second: args.benchmark.then_some(total_actions as f64 / elapsed.max(f64::MIN_POSITIVE)),
        benchmark_includes: args.benchmark.then_some("setup/load, policies, observations, legal-action queries, simulation, optional snapshot writing"),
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
