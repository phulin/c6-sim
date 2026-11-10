# c6-sim

An independent, approximate Civilization VI-inspired strategy simulator in Rust, built as a headless arena for external policies. This is a separate project from the exact `c6` effort. It uses independently written rules and public gameplay descriptions; it has no original-engine dependency and makes no native parity claim.

The simulator supports broad playable games with generated hex maps, city economies, research and civics, units and tactical combat, air and nuclear operations, diplomacy, trade, religion, Great People and culture, governors and loyalty, environment and eras, espionage, Congress and victory progression. Mechanics and balance are simplified. See [coverage and approximations](docs/coverage.md) and the [stock rules catalog](docs/rules.md) before relying on a particular mechanic. Catalog presence alone does not establish complete behavior.

The stock profile registers 50 civilizations, 75 leader/persona definitions and 77 compatible selections; it includes 77 technologies, 61 civics, 202 named Great People and 45 selectable beliefs. Ability coverage remains partial. See [civilization/leader status](docs/civilizations.md), [contextual traits](docs/civilization-traits.md) and [standard rules](docs/standard-rules.md) for the distinction between selectable names, sourced catalog facts and implemented effects. Natural-wonder/continent identities, Rock Bands, full promotion trees, official scenarios and optional game modes remain unsupported.

Mechanic details and limitations: [city economy](docs/city-economy.md), [research triggers](docs/research-boosts.md), [tactics](docs/tactics.md), [air/WMD](docs/air.md), [religion](docs/religion.md), [culture/Great People](docs/culture.md), [diplomacy/governors/loyalty](docs/diplomacy.md), [environment/eras](docs/environment.md), [espionage](docs/espionage.md), and [Congress](docs/congress.md).

## Run

Install stable Rust with edition 2024 support, then:

```sh
cargo run --release -- --seed 42 --turns 50 --players 4 --city-states 3
cargo run --release -- --seed 42 --turns 10 --width 16 --height 12 --players 2 --city-states 1 --barbarians false --json
cargo run --release -- --seed 42 --turns 50 --save game.json
cargo run --release -- --load game.json --json
cargo run --release -- --players 2 --civilizations rome,china --leaders trajan,qin_shi_huang --profile gs --turns 20
cargo run -- --list-civilizations
cargo run -- --list-leaders
cargo run -- --help
```

Self-play gives major civilizations a placeholder random policy with mandatory-choice priority and an action budget. City-states, barbarians and free cities use explicit development, local defense, exploration and raiding heuristics. These policies exercise the simulator; they are not competitive agents or replicas of the game's AI. Library users can supply their own policy for every major-player decision, including ending a turn.

`--civilizations` and `--leaders` accept comma-separated catalog keys, with one entry per `--players`. Civilization-only selection uses default leaders; leader-only selection uses each leader’s first compatible civilization. Listings report partial executable ability entries and unsupported descriptions, not complete gameplay status. `--profile gs` and `--profile standard` are aliases for the same approximate stock profile. Official scenarios and optional game modes are excluded.

`--games N` runs sequential seeds starting at `--seed`. `--json` emits a batch summary. `--benchmark` adds timing to the selected text or JSON summary; ordinary summaries omit wall-clock measurements. `--load` and `--save` each support one game. Loaded snapshots supply their own game configuration. Saving occurs after self-play finishes, so reloading that CLI output normally reports an already finished game.

Snapshots are versioned JSON for this simulator and require a matching ruleset identity. They are **not Civilization VI saves**. Library callers can snapshot between commands. Gameplay, map generation and policy RNG state are separate; external policy objects also have private state, which callers must persist themselves to reproduce a mid-activation policy continuation.

## Library

Add `c6-sim` as a path dependency or use the checked-in example:

```sh
cargo run --release --example self_play
```

The example's core is:

```rust
use c6_sim::{
    content::stock_ruleset,
    engine::Simulator,
    policy::run_self_play,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let rules = Arc::new(stock_ruleset());
    let game = new_game(&rules, GameConfig {
        seed: 42,
        turn_limit: 50,
        ..GameConfig::default()
    })?;
    let mut sim = Simulator::new(rules, game)?;
    println!("{}", serde_json::to_string_pretty(&run_self_play(&mut sim)?)?);
    Ok(())
}
```

For your own decision loop, obtain `sim.decision()`, build the actor's observation with `visibility::observe(&sim.game, decision.player)`, select a command from `decision.legal_commands`, and call `sim.execute(decision.player, command)`. `Simulator::validate` checks a proposed command without applying it. The `Policy` trait accepts an observation and decision; `run_self_play` is the supplied orchestration example. A `Simulator` exposes authoritative state for trusted hosts, so policies should receive observations rather than unrestricted access to `Game`.

## Build and develop

```sh
cargo build --release
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
```

No proprietary binaries, private repositories, game installation or native oracle are required. CI runs tests and Clippy on Ubuntu. Format only files you own with `rustfmt --edition 2024 --config skip_children=true path/to/file.rs`; do not run workspace-wide formatting in a shared checkout.

The [architecture](docs/design.md) explains authoritative state, stable IDs, pure queries, modifiers and deterministic turn flow. The [development guide](docs/development.md) maps those responsibilities to source files, describes content changes and gives a reproducible benchmark command. See [testing](docs/testing.md) for validation scope and [the API contract](docs/api-contract.md) for foundational types and units.

Licensed under [MIT](LICENSE). Civilization VI is the inspiration, not a compatibility or accuracy guarantee.
