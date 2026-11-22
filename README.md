# c6-sim

A headless, deterministic strategy simulator in Rust for running Civilization VI-inspired matches with external policies. The stock rules approximate ordinary Gathering Storm play across city development, research, warfare, diplomacy, culture, religion and six victory conditions.

Install stable Rust with Edition 2024 support and run a short self-play match:

```sh
cargo run --release -- --seed 42 --turns 50 --players 4 --city-states 3
```

The CLI runs a placeholder random policy for each major civilization and simple scripted policies for city-states, barbarians and free cities. Use the library to supply your own major-player policies.

- [Getting started](docs/getting-started.md) covers match setup, batches, JSON output and resuming a match.
- [Gameplay guides](docs/README.md) describe the stock rules and their limits by subsystem.
- [Library API](docs/api-contract.md) explains decision frames, command execution and snapshots. The [self-play example](examples/self_play.rs) shows a complete library entry point.
- [Development](docs/development.md) covers the source layout, tests and benchmarks.

Licensed under [MIT](LICENSE).
