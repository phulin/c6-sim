# Getting started

Run from the repository root with stable Rust and Cargo.

```sh
cargo run --release -- --seed 42 --turns 50 --players 4 --city-states 3
cargo run --release -- --help
```

The summary shows the seed, current turn, action count, surviving cities and units, completion status and winner. Major civilizations use the bundled random policy, which answers mandatory choices and takes a bounded number of optional actions per activation. City-states, barbarians and free cities use explicit development, defense, exploration and raiding heuristics. Supply a policy through the [library API](api-contract.md) to control a major civilization.

## Configure a new game

```sh
cargo run --release -- --seed 42 --map-seed 7 --map-profile pangaea \
  --width 36 --height 24 --players 2 --city-states 2 \
  --civilizations rome,china --leaders trajan,qin_shi_huang --turns 80
```

- `--seed` sets the Game Random Seed. `--map-seed` independently sets the Map Random Seed. Without it, the game seed also seeds the map stream.
- `--map-profile` selects terrain generation. `--width` and `--height` set the board dimensions. `--map-size` selects a rules category, including the default cap on founded religions. Use `--max-religions` to override that cap. See [map generation](environment.md#map-generation) for terrain options and start placement.
- `--city-states` sets how many city-states to place. `--city-state-picker` accepts catalog keys and caps the count at the selected pool size. The default pool is the stock Gathering Storm roster. The Game Random Seed selects and orders the City-States from the eligible pool. `--natural-wonder-picker` accepts natural wonder keys. Both pickers accept `none` to disable their placement. `--barbarians false` and `--tribal-villages false` disable the corresponding map factions or rewards.
- `--list-civilizations` and `--list-leaders` print the available roster keys. Supply one entry per major player. With civilizations only, the runner uses their default leaders. With leaders only, it uses each leader's first compatible civilization. `--profile gs` and `--profile standard` select the same [stock ruleset](rules.md).
- `--victories` accepts `all`, `none` or a comma-separated list of `domination`, `science`, `culture`, `religious`, `diplomatic` and `score`. See [victory conditions](victory.md) for their finish checks.
- `--monopolies-and-corporations` enables [Industries, Corporations, Products and Monopoly Tourism](culture.md#monopolies-and-corporations).

### Game Speed and turn limits

| Game Speed | Percentage of Standard | Turn limit by speed |
| --- | ---: | ---: |
| Online | 50% | 250 |
| Quick | 67% | 330 |
| Standard | 100% | 500 |
| Epic | 150% | 750 |
| Marathon | 300% | 1500 |

Choose a preset with `--game-speed`. Game Speed scales many costs, thresholds, rewards and durations, with rounding defined by each mechanic. Standard is the default. `--turns speed` uses the preset's final playable turn, 500 on Standard. `--turns N` plays N rounds from the opening turn. The saved `turn_limit` is the absolute round when the game stops, so a Standard game using `--turns speed` stops at the start of round 501. `--turns none` removes the limit and disables Score Victory. In Rust, use `GameConfig::set_turn_limit_mode` with `setup::TurnLimitMode`. [Civilization VI manual](https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) · [Game Speed reference](https://civilization.fandom.com/wiki/Speed_(Civ6))

### Start Era

`--start-era` accepts Ancient through Information. The default is Ancient. Later starts advance the opening turn, grant prior-era technology and civics, and give opening units and resources appropriate to the era. In stock games, the starting balance includes Envoys and Governor Titles from completed prior-era civics. Prior-era research granted at setup leaves quest progress unchanged. Cities founded from a later start have access to its founding package. The policy still chooses its first government and cards. Game Speed scales the offset from turn one. [Start Era reference](https://civilization.fandom.com/wiki/Starting_a_new_game_(Civ6))

### Game Difficulty

With no explicit difficulty, major civilizations use symmetric rules. Set `--difficulty` to Settler, Chieftain, Warlord, Prince, King, Emperor, Immortal or Deity to apply asymmetric bonuses. Use lowercase keys on the command line. `--difficulty-human ID` designates the human-side major player by zero-based roster index. It defaults to player 0. All seats still use external policies.

Lower settings favor the human side in unit combat and camp rewards. Higher settings give opponents bonuses to combat, recurring yields and Ancient opening units and boosts. City-States receive an era-specific opening roster. Emperor, Immortal and Deity add one, two and three military units respectively. Immortal and Deity also give City-States Ancient Walls. Difficulty and Game Speed adjust Barbarian Outpost raid schedules. [Difficulty rules](../src/setup/game_difficulty.rs) · [Gathering Storm patch notes](https://support.civilization.com/hc/en-us/articles/37662702532499-Patch-Notes-April-2-2019)

## Batches and JSON output

```sh
cargo run --release -- --seed 42 --games 3 --turns 50 --json
```

This runs game seeds 42, 43 and 44. An explicit map seed stays fixed across the batch. JSON includes a summary per game and batch action and turn totals. Add `--benchmark` to include wall-clock time and throughput. A single game also uses the batch summary format.

## Save and resume

```sh
cargo run --release -- --seed 42 --turns 250 --action-budget 500 --save game.json
cargo run --release -- --load game.json --json
```

Without an action budget, the runner usually saves a completed game. `--action-budget` bounds the work done by the runner without changing the match's victory conditions or turn limit. `--save` and `--load` each support one game at a time. The saved match provides its setup on load.

Snapshots preserve the game's state and RNG streams. The CLI recreates policies when starting a run. Resuming mid-activation can therefore change subsequent choices. To replay a policy exactly from a mid-activation snapshot, retain its private state through the [library](api-contract.md#snapshots-and-replay).
