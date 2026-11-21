# Testing the approximate simulator

This repository is an independently authored, approximate strategy simulator. Its tests check the behavior and consistency of this implementation; they do not establish parity with Civilization VI or the original Linux game.

Run the complete local suite with:

```sh
cargo nextest run --locked --all-targets
cargo test --locked --doc
cargo clippy --locked --all-targets -- -D warnings
```

Install [cargo-nextest](https://nexte.st/docs/installation/pre-built-binaries/) first. CI installs a prebuilt nextest binary from the 0.9 series. Nextest runs unit, integration and example test targets in parallel; it does not run doctests, so keep the separate Cargo doctest command. Clippy continues to check all targets. The test profile uses `opt-level = 1`, retaining debug assertions and overflow checks while accelerating simulation-heavy tests. It uses `debug = "line-tables-only"` to reduce test binary size while preserving source locations in panic backtraces. The first build after a profile change recompiles test artifacts; report compilation separately from test execution.

For focused iteration and comparable execution timings:

```sh
cargo nextest run --locked --test invariants --test expansion_invariants --test scenarios --no-run
cargo nextest run --locked --test invariants --test expansion_invariants --test scenarios --test-threads 1 --status-level all
```

Keep the same profile, fixtures and thread count when comparing changes. The serial command exposes individual slow tests without CPU contention; use the complete parallel command above for normal validation. Preserve the default `target` directory between runs so incremental builds remain useful.

`tests/invariants.rs` exercises command branches from real generated states. Each enumerated command is executed against an independent copy of its originating state across multiple major players, NPC activations and rounds. Each origin is admitted through snapshot loading once, then its complete `Game` is cloned for each branch to avoid repeating identical JSON parsing and ruleset hashing. The tests check stable entity relationships, city and district map occupancy, player membership indices, live unit bounds, territory ownership, and visibility consistency. Invalid commands must preserve the complete serialized state, including every random stream. This includes obsolete commands that omit required player decisions, such as founding a religion without a prophet and selected beliefs. Queries and observations must also leave that state untouched; trajectory purity checks compare serialized `Game`, including all random streams, without rehashing immutable rules. Differential fog checks change undiscovered tiles and hidden enemy units and require identical player observations.

`tests/systems.rs` checks typed peace proposals and acceptance, the ten-turn minimum war duration and subsequent peace lock, explicit pantheon/prophet/belief founding, simultaneous religious pressure, and Congress voting with explicit sides, targets, favor costs and abstentions. Upkeep must preserve unanswered Congress ballots. `tests/world.rs` accepts civilization-specific starting replacements and checks that operational Market capacity is separate from empty districts and additive global/wonder sources. `tests/ordinary_trade_capacity.rs` checks Foreign Trade gating, installed building capabilities, replacement contexts, completion/purchase/repair, mixed pillage, foreign capture, capacity-aware acquisition, retained production investments and the documented no-reservation continuation profile, plus overcapacity route snapshots. Scenario traversals answer mandatory decisions through `Decision::is_required_command`, including Congress and dedications.

`tests/scenarios.rs` checks founding, research and production through upkeep, final builder-charge removal, melee city capture and defender elimination, deterministic explicit command replay after snapshots, and finite seeded self-play with major civilizations, city states and barbarians. Independent seeds have separate test cases so nextest can schedule each match or trajectory in parallel. Short match limits keep these smoke scenarios bounded; reaching a score outcome is a test of progression and termination, not a claim that every victory condition or late-game combination has been explored.

Current snapshot schema 21 stores simulator state, including generated research facts and typed construction layouts, physical wonder sites, trade itinerary domains, pending defections, district-owned building status, per-wonder builder charge grants, and random streams. The importer rejects older schemas. Explicitly replaying the same commands after any snapshot must reproduce the same state. The bundled runner resumes its random policies reproducibly at player-activation boundaries, before it draws that activation's seed. A snapshot taken midway through a policy's activation requires the caller to preserve that policy's private state to reproduce the rest of its choices.

The scenario fixtures sometimes move units or lower a city's health directly to isolate a lifecycle transition. They then execute the transition through the public command boundary. These fixtures test cross-system consistency without implying that their direct setup edits are legal player commands. This suite does not promise exhaustive exploration, original-game accuracy, statistical AI quality or performance at maximum map sizes.

## Historical validation record before the expansion

The earlier, smaller suite was verified at production commit `067f72802072c3df9a3f06ca78bd4ac0b3b4a443` with these commands:

```sh
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
cargo build --release
```

At that commit, all 63 tests passed; Clippy and the release build passed. These historical results do not validate the expanded mechanics or current schema. The coordinator also ran these release CLI smoke checks against that commit:

```sh
target/release/c6-sim --seed 42 --turns 500 --save /tmp/c6-sim-seed42-500.json --benchmark --json
target/release/c6-sim --load /tmp/c6-sim-seed42-500.json --json
target/release/c6-sim --seed 7 --turns 500 --width 24 --height 16 --players 1 --city-states 0 --barbarians false --save /tmp/c6-sim-solo7-500.json --benchmark --json
target/release/c6-sim --load /tmp/c6-sim-solo7-500.json --json
target/release/c6-sim --seed 7 --turns 5 --width 16 --height 12 --players 1 --city-states 0 --barbarians false --json
```

| Configuration | Actual result |
| --- | --- |
| Seed 42; default 36×24 map, four majors, three city states, barbarians enabled; limit 500 | Finished on turn 163 after 16,293 actions; all majors defeated, no winner. |
| Seed 7; 24×16 map, one major, no city states or barbarians; limit 500 | Finished on turn 301 after 6,276 actions; player 0 won Diplomacy. |
| Seed 7; 16×12 map, one major, no city states or barbarians; limit 5 | Finished on turn 5 after 41 actions; player 0 won Score; one city and one unit remained. |
| Reload each saved completed snapshot | Validation succeeded; zero additional actions and unchanged state. |

The 500-turn limits were upper bounds; both long-limit matches ended earlier. These runs check progression, termination and completed-snapshot reloads in the approximate simulator. They do not establish original-game parity or exhaustive late-game coverage. No timing conclusion is recorded because the default-map run overlapped other CPU-intensive checks.


## Expansion validation record

The coordinator verified production commit `d9b7fead5441770ce6ca0424e16ed23f7673d7bb` with:

```sh
cargo test --workspace --all-targets --no-fail-fast
cargo clippy --workspace --all-targets -- -D warnings
```

All 190 tests passed across 26 nonempty test targets; Clippy passed with warnings denied. The suite covers the expanded approximate simulator's domain mechanics, explicit decisions, rejected-command state/RNG preservation, legal-command execution, entity references, snapshot validation and deterministic replay, and seeded match progression. These checks establish the tested implementation's internal consistency, not original-game parity or exhaustive late-game coverage.

Release match configurations, completed-snapshot reload checks and measured performance are recorded separately in [the expanded performance report](performance-expanded.md). The historical 63-test record above applies only to its recorded earlier commit.
