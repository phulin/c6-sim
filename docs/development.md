# Development

`c6-sim` is an independent approximate simulator. Develop from this repository, public documentation and explicitly documented design choices. Do not import original-engine code, reverse-engineering artifacts, or implementation from the separate exactness project. Production and CI depend only on this repository and its Cargo dependencies.

## Responsibilities

Read [design](design.md) for the model and [the API contract](api-contract.md) for type units. The source divides responsibilities as follows:

| Source | Responsibility |
|---|---|
| `src/model.rs`, `src/ids.rs`, `src/store.rs` | Authoritative entities, stable typed IDs and deterministic dense storage |
| `src/rules.rs`, `src/content.rs` | Declarative definition schemas and the stock approximate catalog |
| `src/hex.rs`, `src/setup.rs`, `src/rng.rs` | Board geometry, generated starting worlds and explicit RNG streams |
| `src/modifier.rs`, `src/yields.rs`, `src/query.rs` | Typed effects, fixed-point yield arithmetic and derived mechanics |
| `src/engine.rs`, `src/engine/` | Simulator, checked commands, legal decisions, core actions and turn progression |
| `src/lifecycle.rs` | Unit and city membership, territory changes and live references to removed entities |
| `src/systems.rs`, `src/systems/` | Explicit advanced-system commands, upkeep and victory progression |
| `src/visibility.rs` | Visibility, remembered tiles and policy-facing observations |
| `src/policy.rs` | External policy interface, random major policy, NPC heuristics and self-play driver |
| `src/validation.rs` | Structural validation at simulator construction and snapshot load |
| `src/main.rs`, `examples/self_play.rs` | CLI batch runner and library integration example |

`Game` stores authoritative mutable facts, phase and RNG state; `Arc<Ruleset>` shares immutable definitions. Queries derive yields, movement and eligibility. Stable IDs are never recycled. Ordered traversal and explicit random streams support deterministic replay. Yield, money and progress values use hundredths; population, movement and health use whole values.

All major-player choices belong to external policies. Rule upkeep must not silently choose research, production, diplomatic responses or other decisions for them. Keep NPC heuristics explicit in policy code. Hosts have access to authoritative state; pass observations into untrusted or information-limited policies. Legal-command generation and validation must agree and must respect the intended information boundary.

Gameplay systems choose the effects of a spawn, capture, levy, conversion or raze. Use the entity lifecycle for store and roster edits. Air-base losses and other rules-aware reconciliation run at their gameplay checkpoints. Historical records keep stable entity IDs after removal.

## Extend a rule end to end

1. Identify the supported behavior and its approximation using public references. Read [coverage](coverage.md) and [rules](rules.md) to avoid implying unimplemented official behavior.
2. Extend a definition or state type only when needed. Use stable definition keys and typed IDs; preserve units and deterministic iteration. Coordinate shared schemas with their active owner before editing.
3. Implement derived queries, validation, command application and any affected upkeep together. Add legal command enumeration and an observation representation when the mechanic requires a player choice. A definition entry without its gameplay effect is not a finished feature.
4. Route random draws through the intended stream. Map generation uses map RNG, gameplay outcomes use gameplay RNG, and policy sampling stays separate. Persist external policy history separately when continuing within an activation.
5. Check representative gameplay, rejection before mutation, deterministic replay and snapshot continuation as appropriate. Update [coverage](coverage.md), [rules](rules.md), and [testing](testing.md) to state actual behavior and remaining limits.

The JSON envelope records simulator format/version and ruleset identity, plus the owned `Game`. Update the schema deliberately when changing persisted structure. A matching ruleset ID is a caller-managed identity check, not a content hash or a guarantee that independently modified definitions are compatible. Never call this format a game save importer.

## Checks and shared checkout discipline

```sh
cargo nextest run --locked --all-targets
cargo test --locked --doc
cargo clippy --locked --all-targets -- -D warnings
cargo run --release --example self_play
```

Use focused tests while iterating, then these broader checks before delivery. Tests validate this simulator's rules, not equivalence with a proprietary game. See [testing](testing.md) for the concrete test suites.

Follow [AGENTS.md](../AGENTS.md) for ownership and coordination. Check `git status` before edits and commits, preserve other owners' staged and untracked files, and commit only explicit owned paths:

```sh
rustfmt --edition 2024 --config skip_children=true src/owned_file.rs
git commit --only -m "Describe the completed change" -- src/owned_file.rs
```

Do not run `cargo fmt` across the workspace. Work on `main`; the root coordinator owns publishing. Do not rewrite shared history or restore unrelated files.

## Performance

Measure complete representative runs before optimizing. The initial layout favors flat plots, dense entity stores, shared rules and pure derived queries. Avoid whole-game clones on each action, repeated full-world scans where local queries suffice, and derived caches without an explicit invalidation design. Resolve string keys to numeric registries or add caches only when profiling identifies a worthwhile cost.

Build separately from timing:

```sh
cargo build --release
./target/release/c6-sim --seed 42 --turns 50 --width 36 --height 24 --players 4 --city-states 3 --games 3 --benchmark --json
```

The summary records total actions, turns, elapsed seconds and actions per second. Timing includes setup/load, policies, observations, legal-action queries, simulation and optional snapshot writing; it excludes compilation and final summary serialization/output. It is an arena throughput measurement, not isolated engine latency or evidence of full official-game coverage. `--games` advances seeds sequentially, and the elapsed timer covers the whole batch.

When reporting performance, retain the source commit, command, build profile, Rust version, machine/OS, actual summary and any changed content. Compare the same seeds/configuration and inspect completed games and action counts alongside throughput. Warm-up and repeated measurements can distinguish stable costs from startup and host noise. Do not present estimates as measured results.
