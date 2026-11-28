# Development

Build with stable Rust. The repository uses Edition 2024 and builds with its Cargo dependencies.

## Find the owning code

| Area | Source |
| --- | --- |
| Authoritative entities, IDs and stores | [Model](../src/model.rs), [IDs](../src/ids.rs), [Store](../src/store.rs) |
| Definition schema and assembled stock catalog | [Rules](../src/rules.rs), [content](../src/content.rs), [standard rules](../src/standard_rules.rs) |
| Board geometry and new-game setup | [Hex geometry](../src/hex.rs), [setup](../src/setup.rs), [setup modules](../src/setup/) |
| Derived values and effect evaluation | [Queries](../src/query.rs), [modifiers](../src/modifier.rs), [production rules](../src/production_rules.rs) |
| Checked commands and activations | [Engine](../src/engine.rs), [engine modules](../src/engine/), [entity lifecycle](../src/lifecycle.rs) |
| Advanced systems and victory | [Systems](../src/systems.rs), [system modules](../src/systems/) |
| Policy input and self-play | [Visibility](../src/visibility.rs), [action space](../src/action_space.rs), [policies](../src/policy.rs) |
| Rules and state admission | [Validation](../src/validation.rs) |

The [architecture](design.md) describes the state and query boundaries. The [library API](api-contract.md) defines player-visible behavior and units.

## Implement a gameplay rule

1. Use verified stock game behavior for the rule and consult public documentation where that evidence is unavailable. Use [AGENTS.md](../AGENTS.md) for repository conventions and the [subsystem guides](README.md#gameplay) for current behavior.
2. Put durable facts on their owning entity or system. Use installed definitions for reusable capabilities, rates and conditions. Preserve stable keys, consistent units and deterministic traversal.
3. Wire the rule through queries, checked command preparation, execution and upkeep as applicable. For a player choice, expose actor-safe facts through `PlayerView` and provide a matching action-space family. Keep decisions with the external policy.
4. Validate the normal gameplay entry point and relevant failure paths. Consider rejected-command and query purity, replay, hidden information, capture or removal, and snapshot continuation. When changing persisted structure or rules behavior, account for the [snapshot format and mechanics fingerprint](api-contract.md#snapshots-and-replay).
5. Document supported behavior and important limitations in the owning subsystem guide.

## Build and test

```sh
cargo build --release
cargo nextest run --locked --all-targets
cargo test --locked --doc
cargo clippy --locked --all-targets -- -D warnings
```

Install [cargo-nextest](https://nexte.st/docs/installation/pre-built-binaries/) for the test command used by [CI](../.github/workflows/ci.yml). Cargo runs doctests separately. The test profile uses optimization level 0 and line-table debug information. Reuse the checkout's target directory for incremental builds and format individual files with `rustfmt --edition 2024 --config skip_children=true path/to/file.rs`.

Integration test targets are declared in [Cargo.toml](../Cargo.toml). Domain targets in [`tests/suites/`](../tests/suites/) register case files from `tests/` as modules. Add a new case file to the matching domain harness. For focused work, select the target with `--test` and filter to the case file's module when needed.

```sh
cargo nextest run --locked --test game_setup -E 'test(/^natural_wonder_picker::/)'
cargo test --locked --test game_setup natural_wonder_picker::
```

The standalone [invariants](../tests/invariants.rs) target covers generated decisions, state consistency and rejection. The standalone [scenarios](../tests/scenarios.rs) target exercises progression, explicit command replay and seeded games.

To compare a controlled stock trace, supply an aligned c6-sim snapshot and an ordered JSON trace with expected post-command values. Replay stops at the first rejected command or mismatched field. [Replay input format](../examples/replay_checkpoints.rs)

```sh
cargo run --locked --release --example replay_checkpoints -- start.json trace.json
```

## Benchmark

Build before timing to exclude compilation:

```sh
cargo build --release
./target/release/c6-sim --seed 42 --turns 50 --width 36 --height 24 \
  --players 4 --city-states 3 --games 3 --benchmark --json
```

The runner measures setup or load, policy work, player queries, action discovery, simulation and optional snapshot writing. This is end-to-end throughput. For isolated probes, use the [query](../examples/query_bench.rs), [construction](../examples/worker_query_bench.rs), [Power](../examples/late_power_bench.rs) or [expanded scenario](../examples/expansion_bench.rs) benchmark examples. Use the same build profile, seeds and parameters across runs and compare action counts and completion status with elapsed time. Record the tested commit, Rust version and host when publishing measurements.
