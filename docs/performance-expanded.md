# Expanded simulator performance

The expanded standalone simulator approximates Civilization-inspired gameplay.
These measurements cover its implemented systems and external random major
policies, alongside explicit NPC policies. They do not establish complete game
coverage or native parity. The earlier results in `performance.md` remain a
historical baseline for their recorded source pin; changed rules, identities,
actions and policy choices prevent treating different pins as a speedup test.

## Measurement protocol

Build the CLI and query probe from a committed source pin using Cargo's default
release profile and reuse `target/release`. Run one benchmark process at a time,
after full test/check work has finished for isolated timing. Later overlapping
shared-host batches disclose that overlap and make no controlled speedup claim.
Record the public commit, compiler,
hardware, rules identity, exact commands and resulting gameplay summaries. The
small timing report is sufficient; no copied source trees or per-run build trees
are needed.

The CLI timer includes setup/load, observations, legal-action enumeration,
external policy selection, accepted commands and optional snapshot writes. It
excludes compilation and summary printing. Actions include decisions and end-turn
commands. Rounds traverse active players; total rounds sum the games' round
counters. A final snapshot reload verifies a completed match can be reconstructed;
it does not exercise an activation-boundary or mid-activation policy resume.

`examples/expansion_bench.rs` uses seed 42, explicit Rome/Russia/Korea/Japan
identities with their catalog default leaders, two city states and barbarians.
It measures 24×16 and 36×24 fixtures after a legal founding command by Rome,
with zero or 128 additional warriors.
Added units deliberately use potentially overlapping or unsuitable plots and are
synthetic query stress data. They are not validated late-game fixtures. Every
player knows and sees all terrain during pure queries, so legal-command counts
can differ from normal hidden-map play. Setup is outside the query timings.

Each operation receives three warmup calls. Decision, observation, power preview
and all-player visibility refresh use the requested iteration count; JSON snapshot
and clean-fixture reload use at most 20 iterations. Reload uses the genuine setup
fixture before synthetic mutations and checks byte-identical reserialization.
Pure queries must preserve the entire serialized state. Visibility refresh runs
last because it changes derived visibility; every RNG stream must remain equal.
These are independent operation timings, not a sampled profile of whole matches.
The setup fixture does not stress powered industrial networks, religions, spies,
great works, congress sessions or large city territories.

## Concrete scaling review

- Legal-command enumeration constructs city territory × district/wonder catalog
  candidates and three production/purchase variants before final validation.
  Specialized systems construct additional candidates and validate locally, then
  the outer engine validates returned commands again. Profile actual city-heavy
  play before changing this simple, deterministic interface.
- Religion founding enumerates prophets × owned cities × available founder
  beliefs × follower beliefs. Culture enumerates owned works × destination slots,
  work swaps and three adjacency hops per naturalist per city for park candidates.
  These branches need populated subsystem fixtures to quantify their costs.
- Each accepted command refreshes visibility for all players, rescans entity
  stores, rebuilds radius sets and clones currently visible terrain. Army and
  explored-terrain scaling remain distinct from expanding the content catalog.
- The 202-person great-person roster uses `OnceLock`; repeated lookup borrows the
  initialized roster. There is no basis for rebuilding it in each query or adding
  another roster cache.
- Power preview clones the actor's resource inventory and scans owned cities,
  their buildings/territory and global district connectivity. Yield queries use
  stored dispatch when available and otherwise preview all of that actor's cities.
  A setup-only preview timing cannot establish industrial-network performance.
  Any cache adjustment must preserve dispatch/fuel semantics and handle ownership
  and infrastructure changes.
- Snapshot serialization borrows the game but computes its rules fingerprint by
  serializing and hashing the entire ruleset for each snapshot and each reload.
  The expanded immutable catalog can therefore add fixed per-call cost independently
  of explored map size. An explicitly immutable precomputed rules identity would
  be a possible narrow optimization only if snapshot throughput matters; the
  current public `Arc<Ruleset>` and public mutable contents need consideration.
- Observations own player knowledge and visible entities. Their cost grows with
  explored terrain and state projection; returning an owned observation is part
  of the external-policy API.

No new global cache, occupancy index, ECS rewrite or benchmark framework follows
from this review. Preserve legal-command ordering, accepted actions, observation
boundaries, serialized state and independent RNG streams when optimizing.

## Recorded source and machine

Measured predecessor source: `5db85f60994691d9b93e78e1f73e20b1b31e34df` on `main`.
The four-case and query tables below remain tied to this pin. A later actor
legality correction is measured separately at the end of this report.
Only this report was untracked during build and measurement. All compiled sources,
including the query example, were committed. Build command:

```sh
cargo build --release --bin c6-sim --example expansion_bench
```

Cargo default optimized release profile; Linux x86_64; `rustc 1.98.1
(48a229cea 2026-09-01)`, LLVM 22.1.8; KVM guest exposing 12 AMD EPYC 7642
vCPUs. Runs are sequential, unpinned, after the full test/Clippy suite completed.
Wall-clock timings can still vary with host load. Date: 2026-11-10. Rules identity:
`c6-sim-stock-v1`; serialized rules fingerprint: `fnv1a64:11bd15fbf940073d`.

Binary SHA-256:

- CLI: `60930da9957303d596cbeeb2bfe214ae698f9248db131d91100466dced4e8901`
- Query probe: `d5c05cf16946185b149cc0d2342ac59489c05304242d93bfb20f88c80dde1898`

## End-to-end matches

Common arguments (one seed/game per case):

```sh
target/release/c6-sim --seed 1 --turns R --width W --height H --players 4 --civilizations rome,russia,korea,japan --city-states 2 --barbarians true --games 1 --benchmark --json
```

The table supplies `R`, `W` and `H`. The largest case additionally passes
`--save /tmp/c6-sim-expanded-performance-final.json`; its timer therefore includes
the final snapshot write. Timings from different board sizes can include different
policy choices, survival and action counts, so throughput is workload-specific.

| Board | Round limit | Actual final round | Commands | Seconds | Commands/s | Final cities / units | Outcome |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 24×16 | 50 | 50 | 7,513 | 14.020 | 536 | 6 / 14 | Score, player 1 |
| 24×16 | 150 | 114 | 17,945 | 46.751 | 384 | 7 / 20 | Finished without winner |
| 36×24 | 50 | 50 | 7,062 | 15.578 | 453 | 6 / 25 | Score, player 0 |
| 36×24 | 150 | 129 | 16,935 | 54.248 | 312 | 6 / 33 | Finished without winner |

All games had seven players (four majors, two city states and barbarians).
The 24×16/50 case was repeated: 14.338 seconds, 524 commands/s, with the exact
same gameplay summary including accepted-command count and winner. The other
three cases were each timed once. Neither 150-limit case reached 150 rounds;
these are terminal survival outcomes rather than complete 150-round workloads.
The saved 36×24 terminal state confirms every major is eliminated and the six
remaining cities belong to barbarians. This reflects the approximate rules and
placeholder policies, not a representative competitive policy benchmark.

Completed-match reload command:

```sh
target/release/c6-sim --load /tmp/c6-sim-expanded-performance-final.json --save /tmp/c6-sim-expanded-performance-reloaded.json --benchmark --json
cmp /tmp/c6-sim-expanded-performance-final.json /tmp/c6-sim-expanded-performance-reloaded.json
```

Reload succeeded, accepted zero additional commands, preserved the terminal
summary and produced byte-identical JSON (`cmp` exit 0). Load plus rewrite took
0.01848 seconds. The temporary snapshots were removed after comparison; the
committed code, configuration and seed above reproduce the input. This checks
completed-match transport, not continuation policy equivalence.

## Query probe results

```sh
target/release/examples/expansion_bench 1000
```

One sequential run; all values below are microseconds per operation. “Reload”
uses the clean founded-city fixture, independently of added synthetic units.

| Board | Added / total units | Legal commands | Decision | Observe | Power preview | Refresh all players | Snapshot | Clean reload |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 24×16 | 0 / 13 | 30 | 1,001.3 | 26.9 | 0.124 | 36.6 | 2,321.6 | 2,529.5 |
| 24×16 | 128 / 141 | 139 | 2,114.3 | 39.1 | 0.100 | 443.4 | 2,350.5 | 1,638.4 |
| 36×24 | 0 / 13 | 30 | 985.0 | 55.7 | 0.102 | 36.0 | 4,203.5 | 2,147.6 |
| 36×24 | 128 / 141 | 145 | 2,137.7 | 73.4 | 0.106 | 642.3 | 4,291.7 | 2,322.2 |

All exact serialized-state comparisons for pure queries, clean snapshot reload
comparisons and RNG invariants passed. Snapshot/reload have only 20 timed calls;
individual readings are noisy and are not before/after optimization comparisons.
The larger explored board primarily increases observation/snapshot work in this
fixture. Dense armies increase decision and all-player sight refresh costs.
Power preview here has one unpowered owned city and is not an industrial stress
case. The approximately one millisecond founded-city decision is a concrete next
profiling target, alongside command-wide sight refresh; these isolated timings
do not identify the fraction of end-to-end play spent in either operation.

## Final actor-legality correction

A later correction prevents nonmajor actors from founding cities and training or
purchasing settlers. The earlier measurements remain evidence for the predecessor
pin, including its terminal outcomes. They are not relabeled as measurements of
the corrected code.

Final measured source: `d9b7fead5441770ce6ca0424e16ed23f7673d7bb`.
After the full 190-test suite and strict all-target Clippy completed, the CLI was
rebuilt with `cargo build --release --bin c6-sim` and one smaller end-to-end case
was measured. Only this report was untracked. Compiler, profile and hardware are
the same as above. Final CLI SHA-256:
`f69f7a13abbfd5c738be0ef61dd523cbf7c61b7f3e48983b5eb261b8e1264910`.

```sh
target/release/c6-sim --seed 1 --turns 50 --width 24 --height 16 --players 4 --civilizations rome,russia,korea,japan --city-states 2 --barbarians true --games 1 --benchmark --json --save /tmp/c6-sim-expanded-performance-current.json
target/release/c6-sim --load /tmp/c6-sim-expanded-performance-current.json --save /tmp/c6-sim-expanded-performance-current-reloaded.json --benchmark --json
cmp /tmp/c6-sim-expanded-performance-current.json /tmp/c6-sim-expanded-performance-current-reloaded.json
```

The corrected build finished round 50 with score winner player 1, seven players,
six cities and 14 units. It accepted 7,513 commands in 14.332 seconds, or 524
commands/s, including final snapshot writing. Its gameplay summary matches the
predecessor's smaller case. One run does not establish a performance change.
Reload plus rewrite took 0.01105 seconds, accepted zero additional commands,
preserved the terminal summary and produced byte-identical JSON (`cmp` exit 0).
Temporary snapshots were removed after comparison. The larger matches and query
probe were not rerun on this final pin; their tables remain explicitly pinned to
the predecessor.

## Decision frame measurement

Measured source `9870f4eded8b96278d915092f8f02f45a0f09ffe` used the stock ruleset,
the optimized release profile, and the host and compiler above. The query probe
used 200 iterations per case and preserved serialized state and all RNG streams.

```sh
cargo run --release --example expansion_bench -- 200
```

| Board | Added units | Decision frame (µs) | Compatibility decision plus rules-aware observation (µs) |
| --- | --- | --- | --- |
| 24×16 | 0 | 2,800.454 | 4,061.189 |
| 24×16 | 128 | 3,820.711 | 5,331.433 |
| 36×24 | 0 | 2,958.929 | 4,452.396 |
| 36×24 | 128 | 3,872.216 | 5,687.797 |

Frame construction took 28–34% less time in these synthetic query fixtures.
The compatibility pair materializes representative commands and builds a second
rules-aware observation. Both timings exclude policy selection and execution.

```sh
cargo build --release --bin c6-sim
/usr/bin/time -f 'wall_seconds=%e exit=%x' target/release/c6-sim --seed 1 --turns 50 --width 24 --height 16 --players 4 --civilizations rome,russia,korea,japan --city-states 2 --barbarians true --games 1 --benchmark --json
```

The seed-1 match exited with status 2 after 21.07 seconds of wall time. The
policy selected a conditionally advertised city-state levy that command
validation rejected with `no eligible army or insufficient levy gold`. The CLI
emitted no terminal outcome, accepted-command count, or throughput summary.

The same match at `a702270aabfeffd913ae392e8eed7a51fe773d8e` completed with
status 0 after the district purchase and levy assessments changed. The release
binary was built with `cargo build --locked --release --bin c6-sim` from a
temporary export of that commit. It ran 50 rounds and accepted 6,331 commands in
21.59 seconds (293.20 actions/s). Player 3 won by Score. The final state had six
cities and eighteen units. This run includes setup, policies, observations,
action discovery and simulation. Its command trajectory differs from the
failed run.

After the activation and economic settlement refactors, the same isolated
release build and match at `03f628ac169e9863160c43fc03617d8ac7c404d0` completed
with status 0. It accepted 6,331 actions in 50 rounds in 21.31 seconds
(297.04 actions/s). Player 3 won by Score. This early-game fixture does not
exercise late-game fuel generation under load.

With item-specific research at `ad874f90ea188c2eff793de518c80452f12aec94`,
the same isolated release build and match completed with status 0. It accepted
6,377 actions in 50 rounds in 21.86 seconds (291.75 actions/s). Player 3 won by
Score. The research changes alter the command trajectory, so the throughput
figures describe each run as executed.

The same release match at `65ac874c7ae75f76fb0061abc795ab3a2e71a7a5`, after
standard outposts and tribal villages were enabled, exited with status 2 after
17.56 seconds. Movement validation rejected a policy-selected destination with
`destination is impassable, closed, or occupied`. The CLI emitted no terminal
outcome or accepted-action count. A diagnostic replay linked against the same
release library found the first rejection after 5,183 accepted actions, on
turn 36. Barbarian Builder 66 attempted to move to plot 127 with escort Slinger
36. The visible friendly Slinger 44 already occupied that plot's military
stacking layer. Navigation had checked only the Builder's entry.

With both escort members checked in observed navigation at
`2f3e1516cef7cdd1591e369faf39dbb2c7a2dae6`, the same isolated release match
completed with status 0. It accepted 7,387 actions in 50 rounds in 26.11 seconds
(282.94 actions/s). Player 0 won by Score. The final state had six cities and
66 units. This run includes the new outpost and village behavior.

After the space race and city-wide power refactors at
`ae9ec405c4abcd1ad6f0e0444f609eff54183851`, the same release workload completed
with status 0. It accepted 7,387 actions in 50 rounds in 26.90 seconds
(274.62 actions/s), with Player 0 winning by Score. This fixture exercises
early-game self-play.

After the capital and Palace changes at `9985ed761f37bd10972f3e0a200d635308bea2dc`,
the same isolated release workload completed with status 0. It accepted 7,590
actions in 50 rounds in 31.59 seconds (240.30 actions/s). Player 1 won by Score,
with six cities and 61 units on the final board. The Palace yields change the
match trajectory, so this timing measures the resulting workload as played.

With fractional movement at `48abc74b06737a4e349d09fb7752e43430aee67d`, the
same workload exited with status 2 after 28.74 seconds. The policy chose a
Stonehenge placement that failed the adjacent-Stone requirement at execution.
The CLI emitted no terminal outcome or accepted-action count. The pinned
diagnostic replay identified the choice after 7,181 accepted actions on turn
46. Russia attempted to build Stonehenge on plot 227 in city 3. Three adjacent
plots were undiscovered, and none of the adjacent plots contained Stone.

With placement confirmation at `8b52eb7eb4cb18be07becaa1145aefeb04c458cf`, the
same isolated release workload exited with status 2 after 23.06 seconds. A
diagnostic linked against the same release library found a tactical rejection
after 6,148 accepted actions on turn 39. Barbarian Slinger 31 attempted to
pillage a Stave Church on plot 276. The visible hostile Lavra was complete and
intact and had no buildings. Tactical choice discovery had generated possible
building names from the catalog. The changed action space also changes the
random policy's trajectory, so the replay reaches a different state.

After the policy effects and tactical target assessment at
`b0058fd0bb5015d42d2f319b3ec4c05d93400e31`, the pinned release workload
completed with status 0. It accepted 7,845 actions in 50 rounds in 31.23 seconds
(251.19 actions/s). Player 1 won by Score with six cities and 58 units on the
final board. A second run with the same binary and arguments except for omitting
`--civilizations` also completed. It accepted 7,960 actions in 50 rounds in
37.73 seconds (210.99 actions/s), with Player 1 winning by Score and seven cities
and 60 units on the final board. These are end-to-end timings of different match
trajectories.

At `f79c32e0447c4c99362ee60d9c88cc0b43ca066c`, the pinned named-roster replay
completed with 7,845 accepted actions in 50 rounds, 31.62 seconds and 248.07
actions/s. It had the same score winner, city count, and unit count as the
previous named-roster run. This checkpoint includes canonical building status,
centralized entity lifecycles, the turn checkpoints, and prepared movement and
acquisition. The single-run timings describe the workload as played.

After the ruleset, housing, and decision priority refactors at
`417ca6ce3e01764188966a09805d00a0ffa53c84`, both release replays completed
50 rounds. The named roster accepted 7,845 actions in 31.17 seconds
(251.70 actions/s). The default roster accepted 7,960 actions in 29.14 seconds
(273.18 actions/s). Both retained their prior score winner and terminal city
and unit counts. These single runs record workload completion and observed
throughput.

The same named-roster binary ran to a 150-round limit with `--turns 150`.
It accepted 25,370 actions in 147.16 seconds (172.40 actions/s) and exited
successfully. Player 1 won by Score with six cities and 110 units at the end.
The run overlapped the debug test suite. The release binary SHA-256 was
`475e29ba9f548aeb48b906aeef12dcf956b202dc8548571c1b189f5e4a24a506`.

## Late-game power queries

The `late_power_bench` example builds twelve cities in four power-plant regions
and settles real fuel payments for 180 units of demand. Its full dispatch covers
all twelve cities and gives an expedition speed of 30. Its partial dispatch
covers five cities with 81 units of power and gives a speed of 14. The example
checks the expected results and compares serialized state and RNG before and
after the read-only probes.

Measured runtime `ae9ec405c4abcd1ad6f0e0444f609eff54183851` with the example
from `cbb0289ab2d93c067cd0d494549901ba01fe4dd0` on an AMD EPYC 7642 and Rust
1.98.1. The following are medians of three optimized release runs with 20,000
iterations each. Setup and fuel settlement are outside the timed queries.

```sh
CARGO_INCREMENTAL=0 cargo build --locked --release --example late_power_bench
target/release/examples/late_power_bench 20000
```

| Dispatch | Expedition speed (µs) | Actor environment observation (µs) | Per-city power sweep (µs) |
| --- | ---: | ---: | ---: |
| Full | 5.116 | 9.945 | 8.535 |
| Partial | 27.153 | 10.283 | 33.685 |

With partial supply, seven cities miss the original-delivery fast path and each
query recalculates the actor's allocation. The batched actor observation does
that calculation once. The fixture isolates that cost from whole-match
throughput.

The expedition query now shares the first allocation it has to recalculate.
Rules-aware observations use the city power breakdown they already produce.
In an isolated repeat of the same three-run fixture with the batching patch,
the median expedition query was 3.590 µs for full supply and 4.805 µs for partial
supply. The partial query was 5.65× faster, with the same allocation, expedition
speed, serialized state and RNG.

A separate release check of the committed integration
`8dc3af19f49c0b94e9c5518993fb9c888290254f` ran 20,000 iterations per case. It
measured 4.426 µs for the full-supply expedition query and 5.272 µs for partial
supply. The per-city sweep remains a separate query workload.

The same 20,000-iteration release check at
`417ca6ce3e01764188966a09805d00a0ffa53c84` retained the expected allocations,
expedition speeds, serialized state and RNG. It measured 5.782 µs for the
full-supply expedition query and 4.983 µs for partial supply. The synthetic
fixture measures queries over a 12-city power network.


## Expanded rules integration

At `408aa178a0bdfa2d699c7e6cfbd4c2b558f89f78`, the named-roster fifty-round
release workload completed 7,845 actions in 30.42 seconds (257.91 actions/s).
Changing the first civilization to Māori exposed an offered ranged attack that
execution rejected after 6,649 accepted actions, on turn 43. Barbarian Archer
93 targeted City 5 across an obscured ray. That run exited with status 2 after
24.55 seconds and produced no completed-match summary.

At `e2cb9d18a105aef25b3fddd727f6b60ecd72347b`, discovery and execution use the
same actor-known line-of-sight evaluation. Known blocked rays are excluded,
and unresolved rays carry Unconfirmed availability. The captured attack is
excluded from selectable choices, while an explicit rejected submission
preserves the full serialized state and RNG. The diagnostic used the captured
Game with current rules because newer definitions change the snapshot rules
digest. It checks this action boundary only.

The isolated release build at that pin also includes prepared Airport airlifts,
bonus-resource harvesting and improvement removal, Kupe ocean placement,
ordinary Congress resolutions and seven scored competitions. Its binary SHA-256
was `939caa72135dbab5bb3a5a9aac0524d0f8832da94a9c2272a35634be160398e7`.

```sh
cargo build --locked --release --bin c6-sim
target/release/c6-sim --seed 1 --turns 50 --width 24 --height 16 --players 4 --civilizations rome,russia,korea,japan --city-states 2 --barbarians true --games 1 --benchmark --json
target/release/c6-sim --seed 1 --turns 50 --width 24 --height 16 --players 4 --civilizations maori,russia,korea,japan --city-states 2 --barbarians true --games 1 --benchmark --json
```

| Roster | Accepted actions | Seconds | Actions/s | Final cities | Final units |
| --- | ---: | ---: | ---: | ---: | ---: |
| Rome, Russia, Korea, Japan | 7,845 | 30.92 | 253.71 | 6 | 58 |
| Māori, Russia, Korea, Japan | 7,704 | 29.88 | 257.83 | 6 | 54 |

Both completed fifty rounds with Player 1 winning by Score and exit status 0.
These single runs overlapped debug tests. They include setup, policies,
observations, action queries and simulation. Focused integration tests exercise
Congress and late-game airlift mechanics. These early-game replay timings
measure their actual match trajectories and establish no late-game throughput.


The same committed source passed `cargo test --locked --all-targets` with
616 tests across 64 targets and zero failures. `cargo test --locked --doc`
completed with zero doctests, and `cargo clippy --locked --all-targets -- -D
warnings` passed. Each check used an explicit temporary export of the committed
build inputs and the shared Cargo target directory. Temporary exported sources
were removed on completion.


## Resource, movement and emergency integration

Measured source `0eacfb62cf004b79c7f20e1a3003edcf3ef33cf9` includes ordinary
resource additions and placement constraints, shared luxury availability and
agreement identity, mountain tunnels, typed attack methods, shared military
defeats and all ordinary armed emergencies. Snapshots use schema 13.
The isolated optimized binary SHA-256 was
`2ff4446300d56c14cda60cc0ea15de229d2750c098320d4a145b34dcd90c67b8`.

The preceding integration at `3c8fffc501182491b6f824b1617e61c0d7b32004`
passed 683 tests and failed one start-preservation test. Seed 9 generated Lake
Retba on a balanced starting ring. Its 150-round replay stopped after 56.21
seconds. The first rejection was Trader 107 moving from plot 157 to plot 180
on turn 71, after 11,557 accepted commands. The tile was visible, while its
owner's border-access facts were absent from the observation. The final source
reserves balanced start footprints during wonder generation and projects access
facts for owners of currently visible territory.

At `3520b9e12a2a4c6cedfe91bc7debd37fa8e18510`, all 687 tests and strict
Clippy passed. The longer replay then stopped after 58.45 seconds. A diagnostic
found city-state actor 4 issuing a conversion quest to player 3, who had no
religion, on turn 73 after 11,947 accepted actions. Final quest observations
publish issuer-owned eligible offers using the same prerequisites as execution.
Pending quests and completion records retain their existing lifecycle.

The final source passed `cargo test --locked --all-targets` with **692 tests
across 72 targets**, zero failures, and `cargo clippy --locked --all-targets --
-D warnings`. The doc-test command completed with zero doctests. Builds used
explicit temporary exports of committed inputs and the shared Cargo target,
with incremental compilation disabled. Exported sources were removed afterward.

```sh
cargo build --locked --release --bin c6-sim --example expansion_bench
target/release/c6-sim --seed 1 --turns 50 --width 24 --height 16 --players 4 --civilizations rome,russia,korea,japan --city-states 2 --barbarians true --games 1 --benchmark --json
target/release/c6-sim --seed 1 --turns 50 --width 24 --height 16 --players 4 --civilizations maori,russia,korea,japan --city-states 2 --barbarians true --games 1 --benchmark --json
target/release/c6-sim --seed 1 --turns 150 --width 24 --height 16 --players 4 --civilizations rome,russia,korea,japan --city-states 2 --barbarians true --games 1 --benchmark --json
target/release/examples/expansion_bench 200
```

| Roster | Rounds | Actions | Seconds | Actions/s | Score winner | Cities | Units |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Rome, Russia, Korea, Japan | 50 | 7,641 | 32.65 | 234.03 | 1 | 6 | 64 |
| Māori, Russia, Korea, Japan | 50 | 7,804 | 33.83 | 230.70 | 0 | 6 | 71 |
| Rome, Russia, Korea, Japan | 150 | 26,087 | 167.69 | 155.57 | 0 | 6 | 110 |

All three exited successfully. Timings include setup, policy selection,
observations, action discovery and simulation. They shared the host with debug
checks. Resource generation and legal-choice changes alter the match trajectories,
so these single runs measure the resulting workloads. Focused tests exercise
late-game air, emergency and resource-lease mechanics beyond these match states.

The query probe preserved serialized state and RNG for its read-only operations.
Values are microseconds per operation, with 200 iterations per case.

| Board | Added / total units | Frame | Compatibility decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 2,688.7 | 3,960.5 | 41.4 | 141.6 | 3,017.8 | 3,395.9 |
| 24×16 | 128 / 145 | 3,406.8 | 5,278.0 | 47.9 | 1,099.1 | 3,150.9 | 2,337.7 |
| 36×24 | 0 / 17 | 2,782.0 | 4,463.4 | 96.1 | 165.8 | 5,185.5 | 3,036.9 |
| 36×24 | 128 / 145 | 3,782.6 | 5,945.5 | 106.8 | 1,571.6 | 5,298.4 | 3,030.3 |

The frame avoids the compatibility pair's extra observation work. Whole-player
visibility refresh remains sensitive to army size. Snapshot/reload use fewer
timed calls inside the probe. These fixtures provide neither complete-gameplay
coverage nor a late-game throughput estimate.

## Installed building definitions and air encounter integration

Measured source `16da99465bb9289b8b3708a827c74c2db4b8801c` includes
authoritative installed building effects, Ordu training, Navigation School,
Grand Bazaar, Sukiennice, replacement-family envoy yields, typed XP opponents
and separate ground AA, fighter interception and direct patrol encounters.
Snapshots remain schema 13 and now require mechanics fingerprint revision 3.
The optimized binary SHA-256 was
`7484de8d15bda1bc0969cc51bc85caeb803002cbe985e961ede70ad9ce85c162`.

The committed source passed `cargo test --locked --all-targets` with **746
tests across 80 targets**, zero failures and zero ignored tests. The doc-test
command completed with zero doctests, and
`cargo clippy --locked --all-targets -- -D warnings` passed. Checks used
temporary exports of explicit committed build inputs, the shared Cargo target,
disabled incremental compilation and development debug information, and removed
the temporary sources on completion.

```sh
cargo build --locked --release --bin c6-sim --example expansion_bench
target/release/c6-sim --seed 1 --turns 50 --width 24 --height 16 --players 4 --civilizations rome,russia,korea,japan --city-states 2 --barbarians true --games 1 --benchmark --json
target/release/c6-sim --seed 1 --turns 50 --width 24 --height 16 --players 4 --civilizations maori,russia,korea,japan --city-states 2 --barbarians true --games 1 --benchmark --json
target/release/c6-sim --seed 1 --turns 150 --width 24 --height 16 --players 4 --civilizations rome,russia,korea,japan --city-states 2 --barbarians true --games 1 --benchmark --json
target/release/c6-sim --seed 1 --turns 100 --width 24 --height 16 --players 4 --civilizations mongolia,portugal,ottoman,poland --city-states 2 --barbarians true --games 1 --benchmark --json
target/release/examples/expansion_bench 200
```

| Roster | Rounds | Actions | Seconds | Actions/s | Score winner | Cities | Units |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Rome, Russia, Korea, Japan | 50 | 7,641 | 31.14 | 245.34 | 1 | 6 | 64 |
| Māori, Russia, Korea, Japan | 50 | 7,804 | 31.33 | 249.05 | 0 | 6 | 71 |
| Rome, Russia, Korea, Japan | 150 | 26,087 | 152.41 | 171.16 | 0 | 6 | 110 |
| Mongolia, Portugal, Ottomans, Poland | 100 | 16,506 | 79.89 | 206.60 | 0 | 6 | 102 |

All four exited successfully. These single samples include setup, policy
selection, observations, action discovery and simulation, and overlapped debug
checks. The repeated rosters retained their preceding action counts, winners,
city counts and unit counts. This is regression evidence for those trajectories; it establishes
neither a controlled speedup nor complete late-game coverage. Focused tests
exercise the new building and air mechanics beyond these replay states.

The read-only query probe preserved serialized state and RNG. Values are
microseconds per operation, with 200 iterations per case.

| Board | Added / total units | Frame | Compatibility decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 2,620.0 | 3,826.0 | 44.9 | 141.9 | 2,968.1 | 3,189.2 |
| 24×16 | 128 / 145 | 3,492.7 | 5,280.9 | 48.1 | 1,101.6 | 3,073.8 | 2,417.6 |
| 36×24 | 0 / 17 | 2,876.2 | 4,248.4 | 102.9 | 161.7 | 5,092.3 | 3,198.7 |
| 36×24 | 128 / 145 | 3,804.5 | 5,676.0 | 109.5 | 1,655.5 | 5,197.6 | 3,092.0 |

Snapshot and reload use fewer timed calls inside the probe. These measurements
support keeping shared decision-frame work and avoiding persistent query caches
without a measured need. Whole-player visibility refresh remains sensitive to
army size.

## Strategic bombing, escort and civilization integration

Measured source `bc14cbe34f0bbfabe4fd7f829ef9505d32d5b52b` includes prepared
strategic pillage and aircraft evacuation, Keshig/Jong escort capabilities,
Polish culture bombs and conversion consequences, Cyrus penalty interpretation,
and live installed Marae/ordinary building tourism. Schema 13 requires mechanics
revision 4. The optimized binary SHA-256 was
`c2b012a02c9a5f6c7fa2e88b0fad3d3c1a0e874e66bd37b03bab2cb0223c57dc`.

`cargo test --locked --all-targets` passed **788 tests across 85 targets**, with
zero failures or ignored tests. `cargo test --locked --doc` passed with zero
doctests. `cargo clippy --locked --all-targets -- -D warnings` passed. Checks
used temporary exports of explicit committed inputs and the shared Cargo target,
with `CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0` and
`RUSTFLAGS='-C metadata=c6sim-final-bc14cbe34f0b'`. The distinct crate metadata
prevents Cargo from reusing another off-tree candidate's package artifacts.
Temporary sources were removed after the checks.

The build and four replay commands match the preceding section, followed by
`target/release/examples/expansion_bench 200`. Release compilation used
`CARGO_INCREMENTAL=0` and
`RUSTFLAGS='-C metadata=c6sim-release-bc14cbe34f0b'` with the same shared target.

| Roster | Rounds | Actions | Seconds | Actions/s | Score winner | Cities | Units |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Rome, Russia, Korea, Japan | 50 | 7,641 | 31.48 | 242.70 | 1 | 6 | 64 |
| Māori, Russia, Korea, Japan | 50 | 7,804 | 31.89 | 244.70 | 0 | 6 | 71 |
| Rome, Russia, Korea, Japan | 150 | 26,047 | 154.87 | 168.18 | 0 | 6 | 110 |
| Mongolia, Portugal, Ottomans, Poland | 100 | 16,506 | 81.46 | 202.64 | 0 | 6 | 102 |

All four exited successfully. The longer Rome roster has a different action
count from the preceding revision; these samples measure their actual match
trajectories. Timings include setup, policies, observations, action discovery
and simulation, and overlap debug checks. They do not establish a controlled
performance change or late-game air throughput. Focused tests exercise the new
air, feature tourism, religious conversion and escort transitions directly.

The query probe preserved serialized state and RNG. Values are microseconds
per operation, with 200 iterations per case; snapshot/reload use fewer calls.

| Board | Added / total units | Frame | Compatibility decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 2,700.5 | 3,936.6 | 41.2 | 138.3 | 3,004.4 | 3,229.3 |
| 24×16 | 128 / 145 | 3,601.0 | 5,340.6 | 49.5 | 1,102.6 | 3,092.0 | 2,426.5 |
| 36×24 | 0 / 17 | 2,973.5 | 4,425.5 | 98.4 | 159.9 | 5,199.4 | 3,188.6 |
| 36×24 | 128 / 145 | 3,883.2 | 6,018.1 | 111.1 | 1,521.1 | 5,327.4 | 3,400.8 |

Escort changes reconcile only affected participants, without persistent bonus
caches or a global per-command scan. These fixtures support the existing shared
decision frame; visibility refresh remains sensitive to army size.

## District and unit integration

Final measured source `d9611596fc404951b06259a36e2ee70b1adae9e1` includes
Domrey capabilities and land/sea ZOC projection, Cothon recovery, Lavra
expenditure growth, Thành Flight tourism and Nkisi work yields. It also shares
bounded founding permission and recipient-owned offer response grants between
discovery and admission. Schema 13 now requires mechanics revision 6. Optimized
binary SHA-256:
`83733e6ab1450365bf9b67df00e97713a02be6803371bd36a6a4f2b4cc671bae`.

The initial combined source `27d736eaf43e2834054b8b7f50f6d5e444327642`
passed 827 tests and strict Clippy but failed two release trajectories. The
Mongolia/Portugal/Ottomans/Poland case stopped after 52.09 seconds: on turn 72,
Player 3 tried to found with Settler 88 at plot 181 after 11,883 accepted actions.
An undiscovered city at distance three on the same landmass blocked execution,
while discovery had advertised the order. The new four-civilization case below
stopped after 26.53 seconds: on turn 45, Player 0 rejected offer 1 after 6,993
accepted actions. Receipt was known, but admission required reciprocal map
contact. Final permission and response-grant projections address these specific
disagreements without revealing hidden city records or modifying the supplied policies.
The original failing commands and seeds remain reproducible at that source pin.

Final checks passed: **840 tests across 92 targets**, zero failures and zero
ignored tests; zero doctests; strict all-target Clippy. Commands were
`cargo test --locked --all-targets`, `cargo test --locked --doc` and
`cargo clippy --locked --all-targets -- -D warnings`. Temporary exports of
committed inputs used the shared Cargo target, `CARGO_INCREMENTAL=0`,
`CARGO_PROFILE_DEV_DEBUG=0` and
`RUSTFLAGS='-C metadata=c6sim-final-d9611596fc40'`. Exported sources were removed
after completion.

Release build and the four earlier roster commands retain their arguments.
Release compilation used `RUSTFLAGS='-C metadata=c6sim-release-d9611596fc40'`
and `CARGO_INCREMENTAL=0`. An additional full 100-round case was run:

```sh
target/release/c6-sim --seed 1 --turns 100 --width 24 --height 16 --players 4 --civilizations khmer,phoenicia,vietnam,kongo --city-states 2 --barbarians true --games 1 --benchmark --json
target/release/examples/expansion_bench 200
```

| Roster | Rounds | Actions | Seconds | Actions/s | Score winner | Cities | Units |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Rome, Russia, Korea, Japan | 50 | 7,641 | 31.19 | 244.95 | 1 | 6 | 64 |
| Māori, Russia, Korea, Japan | 50 | 7,805 | 31.67 | 246.46 | 0 | 6 | 71 |
| Rome, Russia, Korea, Japan | 150 | 26,047 | 152.54 | 170.76 | 0 | 6 | 110 |
| Mongolia, Portugal, Ottomans, Poland | 100 | 17,026 | 83.43 | 204.07 | 3 | 8 | 75 |
| Khmer, Phoenicia, Vietnam, Kongo | 100 | 17,468 | 87.64 | 199.32 | 3 | 8 | 79 |

All five exited successfully. The Mongolia roster ended with eight player
records. Changed rules and legal
choices alter trajectories; these samples establish no controlled speedup.
Elapsed times include setup, policies, observations, action discovery and
simulation, with debug checks sharing the host. Focused tests exercise late-game
Great Works, tourism, activation, recovery and expenditure boundaries beyond
the replay states. These runs do not prove full-gameplay coverage or late-game
throughput.

Read-only query operations preserved serialized state and RNG; visibility
refresh also preserved RNG. Values are microseconds per operation, with 200
iterations per case and fewer snapshot/reload calls.

| Board | Added / total units | Frame | Compatibility decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 2,846.6 | 3,924.8 | 40.5 | 140.0 | 2,991.2 | 3,251.6 |
| 24×16 | 128 / 145 | 3,556.8 | 5,507.9 | 50.1 | 1,095.6 | 3,091.0 | 2,455.0 |
| 36×24 | 0 / 17 | 2,965.8 | 4,340.8 | 94.1 | 170.1 | 5,257.8 | 3,187.9 |
| 36×24 | 128 / 145 | 3,784.5 | 5,814.3 | 108.7 | 1,494.1 | 5,341.3 | 3,124.8 |

Founding permission iterates the owner's unit roster. Separate-landmass spacing
floods topology only for distance-three candidates and retains no derived cache.
Thành conversion reuses the existing district tourism pass.


## Formation orders and bounded trade selection

Measured production source `8b26f0721ca488ecfd8e853cece431276fc652e3`
includes complete unit-order identity and formation recruitment, Dockyard
instruction/loyalty, Hussar retreat, Sea Dog prizes, blocked-order quote pruning
and bounded current route menus. Snapshot schema 14 requires mechanics revision 8.
Optimized CLI SHA-256:
`9b034d12fcd46a74d55c605a701c0b07a9633f4f6ec5ce1c74bcf92022c03514`.

Final checks passed: **890 tests across 97 targets**, zero failures or ignored
tests; zero doctests; strict all-target Clippy. Commands were
`cargo test --locked --all-targets`, `cargo test --locked --doc` and
`cargo clippy --locked --all-targets -- -D warnings`. Temporary committed-input
exports shared the Cargo target with `CARGO_INCREMENTAL=0`,
`CARGO_PROFILE_DEV_DEBUG=0` and
`RUSTFLAGS='-C metadata=c6sim-final-8b26f0721ca4'`.
The release build used `cargo build --locked --release --bin c6-sim --example expansion_bench`
and `RUSTFLAGS='-C metadata=c6sim-release-8b26f0721ca4'`.
Unique metadata prevents freshness collisions between different exported candidates.

The initial production source
`c8dfa03ad73feda4f6cf22dd6bc4f83b7ca03ba2` failed all-target compilation on one
unmigrated test fixture (`PendingUnitGrant.kind`); the test-only correction
`e340049cd267f17539ae34c97123b8dae491d5e0` passed 881 tests, doctests and Clippy.
Those pins have identical production inputs. Its CLI SHA-256 was
`9c97f848dd4a4e3330ab4135b22593a07a73373908b91bd770ccb018b4751abb`.
Five earlier replay rosters passed at that production source, but the new
England/Zulu/Poland/Mongolia case failed on turn 94 after 15,437 accepted
commands: Player 2's Trader 134 tried to establish a route to removed City 7.
The remembered former-owned city remained in fog, and discovery advertised an
order whose endpoint admission rejected it. The final shared bounded menu
omits that invalid order while preserving historical map memory. The seed,
command and original source retain this reproducible failure; the policy does
not filter or retry rejected commands.

The six final commands use seed 1, 24×16, four majors, two city-states,
barbarians enabled, one game, `--benchmark --json`, with the rosters and turn
limits below. The new command and read-only probe are:

```sh
target/release/c6-sim --seed 1 --turns 100 --width 24 --height 16 --players 4 --civilizations england,zulu,poland,mongolia --city-states 2 --barbarians true --games 1 --benchmark --json
target/release/examples/expansion_bench 200
```

| Roster | Rounds | Actions | Seconds | Actions/s | Score winner | Cities | Units |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Rome, Russia, Korea, Japan | 50 | 7,641 | 33.63 | 227.23 | 1 | 6 | 64 |
| Māori, Russia, Korea, Japan | 50 | 7,805 | 33.98 | 229.67 | 0 | 6 | 71 |
| Rome, Russia, Korea, Japan | 150 | 26,047 | 163.00 | 159.80 | 0 | 6 | 110 |
| Mongolia, Portugal, Ottomans, Poland | 100 | 17,232 | 94.14 | 183.05 | 3 | 8 | 78 |
| Khmer, Phoenicia, Vietnam, Kongo | 100 | 17,375 | 96.06 | 180.87 | 2 | 8 | 91 |
| England, Zulu, Poland, Mongolia | 100 | 17,010 | 92.06 | 184.76 | 3 | 8 | 77 |

All six exited successfully at their complete requested limits. These are
single shared-host timing samples, including setup, policies, observation,
action discovery and simulation. Debug checks overlapped parts of the batch.
Different legal choices change trajectories; this is not controlled performance
comparison, full official-rule coverage or late-game formation throughput.

A focused paired query probe with 100 iterations, before and after pruning
purchase prices for blocked formation orders, kept legal counts 37/132/37/149.
Frame times changed 3,613→3,075, 4,578→3,949, 3,900→3,276 and
4,784→4,226 microseconds in the four fixtures. This uncontrolled sample
motivates avoiding unnecessary price projection; it establishes no general
speedup. Rejection facts and per-order investments remain available.

The final 200-iteration query probe preserved serialized state and RNG; visibility
refresh also preserved RNG. Snapshot/reload use fewer calls. Microseconds per
operation:

| Board | Added / total units | Frame | Compatibility decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3,081.3 | 4,552.4 | 41.8 | 137.0 | 3,102.3 | 2,608.6 |
| 24×16 | 128 / 145 | 4,065.4 | 5,989.8 | 52.5 | 1,066.6 | 3,234.1 | 2,617.0 |
| 36×24 | 0 / 17 | 3,547.4 | 5,282.7 | 104.1 | 160.7 | 5,197.1 | 3,227.8 |
| 36×24 | 128 / 145 | 4,340.2 | 6,585.7 | 112.0 | 1,490.1 | 5,303.2 | 3,271.8 |

Current route projection batches known destination IDs and capacity once per
menu, then iterates the owner's unit roster. Formation quote pruning and route
menus add no persistent derived cache.


## Explicit attack choices and contextual unit capabilities

Measured source `c9ce91d843ab4efc4de67ec981b237f09eba5669` includes
`113a3ae` directional movement/Redcoat landing, `9da4036` shared installed
Tagma support, and `45426a1` explicit installed attack modes and prepared
encounter methods. Schema 14 requires mechanics revision 9. Optimized CLI
SHA-256:
`6f734f12979cad1e3ec9da5c99041e906e28866bca3cf490c8b0ca175e0886b9`.
Compiler: rustc 1.98.1 (`48a229cea`, LLVM 22.1.8); Linux 6.8.0-31-generic
x86_64; 12-vCPU KVM guest exposing AMD EPYC 7642.

Final validation passed **913 tests across 100 targets**, zero failures and
zero ignored tests; zero doctests; strict all-target Clippy. Commands:

```sh
cargo test --locked --all-targets
cargo test --locked --doc
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked --release --bin c6-sim --example expansion_bench
```

Temporary committed-input exports shared the Cargo target and were removed
after completion. All builds disabled incremental compilation. Debug validation
used `CARGO_PROFILE_DEV_DEBUG=0` and
`RUSTFLAGS='-C metadata=c6sim-final-c9ce91d843ab'`; release used
`RUSTFLAGS='-C metadata=c6sim-release-c9ce91d843ab'`.

All seven replay commands use seed 1, 24×16, four majors, two city-states,
barbarians enabled, one game and `--benchmark --json`; rosters and turn limits
are below. The added command was:

```sh
target/release/c6-sim --seed 1 --turns 100 --width 24 --height 16 --players 4 --civilizations persia,byzantium,england,rome --city-states 2 --barbarians true --games 1 --benchmark --json
target/release/examples/expansion_bench 200
```

| Roster | Rounds | Actions | Seconds | Actions/s | Score winner | Cities | Units |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Rome, Russia, Korea, Japan | 50 | 7,641 | 33.53 | 227.91 | 1 | 6 | 64 |
| Māori, Russia, Korea, Japan | 50 | 7,805 | 34.37 | 227.11 | 0 | 6 | 71 |
| Rome, Russia, Korea, Japan | 150 | 26,047 | 161.29 | 161.49 | 0 | 6 | 110 |
| Mongolia, Portugal, Ottomans, Poland | 100 | 16,915 | 88.22 | 191.73 | 0 | 6 | 82 |
| Khmer, Phoenicia, Vietnam, Kongo | 100 | 17,042 | 93.11 | 183.03 | 2 | 7 | 91 |
| England, Zulu, Poland, Mongolia | 100 | 17,342 | 93.95 | 184.58 | 2 | 7 | 91 |
| Persia, Byzantium, England, Rome | 100 | 17,477 | 94.87 | 184.21 | 0 | 8 | 81 |

All seven exited successfully at the requested limits. These are single timing
samples of complete arena trajectories; earlier cases overlapped debug checks.
Changed available choices alter action counts and outcomes. They establish no
controlled speedup, exact official-rule behavior or late-game GDR throughput.
Focused tests exercise both hybrid attack modes, support and retaliation,
wall/capture effects, landing and escorts, aura recipient eligibility and
military/theological encounters directly.

The final query probe preserved serialized state and RNG; visibility refresh
also preserved RNG. Values are microseconds per operation, 200 iterations per
case with fewer snapshot/reload calls. Legal counts remain 37/132/37/149.

| Board | Added / total units | Frame | Compatibility decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3,188.9 | 4,556.2 | 42.0 | 138.1 | 3,112.4 | 2,581.0 |
| 24×16 | 128 / 145 | 4,021.6 | 6,079.3 | 51.0 | 1,094.7 | 3,220.5 | 2,518.5 |
| 36×24 | 0 / 17 | 3,397.8 | 5,228.9 | 100.2 | 165.0 | 5,268.3 | 3,273.2 |
| 36×24 | 128 / 145 | 4,195.0 | 6,414.4 | 110.9 | 1,482.8 | 5,805.4 | 3,249.7 |

Attack-mode enumeration is bounded by installed declarations, which reject
duplicates. Aura evaluation scans the recipient owner's unit roster and adds
no stored bonus or persistent cache. Movement projects directional prices once
with other owner-known capabilities. These fixtures do not measure dense
late-game aura networks or every official rule.


## Charged work, improvements and joint-war contract

Measured source `fa0dc176c7f643c1a9026d612355102301093846` includes shared
borrowed worker preparation, military capability inheritance, Seasteads and
installed adjacency/base Tourism, permanent Ski Resorts, and participant-owned
joint-war grants. Schema 15 requires mechanics revision 11. Optimized CLI SHA-256:
`c81f4deeeb64c2699a0fb185a06585069fa4f968d9b34b0ba91bdc38d061264e`.
The compiler/host remain rustc 1.98.1, LLVM 22.1.8, Linux 6.8.0-31-generic
x86_64 and the 12-vCPU AMD EPYC 7642 KVM guest.

Final checks passed **949 tests across 105 targets**, zero failures and ignored
tests; zero doctests; strict all-target Clippy. Commands:

```sh
cargo test --locked --all-targets
cargo test --locked --doc
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked --release --bin c6-sim --example expansion_bench --example worker_query_bench
```

Committed-input temporary exports shared the Cargo target and were removed
after completion. Builds used `CARGO_INCREMENTAL=0`; debug validation also used
`CARGO_PROFILE_DEV_DEBUG=0`. Metadata flags were
`RUSTFLAGS='-C metadata=c6sim-final-fa0dc176c7f6'` and
`RUSTFLAGS='-C metadata=c6sim-release-fa0dc176c7f6'` respectively.

Initial integrated source `add6c9ba9da873754f9d26aafcf087248deb381f`
passed 940 tests across 104 targets, doctests and strict Clippy. Its CLI SHA-256
was `bb8126df774df840fc03021dfa01fc3cc699386a52d1839c7ab57016d71c6b49`.
Both 50-round cases passed, but the Rome 150-round case failed after 131.81
seconds: on turn 132, Player 0 proposed to Player 3 a joint war against Player 5
with Protectorate casus after 22,298 accepted actions. Player 5 was a known
visible identity, while the proposer's diplomatic contacts were only Players 3
and 6. Admission rejected the advertised conditional order for missing contact
or treaty eligibility. Remaining cases and probes were not reached in that batch.
The full CLI seed/configuration and that source pin reproduce the failure.

The final projection consumes participant-owned commitments from the same
assessment as admission, rather than interpreting known identity as contact.
It preserves existing-war commitments without map contact, and defers recipient
private eligibility to consent. The actual captured command remains atomically
invalid and is absent from the candidate menu. Policies neither filter nor retry
failed commands. A separate old free-removal test fixture now retains one
military charge, as required; free removal spends no charge.

All seven final replay cases use seed 1, 24×16, four majors, two city-states,
barbarians enabled, one game and `--benchmark --json`, retaining the rosters and
limits below. Both probes ran after the complete replay batch:

```sh
target/release/examples/expansion_bench 200
target/release/examples/worker_query_bench 100
```

| Roster | Rounds | Actions | Seconds | Actions/s | Score winner | Cities | Units |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Rome, Russia, Korea, Japan | 50 | 7,580 | 32.51 | 233.18 | 0 | 6 | 81 |
| Māori, Russia, Korea, Japan | 50 | 7,784 | 33.26 | 234.04 | 0 | 6 | 69 |
| Rome, Russia, Korea, Japan | 150 | 25,573 | 158.14 | 161.71 | 2 | 6 | 126 |
| Mongolia, Portugal, Ottomans, Poland | 100 | 17,148 | 86.87 | 197.40 | 0 | 6 | 79 |
| Khmer, Phoenicia, Vietnam, Kongo | 100 | 17,422 | 90.30 | 192.94 | 2 | 7 | 92 |
| England, Zulu, Poland, Mongolia | 100 | 16,724 | 83.79 | 199.60 | 2 | 6 | 84 |
| Persia, Byzantium, England, Rome | 100 | 17,477 | 91.47 | 191.08 | 0 | 8 | 81 |

All seven exited successfully at the requested limits. The long Rome case had
eight player records, including dynamically created NPC state. These are single
shared-host timings; earlier cases overlapped debug checks. Changed choices
change trajectories, so these establish no controlled speedup or complete
original-game behavior. Focused tests directly exercise late Ski/Seastead,
worker inheritance, work permissions, charge exhaustion, adjacency and treaty
boundaries beyond the replay states.

The army query probe preserved serialized state and RNG; visibility refresh also
preserved RNG. Microseconds per operation, 200 iterations per case and fewer
snapshot/reload calls; legal counts 37/132/37/149:

| Board | Added / total units | Frame | Compatibility decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3,113.5 | 4,562.5 | 41.7 | 142.5 | 3,527.0 | 3,293.6 |
| 24×16 | 128 / 145 | 3,919.5 | 5,536.6 | 59.7 | 1,089.1 | 3,263.6 | 2,661.6 |
| 36×24 | 0 / 17 | 3,331.0 | 4,995.3 | 105.7 | 161.9 | 5,383.0 | 3,429.0 |
| 36×24 | 128 / 145 | 4,094.3 | 5,966.8 | 112.4 | 1,485.6 | 5,441.2 | 3,334.8 |

The new worker probe starts with stock generation and a legal founding, then
prepares a validated synthetic radius-three land workload. It grants all
research, cleans and claims unprotected sites, and places charged Builders on
distinct plots. It is not a reachable economic trajectory, a full-turn workload,
or a marine/mountain construction benchmark. Every advertised construction
choice validates. Deterministic choices and full Game/snapshot/RNG purity are
checked outside timed loops; setup and serialization checks are not timed.

Microseconds per operation, 100 iterations plus three warmups:

| Builders | Total units | Builders with choices | Construction choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 9,629.4 | 2,190.8 | — |
| 8 | 11 | 8 | 149 | 11,013.3 | 3,400.9 | 0.867 |
| 24 | 27 | 24 | 448 | 13,311.1 | 4,837.9 | 1.074 |

Order preparation borrows local inputs; it does not rebuild an observation.
Frame projection reuses its observation and separates work sites from ordinary
construction sites, without projecting construction for religious or military-only
workers. Empty adjacency declarations return before neighborhood traversal.
These samples demonstrate the implemented workload and its limits, not a
before/after optimization claim. At that checkpoint, activity/rest, neutral
infrastructure and friendly foreign territory remained open coverage tasks.


## Activation activity, diplomatic territory and neutral infrastructure

Source `dff84825c74e912481d34ae3afc5608278409009` combines authoritative
activation activity, explicit ordinary-fortification permission, shared diplomatic
territory, usable neutral airfields and current local tile-purchase permissions.
Schema 16 requires mechanics revision 13. Full validation passed **982 tests
across 109 targets**, zero failures and ignored tests; zero doctests; strict
all-target Clippy. Commands remain `cargo test --locked --all-targets`,
`cargo test --locked --doc` and
`cargo clippy --locked --all-targets -- -D warnings`.

A subsequent architecture review found one avoidable traversal in neutral base
discovery: the observed-unit blocker check ran before the intact-Airstrip test.
Final production source `b745cc0293c3078cfb5ed3ad942b44218489bc91` changes only
`src/air.rs` and one regression fixture relative to that validated production
input. It reorders those pure predicates and discovers remembered bases lazily
inside ready Fighter Patrol queries. Candidate order and command contents are
preserved. No intact strip means no per-tile blocker scan; no ready Fighter means
no base discovery in `action_options`. Rebase permissions still batch occupancy
and candidate access. No persistent index, cache or additional authoritative
access state was introduced. Global reconciliation's repeated access checks need
a representative occupied-neutral-airfield workload before further optimization.

That final source passed **61 focused tests across six targets**, zero failures
and ignored tests; zero doctests; strict all-target Clippy. Focused command:

```sh
cargo test --locked --test neutral_airstrips --test air --test air_pillage --test tile_purchase_contract --test action_spaces --test city_economy
```

The large-memory regression retains 10,000 neutral remembered tiles and 100
observed peaceful units with an exhausted patrolling Fighter. ReturnToBase,
action families, observation and RNG remain unchanged with the rebase permission
domain omitted. This is a semantic regression and static traversal bound, not a
timed speedup claim.

Checks used committed-input temporary exports, shared Cargo output,
`CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0`, and per-pin metadata:
`-C metadata=c6sim-final-dff84825c74e` and
`-C metadata=c6sim-final-b745cc0293c3`. Exports were removed after completion.
The measured host remains rustc 1.98.1 / LLVM 22.1.8,
Linux 6.8.0-31-generic x86_64, 12-vCPU AMD EPYC 7642 KVM guest.

The initial integration required fixture migrations: a rules-aware Fort query,
actual Move before Skip in the rest test, ordinary home healing of 15 HP rather
than 20, and Airstrip removal evacuation when a capital slot is available.
Source `7ffcfae436e107555d2774f671ed3e045c17a641` passed 979 tests across 108
targets, doctests and strict Clippy before the purchase-menu fix.

Release source `0fb7584e29ac2a0ee11bf2541bbf845e013ac598`, with identical
production inputs to `7ffcfae`, passed the first six replay cases but failed the
Persia/Byzantium/England/Rome case on turn 95 after 16,102 accepted commands.
Player 3 tried to buy plot 179 for city 6: the known tile was unowned, but unseen
current ownership had changed to Player 0. Admission rejected the advertised
conditional command. The complete requested configuration below reproduces that
failure; the binary SHA-256 was
`f27217ac3cb426faf0e6b21c7408936cfdae8439acb8009e48df5a31b2e65b59`.
Both query probes were not reached in that failed batch.

The fix shares one prepared purchase assessment across current bounded
permissions, admission and execution. The actual captured command is absent from
the candidate menu; all 17 purchases offered in the captured state validate.
Historical map knowledge remains unchanged and permission reveals no hidden
owner or blocking reason. Policies do not filter, retry or silently ignore
rejected commands. Purchase prices retain their documented approximation.


All seven replay cases at `dff8482` completed at their requested limits. CLI
SHA-256: `36201c6a9e0a0dfecf9be0ff29811683ece477fd73e9f83cd5e86be39f90dbd8`.
Build used `RUSTFLAGS='-C metadata=c6sim-release-dff84825c74e'`,
`CARGO_INCREMENTAL=0` and:

```sh
cargo build --locked --release --bin c6-sim --example expansion_bench --example worker_query_bench
```

Each run used seed 1, 24×16, four majors, two city-states, barbarians enabled,
one game, `--benchmark --json`. Change only the roster and round limit in this
reproduction command to select each table row:

```sh
target/release/c6-sim --seed 1 --turns 100 --width 24 --height 16 --players 4 --civilizations persia,byzantium,england,rome --city-states 2 --barbarians true --games 1 --benchmark --json
```

| Roster | Rounds | Actions | Seconds | Actions/s | Score winner | Cities | Units |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Rome, Russia, Korea, Japan | 50 | 7,524 | 32.63 | 230.57 | 0 | 6 | 61 |
| Māori, Russia, Korea, Japan | 50 | 7,721 | 32.99 | 234.01 | 1 | 6 | 69 |
| Rome, Russia, Korea, Japan | 150 | 25,178 | 153.69 | 163.82 | 0 | 6 | 100 |
| Mongolia, Portugal, Ottomans, Poland | 100 | 17,182 | 89.27 | 192.46 | 3 | 8 | 84 |
| Khmer, Phoenicia, Vietnam, Kongo | 100 | 17,186 | 90.77 | 189.33 | 0 | 7 | 84 |
| England, Zulu, Poland, Mongolia | 100 | 17,459 | 93.39 | 186.94 | 3 | 8 | 82 |
| Persia, Byzantium, England, Rome | 100 | 16,729 | 83.09 | 201.35 | 0 | 6 | 93 |

The long Rome case included eight player records after dynamic NPC creation;
other cases had seven. These single shared-host timings include setup, policies,
observations, menus and simulation, and overlapped debug validation for earlier
cases. Changed choice sets also change trajectories, so the table establishes no
controlled speedup or complete official gameplay coverage. Focused fixtures
exercise allied/suzerain upgrades and recovery, activity and repair ordering,
neutral-base capacity/access/evacuation and hidden-state permission boundaries
beyond the states reached by random self-play.


After the traversal-only correction, optimized source `b745cc0` repeated the
complete Persia/Byzantium/England/Rome 100-round case and both query probes.
Build metadata was `-C metadata=c6sim-release-b745cc0293c3`; the build command
and configuration above were unchanged. Final CLI SHA-256:
`bec7af6b32dc3e354aa4c29abb01ef189c8e675e870ef5d6f809b3f178348f4e`.
The replay passed in 82.39 seconds (203.05 actions/s), with the same 16,729 actions and full CLI game-result summary as `dff8482`: player 0 Score victory,
six cities, 93 units and seven players. This comparison covers the reported
summary; a command-by-command trace or full endpoint-state differential was not
recorded. The pure predicate reordering and lazy initialization preserve command
candidate order by construction, with focused semantic regressions above.

Both versions completed the army (`200` iterations) and worker (`100`
iterations) probes after their replay checks:

```sh
target/release/examples/expansion_bench 200
target/release/examples/worker_query_bench 100
```

The final army probe preserved serialized state and RNG; visibility refresh also
preserved RNG. Microseconds per operation, 200 iterations per query and fewer
snapshot/reload calls; legal counts remain 37/132/37/149:

| Board | Added / total units | Frame | Compatibility decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3,115.5 | 4,481.4 | 42.0 | 143.0 | 3,259.0 | 2,922.2 |
| 24×16 | 128 / 145 | 3,805.0 | 5,655.6 | 50.8 | 1,079.2 | 3,325.9 | 2,600.6 |
| 36×24 | 0 / 17 | 3,471.2 | 5,065.3 | 97.6 | 164.6 | 5,438.8 | 3,514.1 |
| 36×24 | 128 / 145 | 4,044.6 | 6,186.6 | 109.6 | 1,527.4 | 5,498.3 | 3,466.3 |

The final worker probe retains the previously described synthetic land-work
fixture and its limits: all research granted, charged Builders on prepared local
sites, not a reachable economy, marine/mountain construction, full-turn work or
dense late-game airfield network. Every offered construction choice validates;
query determinism, Game/snapshot/RNG purity and validation are checked outside
the timed loops. Microseconds per operation, 100 iterations plus three warmups:

| Builders | Total units | Builders with choices | Construction choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 10,756.8 | 2,329.3 | — |
| 8 | 11 | 8 | 149 | 11,025.6 | 3,352.0 | 0.955 |
| 24 | 27 | 24 | 448 | 12,551.3 | 4,751.0 | 0.921 |

Order validation continues to borrow local inputs without rebuilding an
observation. All timings are single shared-host observations, not controlled
before/after measurements. Standard-game gaps and optional-mode limitations
remain explicit in [coverage](coverage.md) and the
[next ordinary features](civilization-gaps.md#next-confirmed-ordinary-features).


## Feature removal, Engineer harvesting and Rainforest Lumber Mills

Production source `46e3cc7db6182e0257263bfcb93fac07275825f9` includes
`64a76fd` retained Rainforest Lumber Mills, `55a8cef` explicit installed
bonus-resource harvesting permission, and `329f531` feature-removal gates,
typed Food/Production credits and destructive-placement effects. Schema 16
requires mechanics revision 14. These rules are independently authored from
memory and public documentation; numerical/profile limits remain in
[feature removal](feature-removal.md), [harvesting](resource-harvesting.md) and
[lumber mills](lumber-mills.md).

Final validation at `30d79e3e50fdd0c23386046dece78cf3b217f373` passed
**1,002 tests across 112 targets**, zero failures and ignored tests; zero
doctests; strict all-target Clippy. Its production inputs (`src`, Cargo inputs,
examples) are byte-identical to the measured `46e3cc7`. Only documentation and a
wonder test fixture changed: `660f97c` grants Mining alongside Masonry before
building on Woods, and checks exactly one deforestation increment. The first
`--all-targets --no-fail-fast` run at `46e3cc7` passed 1,001 tests and failed that
one old fixture; doctests and Clippy were not reached by that failed script.
The corrected fixture independently passed all eight engine tests before final
full validation. Production gates were retained.

```sh
cargo test --locked --all-targets
cargo test --locked --doc
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked --release --bin c6-sim --example expansion_bench --example worker_query_bench
```

Checks used selective committed-input temporary exports, shared Cargo outputs,
`CARGO_INCREMENTAL=0`, and debug `CARGO_PROFILE_DEV_DEBUG=0`. Metadata:
`-C metadata=c6sim-final-30d79e3e50fd` for final checks,
`-C metadata=c6sim-final-46e3cc7db618` for the initial diagnostic, and
`-C metadata=c6sim-release-46e3cc7db618` for release. Temporary source exports
were removed after completion. Host/compiler remain rustc 1.98.1, LLVM 22.1.8,
Linux 6.8.0-31-generic x86_64 and the 12-vCPU AMD EPYC 7642 KVM guest.
Final CLI SHA-256:
`322c50b97deee28e0e58ef9cc16784e924a88eb6f530ba33067121bc329f0d7b`.

All seven requested release cases completed. Each uses seed 1, 24×16, four
majors, two city-states, barbarians enabled, one game, `--benchmark --json`;
substitute the roster and requested round limit below:

```sh
target/release/c6-sim --seed 1 --turns 100 --width 24 --height 16 --players 4 --civilizations persia,byzantium,england,rome --city-states 2 --barbarians true --games 1 --benchmark --json
```

| Roster | Rounds | Actions | Seconds | Actions/s | Score winner | Cities | Units |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Rome, Russia, Korea, Japan | 50 | 7,537 | 32.37 | 232.85 | 0 | 6 | 65 |
| Māori, Russia, Korea, Japan | 50 | 7,678 | 32.97 | 232.85 | 1 | 6 | 65 |
| Rome, Russia, Korea, Japan | 150 | 24,929 | 147.27 | 169.28 | 0 | 6 | 131 |
| Mongolia, Portugal, Ottomans, Poland | 100 | 17,043 | 89.95 | 189.48 | 0 | 7 | 86 |
| Khmer, Phoenicia, Vietnam, Kongo | 100 | 17,008 | 86.36 | 196.93 | 0 | 6 | 93 |
| England, Zulu, Poland, Mongolia | 100 | 16,969 | 85.93 | 197.47 | 0 | 7 | 99 |
| Persia, Byzantium, England, Rome | 100 | 16,992 | 86.33 | 196.84 | 0 | 7 | 92 |

Each case retained seven player records. These are single shared-host timings;
earlier cases overlapped debug validation, and changed legal choices change the
trajectories. They establish no controlled speedup or complete official gameplay
coverage. Focused fixtures cover the new gates and dual credits, growth/religion,
production completion/overflow, Magnus/speed/Congress, charge exhaustion before
Pyramids grants, purchased versus already-placed district clearing, Vietnam
preservation, installed custom capabilities, and retained Rainforest effects.

Both existing probes ran after all replay cases, checking state/snapshot/RNG
purity and offered construction validity outside timed loops:

```sh
target/release/examples/expansion_bench 200
target/release/examples/worker_query_bench 100
```

Army-query microseconds per operation, 200 iterations and fewer snapshot/reload
calls; legal counts remain 37/132/37/149. Visibility refresh preserves RNG:

| Board | Added / total units | Frame | Compatibility decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3,093.6 | 4,522.3 | 41.2 | 142.5 | 3,218.7 | 2,600.9 |
| 24×16 | 128 / 145 | 3,757.5 | 5,572.1 | 52.5 | 1,131.8 | 3,488.7 | 2,670.6 |
| 36×24 | 0 / 17 | 3,358.7 | 4,951.9 | 96.7 | 163.9 | 5,311.6 | 3,526.2 |
| 36×24 | 128 / 145 | 3,914.0 | 6,002.1 | 109.6 | 1,485.1 | 5,431.8 | 3,344.9 |

Worker-query microseconds per operation, 100 iterations plus three warmups:

| Builders | Total units | Builders with choices | Construction choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 10,052.6 | 2,313.6 | — |
| 8 | 11 | 8 | 149 | 11,479.4 | 3,233.4 | 0.873 |
| 24 | 27 | 24 | 448 | 13,118.2 | 4,672.4 | 0.890 |

The worker probe retains its synthetic all-research local land-work fixture;
it does not measure a reachable economy, dense neutral-airfield network,
marine/mountain development or full-turn late gameplay. Order preparation still
borrows local inputs without rebuilding an observation. No new Game field,
whole-Game copy or persistent derived cache was introduced by this batch.

Original/planted Woods history, source-conflicting chop amounts, some wonder
site/resource behavior, persistent unit orders, and other civ/mode gaps remain
explicit. These results verify the implemented simulator, not original-engine
parity or completion of the full game objective.


## Standing orders, vegetation history and Mvemba district gifts

Final production source `55221133e56470b2e3105c1fa0bcf2f14da0f98e` contains
`00a7d1c` forestry/original vegetation, `707810b` standing orders/local Alert/
Disband, `1c71f70` Mvemba's district Apostles and religious commitments, and
`a5f941e` separate attention resumption for explicit repairs and spy operations.
Snapshots require schema **17**, installed definitions and mechanics revision
**16**. Profile limits remain in [forestry](forestry.md),
[orders](unit-orders.md) and [Mvemba](mvemba.md); these are independent public-
description rules, not native parity or full game coverage.

Final validation passed **1,035 tests across 115 targets**, zero failures and
ignored tests; zero doctests; strict all-target Clippy. Commands:

```sh
cargo test --locked --all-targets
cargo test --locked --doc
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked --release --bin c6-sim --example expansion_bench --example worker_query_bench
```

Selective committed Cargo inputs were exported temporarily and removed after
completion; builds shared Cargo output with `CARGO_INCREMENTAL=0`, debug checks
also `CARGO_PROFILE_DEV_DEBUG=0`. Final metadata was
`-C metadata=c6sim-final-55221133e564` and
`-C metadata=c6sim-release-55221133e564`. CLI SHA-256:
`20d2a6461446088ee95b64fdfd0d0511c5250faeb0e00b017b094d7daafb736d`.
Documentation-only descendants retain these production inputs unchanged.

Initial integrated source `4e0373c229f529de310ccae12b60e7ffed5b5cd3`
(schema17/mechanics15) ran the complete `--all-targets --no-fail-fast`
diagnostic: 1,021 passed, 12 failed, zero ignored across 115 targets. Eleven
failures rejected synthetic terrain rewrites that retained incompatible original
vegetation history; one expected raw-modifier park Tourism (1,200) rather than
its derived current Appeal (2,200). The failed targets were capital_identity,
dual_attack_choice, escort_unique_units, seasteads, tactics, tactics_complete,
tagma_aura and tourism_complete. `57cd44f` records the semantic fixture updates;
72 focused tests and matching Clippy passed. No validator relaxation or snapshot
repair was introduced. The worker probe likewise declares intended original
history while preparing its synthetic sites (`4e0373c`).

That initial source's CLI SHA-256 was
`897bfcec3bb6152fc81cf9cad5c4d8dc4bce2e1b5bf635e2582657165f61e246`.
All seven requested replay cases and both probes passed at that source, despite
the separate old-fixture diagnostic failure. The first script did not reach
its doctest or Clippy stages. Final mechanics16 additionally fixes the identified
attention contract: repair and explicit spy commands clear waiting intent without
setting activity or changing defense/allowances. New command-level tests prove
rest/recovery and mission behavior. The final full checks and release batch use
the committed revised source above.

Alert reuses a temporary borrowed sight context per observer. A targeted debug
probe compared repeated public `unit_spots` preparation with a prepared matrix
and actual reconciliation: 96 Alert observers, 192 distant hostile targets,
three passes, 55,296 tested observer-target pairs. Repeated preparation took
1,643,563µs; prepared matrix 20,180µs; actual reconciliation 33,816µs. All pair
counts were zero and orders unchanged. This isolates eliminated repeated full
unit-stat queries; it is not a release or whole-engine speedup measurement,
a dense visible-LOS workload, or evidence for a persistent spatial index. The
retained probe/log are `/tmp/c6sim-alert-density-probe.rs` and
`/tmp/c6sim-orders-density-probe.log`. Functional order/visibility tests and
normal release probes remain separate evidence.


All seven final release cases completed at their requested round limits. Each
uses seed 1, 24×16, four majors, two city-states, barbarians enabled, one game,
`--benchmark --json`; substitute the roster and round limit in this command:

```sh
target/release/c6-sim --seed 1 --turns 100 --width 24 --height 16 --players 4 --civilizations persia,byzantium,england,rome --city-states 2 --barbarians true --games 1 --benchmark --json
```

| Roster | Rounds | Actions | Seconds | Actions/s | Score winner | Cities | Units |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Rome, Russia, Korea, Japan | 50 | 7,488 | 31.78 | 235.61 | 0 | 6 | 69 |
| Māori, Russia, Korea, Japan | 50 | 6,655 | 25.32 | 262.84 | 3 | 5 | 40 |
| Rome, Russia, Korea, Japan | 150 | 24,779 | 141.00 | 175.73 | 0 | 6 | 104 |
| Mongolia, Portugal, Ottomans, Poland | 100 | 16,135 | 77.86 | 207.24 | 0 | 6 | 75 |
| Khmer, Phoenicia, Vietnam, Kongo | 100 | 16,198 | 78.84 | 205.46 | 0 | 6 | 76 |
| England, Zulu, Poland, Mongolia | 100 | 16,122 | 77.22 | 208.79 | 0 | 6 | 76 |
| Persia, Byzantium, England, Rome | 100 | 16,254 | 78.04 | 208.28 | 0 | 6 | 77 |

All retained seven player records. Each CLI game-result summary matches its
mechanics15 counterpart, including action count, winner and entity counts; no
command-by-command trace or full endpoint-state comparison was recorded. These
single shared-host timings overlapped debug checks for earlier cases. Changed
menus alter trajectories, and random major policy may explicitly override waiting
or disband eligible units. This is neither a controlled full-game speedup nor an
official-rules completeness measurement. Host/compiler remain rustc 1.98.1,
LLVM 22.1.8, Linux 6.8.0-31-generic x86_64 and the 12-vCPU AMD EPYC 7642 KVM guest.

Both probes completed after all seven final replays:

```sh
target/release/examples/expansion_bench 200
target/release/examples/worker_query_bench 100
```

Army-query microseconds per operation, 200 iterations and fewer snapshot/reload
calls; legal counts are now 40/192/40/209 after adding unit orders. Pure queries
preserve full state and RNG; visibility refresh also preserves RNG:

| Board | Added / total units | Frame | Compatibility decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3,223.5 | 4,522.1 | 43.4 | 141.8 | 3,430.2 | 3,389.5 |
| 24×16 | 128 / 145 | 3,722.1 | 5,432.7 | 52.8 | 1,066.1 | 3,466.5 | 2,774.3 |
| 36×24 | 0 / 17 | 3,373.8 | 4,987.1 | 97.5 | 161.1 | 5,685.0 | 3,462.2 |
| 36×24 | 128 / 145 | 3,945.6 | 5,953.5 | 109.6 | 1,461.6 | 5,739.8 | 3,496.9 |

Worker-query microseconds per operation, 100 iterations plus three warmups:

| Builders | Total units | Builders with choices | Construction choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 10,151.0 | 2,253.8 | — |
| 8 | 11 | 8 | 149 | 11,895.0 | 3,414.5 | 0.955 |
| 24 | 27 | 24 | 448 | 13,964.2 | 4,744.5 | 0.912 |

The worker workload remains a synthetic all-research local land fixture, not a
reachable economy, marine/mountain development, full-turn workload or dense
late-game airfield/Alert network. It validates every construction choice and
checks deterministic queries/full state/RNG outside timing. Planting, original
versus second-growth credits, actual park creation/planting/Tourism, seaside and
Appeal-yield effects, removal/climate paths, terminal Disband, local/concealed
Alert, NPC waiting and blocked Mvemba faith commitments have focused command-level
fixtures beyond these replay states. No persistent query cache, spatial index or
whole-Game copy was added. Loaded-carrier Disband, documented timing/climate
profiles, other civ abilities and optional modes remain outside complete support.


## Typed accession and recipient-specific common-war credit

Production source `ce549715ce4572aadd588ca6880c23a01e95704f` combines Court of Love
(`398d528`), Enkidu (`7e816cb`), corrected catalog descriptions (`68ec655`) and
schema **18** / mechanics **17**. [Court of Love](eleanor.md) and
[Enkidu](enkidu.md) document public-source ambiguities and the independent profiles.
Current installed traits govern the delivered benefits. Great Work pressure derives
from current work locations; encounter recipient selection filters player owners
before scanning units. Neither introduces a persistent derived cache.

At that pin, `cargo test --locked --all-targets --no-fail-fast` passed **1,061 tests
across 118 targets**, zero failed or ignored; `cargo test --locked --doc` passed
with zero doctests; `cargo clippy --locked --all-targets -- -D warnings` passed.
Logs: `/tmp/c6sim-final-check-fkv2ukh5`. Afterward, test-only `63e8497` added two
versioned pending-accession envelope checks; all 14 Eleanor tests and focused
Clippy passed (`/tmp/eleanor-envelope-{tests,clippy}.log`). They verify both
responses, restored mandatory decisions, command/report/state/RNG continuation
and old-schema rejection. The 1,061-test broad run predates those two additions;
production/build/example inputs remain identical through `63e8497`.

Checks used temporary selective committed Cargo exports, removed at completion,
shared target output, `CARGO_INCREMENTAL=0`, debug `CARGO_PROFILE_DEV_DEBUG=0`,
and metadata `-C metadata=c6sim-final-ce549715ce45`. Release metadata was
`-C metadata=c6sim-release-ce549715ce45`; CLI SHA-256:
`407891d605dcf5e5018a3428c8b366ebbb0e7e710669907161ad7712cf6811da`.
Release build and seven full cases use the commands, rosters, seed, board and NPC
configuration in the preceding section. Each finished with Score at its requested
round limit; none was shortened or filtered. Logs/probes:
`/tmp/c6sim-feature-replays-7sn34g_a`.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,488 | 69 | 31.984 | 234.1 |
| kupe50 | 50 | 6,655 | 40 | 25.519 | 260.8 |
| named150 | 150 | 24,779 | 104 | 141.068 | 175.7 |
| unique100 | 100 | 16,135 | 75 | 78.194 | 206.3 |
| districts100 | 100 | 16,198 | 76 | 78.141 | 207.3 |
| formations100 | 100 | 16,122 | 76 | 77.696 | 207.5 |
| dual100 | 100 | 16,254 | 77 | 77.770 | 209.0 |

Both release probes passed: `expansion_bench 200` and `worker_query_bench 100`.
Army-query microseconds per operation:

| Board | Added / total units | Frame | Decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3,265.5 | 4,541.9 | 43.0 | 141.1 | 3,362.9 | 2,733.3 |
| 24×16 | 128 / 145 | 3,819.4 | 5,463.5 | 55.0 | 1,085.8 | 3,467.9 | 2,695.4 |
| 36×24 | 0 / 17 | 3,389.2 | 4,932.7 | 108.8 | 160.7 | 5,612.2 | 3,419.4 |
| 36×24 | 128 / 145 | 3,928.6 | 5,884.9 | 110.7 | 1,505.6 | 5,793.7 | 3,477.3 |

Worker-query microseconds per operation:

| Builders | Total units | Builders with choices | Construction choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 10,704.942 | 2,281.873 | — |
| 8 | 11 | 8 | 149 | 12,061.825 | 3,310.555 | 0.936 |
| 24 | 27 | 24 | 448 | 13,177.284 | 4,754.871 | 1.152 |

These are ordinary-roster regressions and synthetic query scaling probes. They
check state/RNG consistency but do not measure dense Court of Love cities,
shared-war recipient density, reachable late-game economies or complete official
gameplay. Timings include concurrent development load; no before/after speedup
is claimed. Full standard rules, remaining civilization clauses and optional modes
remain incomplete. No native comparison or exactness claim is made.


## Physical construction, Canal itineraries and source-specific civilization benefits

Final production/test source `19996c174ba0b61776d70c636a82f227be93e605` combines
Zulu capture formations (`6f2d2d9`), Ottoman conquest/derived city benefits
(`0d7f95d`), Canadian completion favor (`43a2557`), bilateral trade (`b96aac5`),
physical wonder sites/typed Canal construction (`b84c126`) and the complete
Canal geometry, naval and multimodal trade follow-up (`19996c1`). Snapshots require
schema **20**, installed definitions and mechanics revision **19**. The linked
feature documents state public-source ambiguities and approximate profiles.
Golden Gate land crossing remains separate subsequent work, outside this pin.

Final checks passed **1,119 tests across 124 targets**, zero failed or ignored,
zero doctests, and strict all-target Clippy:

```sh
cargo test --locked --all-targets --no-fail-fast
cargo test --locked --doc
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked --release --bin c6-sim --example expansion_bench --example worker_query_bench
```

Temporary selective committed Cargo exports were removed after checks. Shared
targets used `CARGO_INCREMENTAL=0`, debug `CARGO_PROFILE_DEV_DEBUG=0`, and unique
metadata `-C metadata=c6sim-final-19996c174ba0` /
`-C metadata=c6sim-release-19996c174ba0`. Validation logs:
`/tmp/c6sim-final-check-fvwlcz4m`; release logs/probes:
`/tmp/c6sim-feature-replays-iso8cn7g`. CLI SHA-256:
`b3bbde1de2368074cdc45dfb4a8cc298ea7933c4edcc01697442d954172f08f6`.
Both release catalog listings passed count/disclaimer checks against that same
binary. Counts establish registration, not gameplay coverage. Documentation-only
descendants preserve these compiled inputs unchanged.

The first integrated compile (`b84c126`) reported an explicit District fixture
missing its new layout; a constructor scan found a second. `f4bdb51` adds only
the two ordinary defaults. Its full diagnostic completed **1,113 passed, two
failed, zero ignored across 124 targets**. The failures expected a retained Stonehenge site to recheck lost adjacency
and vegetation to clear again at completion. `34c0572` instead asserts committed-site resume, fresh-placement
rejection after actual site destruction, atomic rejection, and exactly-once
placement clearing with Placed-to-Complete transition. All 32 focused tests and
matching Clippy passed; no production validator was relaxed. Initial logs remain
`/tmp/c6sim-final-check-gekyj3sj` and `/tmp/c6sim-final-check-g63kkhlg`.
Final Canal follow-up adds four tests beyond that diagnostic and covers ambiguous
valid ports, maritime range, land crossings and naval costs/ZOC. The final full
suite and release batch use the resulting committed source above.

All seven release cases finished with Score at their requested round limits.
Their rosters, common seed 1, 24×16 board, four majors, two city-states, barbarians,
one game and CLI command are recorded in preceding sections. None was shortened
or filtered:

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,493 | 69 | 32.987 | 227.1 |
| kupe50 | 50 | 6,655 | 40 | 26.114 | 254.8 |
| named150 | 150 | 24,864 | 92 | 144.305 | 172.3 |
| unique100 | 100 | 16,073 | 87 | 80.479 | 199.7 |
| districts100 | 100 | 16,117 | 72 | 79.382 | 203.0 |
| formations100 | 100 | 16,153 | 71 | 79.951 | 202.0 |
| dual100 | 100 | 16,002 | 76 | 78.145 | 204.8 |

The 200-iteration army probe and 100-iteration worker probe both passed their
state/RNG checks. Army-query microseconds per operation:

| Board | Added / total units | Frame | Decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3,226.7 | 4,740.0 | 42.9 | 147.4 | 3,298.4 | 3,313.0 |
| 24×16 | 128 / 145 | 3,840.3 | 5,532.8 | 51.2 | 1,071.9 | 3,409.0 | 2,664.1 |
| 36×24 | 0 / 17 | 3,458.0 | 5,182.7 | 102.3 | 165.9 | 5,694.2 | 3,442.7 |
| 36×24 | 128 / 145 | 4,209.7 | 6,270.2 | 115.4 | 1,489.3 | 5,875.7 | 3,457.8 |

Worker-query microseconds per operation:

| Builders | Total units | Builders with choices | Construction choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 11,175.015 | 2,220.774 | — |
| 8 | 11 | 8 | 149 | 12,627.715 | 3,270.734 | 0.952 |
| 24 | 27 | 24 | 448 | 14,402.560 | 4,857.334 | 0.933 |

These replays cover implemented approximate gameplay; the query fixtures remain
synthetic, rather than reachable late-game economies or dense maritime networks.
Meaningful feature fixtures separately exercise actual conquest/disposition,
recurring loyalty, bilateral income and civic callbacks, completion awards,
construction/clearance/race/destruction, channel movement, dual-domain routes,
custom definition authority and snapshot continuation. No persistent derived
cache or whole-Game copy was introduced. New construction and income semantics
change trajectories, and concurrent development affects timings; no controlled
speedup is claimed. Full standard/mode coverage remains incomplete, including
Golden Gate transport, randomized Future Era graphs and loaded-carrier voluntary
deletion. These results are not original-engine comparisons or native parity.


## Directional bridge, generated Future research and ordinary boost consumers

Production source `4ba8401820f0b75ff57627de3f300ce5a3c12707` contains Golden Gate
Unit/trade surfaces (`3cf2299`), generated Future research (`3a92249`), three
ordinary boost consumers (`0fbfb24`) and schema **21** / mechanics **20**.
Final full checks use `d701a5c5c173c42e26fe827ed2a187a08aafb2e9`, adding only a
power-benchmark fixture migration (`5240b30`) and a declaration-versus-generated
edge assertion (`d701a5c`). Production, Cargo inputs and the two release probe
sources are identical between those pins. This equivalence was checked directly.

Final `cargo test --locked --all-targets --no-fail-fast` passed **1,146 tests
across 127 targets**, zero failed or ignored. `cargo test --locked --doc` passed
with zero doctests; `cargo clippy --locked --all-targets -- -D warnings` passed.
Logs: `/tmp/c6sim-final-check-_vpgxr7x`. Temporary selective committed exports
were removed after checks; shared output used `CARGO_INCREMENTAL=0`, debug
`CARGO_PROFILE_DEV_DEBUG=0`, and `-C metadata=c6sim-final-d701a5c5c173`.

Initial all-target compilation at `4ba8401` found the direct Game constructor in
`examples/late_power_bench.rs` missing required generated research facts.
`5240b30` generates them from the fixture's rules and gameplay RNG outside timing;
the debug example, seven feature tests and example Clippy passed. Its full
diagnostic ran **1,145 passed, one failed, zero ignored across 127 targets**.
The failing catalog test still expected Future Tech's static prerequisite. The
corrected test preserves the exact Offworld Mission edge assertion on generated
facts and checks declarations separately; all 12 focused tests and their Clippy
passed. No production validator or admission rule was relaxed. Initial logs:
`/tmp/c6sim-final-check-88hce1vg` and `/tmp/c6sim-final-check-r90tt74s`.

Release CLI and probes were built at production pin `4ba8401` with
`-C metadata=c6sim-release-4ba8401820f0` and `CARGO_INCREMENTAL=0`:

```sh
cargo build --locked --release --bin c6-sim --example expansion_bench --example worker_query_bench
```

CLI SHA-256: `d384fcddb12b3f32882c8365e948cd0d788aabe1bc35729e1506087360dddbed`.
All seven cases finished with Score at their requested round limits. Common
configuration/rosters/command are in the preceding sections: seed1, 24×16, four
majors, two city-states, barbarians, one game, benchmark+JSON. No case was filtered
or shortened. Both release catalog count/disclaimer checks passed afterward;
registration still does not establish execution coverage. Release logs/probes:
`/tmp/c6sim-feature-replays-_qhk8sa6`.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,525 | 59 | 34.060 | 220.9 |
| kupe50 | 50 | 6,792 | 41 | 27.250 | 249.3 |
| named150 | 150 | 24,440 | 98 | 150.435 | 162.5 |
| unique100 | 100 | 16,169 | 61 | 80.216 | 201.6 |
| districts100 | 100 | 16,201 | 73 | 80.932 | 200.2 |
| formations100 | 100 | 16,074 | 63 | 79.791 | 201.5 |
| dual100 | 100 | 16,247 | 62 | 81.196 | 200.1 |

Both probes passed state/RNG assertions: army200 iterations, worker100.
Army-query microseconds per operation:

| Board | Added / total units | Frame | Decision plus rules-aware observation | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3,322.1 | 4,660.5 | 42.8 | 144.5 | 3,537.4 | 3,585.9 |
| 24×16 | 128 / 145 | 4,802.8 | 6,395.2 | 53.2 | 1,132.8 | 3,520.8 | 3,111.4 |
| 36×24 | 0 / 17 | 3,611.0 | 5,283.0 | 125.1 | 188.6 | 5,820.5 | 3,906.3 |
| 36×24 | 128 / 145 | 5,258.7 | 7,146.1 | 113.0 | 1,512.7 | 5,812.5 | 3,837.9 |

Worker-query microseconds per operation:

| Builders | Total units | Builders with choices | Construction choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 11,397.568 | 2,394.227 | — |
| 8 | 11 | 8 | 149 | 12,730.273 | 3,851.397 | 0.906 |
| 24 | 27 | 24 | 448 | 14,345.991 | 4,664.666 | 0.852 |

These ordinary-roster and synthetic query workloads are not dense bridge or
late-Future research simulations. Separate command fixtures cover actual bridge
roads/crossing/underpass/capture/destruction, hidden movement permissions,
generated DAG/cost/reveal/selection/boost/snapshot behavior and real alliance,
casus-belli and Rock Band boost consumers. Layout generation intentionally adds
explicit gameplay-stream draws after prior setup; map/policy streams and existing
setup precede those draws. New RNG/graph semantics change self-play trajectories.
Concurrent development affects timing, and no controlled speedup is claimed.

The bridge profile's standalone on-map Great Person surface gap remains pending
at this pin, as documented in [Golden Gate](golden-gate.md). [Future layout](future-layout.md)
records the unpublished sampling/reveal choices, unresolved Smart Materials
constraint and exceptional external-credit uncertainty. Cliff geometry and its
retained Great Person surface extension, Dutch Harbor/Flood Barrier outcomes,
Dido capacity and Gitarja shore costs are isolated next-batch work, excluded from
these results. Full standard/mode gameplay remains incomplete; this is independent
public-description regression evidence, not native parity.


## Shoreline knowledge, shared assessments and conditional readiness

Production and full-test source `1eef6f36e0860874304640f802c4977c6fcc2856` contains physical shoreline cliffs and
retained on-map Great Person surfaces (`b4246eb`), Dutch Harbor/Flood Barrier
outcomes (`ceec4e4`), Dido infrastructure capacity (`5e7920e`), Gitarja shore costs
(`39ef50e`), shared traversal facts (`b1c8b97`), prepared espionage assignments
(`ff36d65`), loaded-carrier Disband (`1d0fe68`), Qin early Canals (`7423691`) and
definition-driven Maryannu/Berserker readiness (`1eef6f3`). Schema **22** /
mechanics **22** is the current snapshot contract.

Final `cargo test --locked --all-targets --no-fail-fast` passed **1,214 tests
across 133 targets**, zero failed or ignored. `cargo test --locked --doc` passed
with zero doctests. `cargo clippy --locked --all-targets -- -D warnings` passed.
Logs: `/tmp/c6sim-final-check-qp4o6j_k`. These checks used temporary selective committed Cargo exports,
shared output, `CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0` and
`-C metadata=c6sim-final-1eef6f36e086`. Temporary sources were removed.

The initial `5f1ec95` build found a policy observation fixture missing the two
new fields; `4fcb4bf` fixes it. The diagnostic at `a766344` ran **1,181 passed,
two failed, zero ignored across 131 targets**. Erasing a known plot had left its
incident edge memory, and directly granting all technologies retained an earlier
Astrology investment. `57d5d7b` fixes these synthetic fixtures; their 19 focused
tests and Clippy passed. Production validation was not relaxed. Original logs
remain `/tmp/c6sim-final-check-rys41iu8` and
`/tmp/c6sim-final-check-jj7kz8g1`.

The release CLI and army probe were built at `1eef6f3` with:

```sh
cargo build --locked --release --bin c6-sim --example expansion_bench --example worker_query_bench
```

Build environment: `CARGO_INCREMENTAL=0`, shared target and
`-C metadata=c6sim-release-1eef6f36e086`. CLI SHA-256: `3f02a0da3d678bdccddcf0431570f7874e165389556210707a15ffa7de7b7281`.
All seven cases finished with Score at their requested round limits; none was
filtered or shortened. Common arguments are seed 1, 24×16, four majors, two
city-states, barbarians enabled, one game, `--benchmark --json`. Rosters and
command form are unchanged from the preceding seven-case section. Logs:
`/tmp/c6sim-feature-replays-5mm2ruw9`.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,476 | 61 | 36.011 | 207.6 |
| kupe50 | 50 | 7,364 | 53 | 34.691 | 212.3 |
| named150 | 150 | 24,815 | 111 | 171.851 | 144.4 |
| unique100 | 100 | 16,189 | 81 | 88.618 | 182.7 |
| districts100 | 100 | 15,957 | 77 | 88.107 | 181.1 |
| formations100 | 100 | 16,220 | 77 | 88.624 | 183.0 |
| dual100 | 100 | 16,282 | 84 | 92.367 | 176.3 |

The army probe passed its state/RNG assertions with 200 iterations. Microseconds
per operation:

| Board | Added / total units | Frame | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3,377.8 | 47.8 | 213.2 | 3,521.1 | 3,767.5 |
| 24×16 | 128 / 145 | 5,684.3 | 76.9 | 1,505.6 | 3,599.6 | 3,304.0 |
| 36×24 | 0 / 17 | 3,735.6 | 107.2 | 244.4 | 5,740.3 | 3,967.2 |
| 36×24 | 128 / 145 | 6,130.4 | 134.4 | 2,183.4 | 5,956.6 | 4,159.5 |

The first worker probe rejected its controlled terrain as an invalid cliff edge;
this honest failure remains in `/tmp/c6sim-feature-replays-5mm2ruw9/worker_queries.log`. The fixture changed
hills without discarding the affected physical edges. `8a8e292` removes only
incident physical and remembered edges during preparation, outside timing.
Production, Cargo inputs, tests and the army probe are byte-identical between
`1eef6f3` and this repair; that equality was checked directly. Its debug example
and focused example Clippy passed.

The repaired worker probe was built from committed `8a8e29279f604b8dc8feb593d367c1c974c2ef35`:

```sh
cargo build --locked --release --example worker_query_bench
target/release/examples/worker_query_bench 100
```

It used `CARGO_INCREMENTAL=0` and `-C metadata=c6sim-worker-8a8e29279f60`.
Executable SHA-256: `447e7fa17107a87729a11b3a275bec86f1ffea32bb27b34ded6c26edd75b5000`. Logs: `/tmp/c6sim-shore-worker-40z82yml`. All 100-iteration cases
passed state/snapshot/RNG and choice/admission assertions. Microseconds per
operation:

| Builders | Total units | Builders with choices | Work choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 11524.138 | 2284.907 | NA |
| 8 | 11 | 8 | 149 | 12632.039 | 3410.625 | 0.987 |
| 24 | 27 | 24 | 448 | 15301.282 | 5103.719 | 0.991 |

The movement refactor retains separate knowledge providers, surface state and
route domains. Its cliff bypass remains lazy; the counter regression prevents
Harbor lookups on same-surface or absent/unknown-cliff edges. Espionage gathers
remembered city ownership once per discovery pass and enumerates mission-shaped
targets before shared admission. Readiness reads local tile/diplomacy and at most
one escort, without changing budgets on ordinary movement. No persistent derived
cache, whole-Game command copy or new RNG algorithm was added.

These ordinary-roster games and synthetic query fixtures do not cover every
cliff network, spy population, unique unit, late economy or game mode. Separate
feature tests execute construction, movement, cargo removal, mission commitments,
conditional allowances and snapshot continuation. Public-source ambiguities in
cliff generation/Harbor access, park loss, Dido pillage persistence, shore-budget
admission and readiness timing remain explicit profiles. Added map draws and new
legal choices change trajectories. Concurrent compilation and development affect
timing; no controlled speedup or native parity is claimed. Ordinary chariot and
Longship mobility plus stock-definition consolidation are isolated next-batch
work excluded from this checkpoint. Full official gameplay remains incomplete.


## Unit definition ownership, foreign infrastructure and budget settlement

Final compiled source `7e72d78f85323c5e06e0d034b9b2c0290a40e1c0` includes Heavy Chariot/War-Cart starting movement
(`7d78a4e`), Longship Coast readiness (`32600dd`), consolidated unit definition
ownership (`3280205`), bankruptcy settlement (`f4a4eb6`), Feitoria economics and
rules-aware city transfer (`c1c3e8f`), recipient-aware Hanno gifts (`8c8d577`),
the Ordu readiness assertion (`5472265`) and financial roles (`0bd6626`). Current
snapshots require schema **23** / mechanics **24**. Later commits through this
report change documentation only; Cargo inputs, production, tests and examples
were checked byte-identical to the compiled pin.

The ownership refactor removed 52 superseded baseline unit entries and their
constructor. Standard unit construction owns 49 overlapping entries; religion
already owned the other three. Unique readiness now declares Set/Clear instead
of implicit inheritance. Required templates and duplicate ordinary construction
fail assembly. Before/after full serialized Ruleset outputs for that ownership-only
change, atop both movement patches and before Feitoria changes, were identical:
SHA-256 `1ea9f0c145fa02a54072a5a59f6f7ab0b4ed154886c47b85a9e1ceffda2e5102`.
This is data-preservation evidence for the refactor, not native rules parity.

Final `cargo test --locked --all-targets --no-fail-fast` passed **1,256 tests
across 139 targets**, zero failed or ignored. `cargo test --locked --doc` passed
with zero doctests; `cargo clippy --locked --all-targets -- -D warnings` passed.
Logs: `/tmp/c6sim-final-check-lzu2vrkt`. Temporary committed Cargo exports were removed after checks;
shared output used `CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0` and
`-C metadata=c6sim-final-7e72d78f8532`.

The initial diagnostic at `c1c3e8f` ran **1,246 passed, two failed, zero ignored
across 138 targets**, preserved in `/tmp/c6sim-final-check-ati19mu6`. Hanno's
class/era-only selector chose a foreign Longship for Rome; `8c8d577` now shares
civilization-aware selection between admission and expenditure, rejects empty
eligible rosters, and preserves the actual Roman Galley assertion. The second
failure equated Ordu continuous movement with the initial Heavy Chariot budget;
`5472265` retains permanent-instruction checks and tests the separate +1 open-start
allowance for production and purchase. Neither fix weakens gameplay validation.
The initial seven release games and both probes also passed at that earlier pin
(`/tmp/c6sim-feature-replays-es5do6f0`, CLI SHA-256
`081e79e37ef704387ee904b35fed17e7e5d3cf81d7c4fe58fbd40769fa0853d0`), but are
not substituted for the final results below. The financial-role profile was
finalized afterward.

Final release CLI and probes used:

```sh
cargo build --locked --release --bin c6-sim --example expansion_bench --example worker_query_bench
```

Build environment: shared target, `CARGO_INCREMENTAL=0`,
`-C metadata=c6sim-release-7e72d78f8532`. CLI SHA-256: `e60ba53b3aa0535e876aebe8476e867fd79a7cb00eb3aae46ccb0b97e44ae9f1`.
Army probe SHA-256: `a773fc3b0766efd1c3384974463d557435fb96256f1162dc3ae005fb28e0b232`. Worker probe SHA-256: `f7f31c9371d070cbdcfba58e4e603c00862a7e7e517615763e79a71fd39ea397`.
All seven cases finished with Score at their requested limits. Common arguments
and rosters remain the preceding seven-case suite: seed 1, 24×16, four majors,
two city-states, barbarians enabled, one game, `--benchmark --json`. Cases were
not filtered or shortened. Logs: `/tmp/c6sim-feature-replays-7c6uikrw`.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,476 | 61 | 36.469 | 205.0 |
| kupe50 | 50 | 7,364 | 53 | 35.031 | 210.2 |
| named150 | 150 | 24,815 | 111 | 170.007 | 146.0 |
| unique100 | 100 | 16,189 | 81 | 87.253 | 185.5 |
| districts100 | 100 | 15,957 | 77 | 87.421 | 182.5 |
| formations100 | 100 | 16,220 | 77 | 88.724 | 182.8 |
| dual100 | 100 | 16,282 | 84 | 93.174 | 174.7 |

The army probe passed state/RNG assertions with 200 iterations. Microseconds per
operation:

| Board | Added / total units | Frame | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3,295.8 | 45.5 | 197.0 | 3,376.8 | 3,839.0 |
| 24×16 | 128 / 145 | 5,302.8 | 66.8 | 1,521.4 | 3,635.4 | 3,059.4 |
| 36×24 | 0 / 17 | 3,740.9 | 151.5 | 226.0 | 5,745.5 | 4,153.8 |
| 36×24 | 128 / 145 | 6,095.1 | 139.5 | 2,165.9 | 5,966.5 | 3,993.0 |

The worker probe passed state/snapshot/RNG and choice/admission assertions with
100 iterations. Its prepared-map cliff repair is already included in the source
pin. Microseconds per operation:

| Builders | Total units | Builders with choices | Work choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 11758.177 | 2217.846 | NA |
| 8 | 11 | 8 | 149 | 12897.976 | 3266.826 | 0.985 |
| 24 | 27 | 24 | 448 | 14645.368 | 4607.688 | 0.966 |

These replay/query workloads are not systematic insolvent economies, dense
Feitoria networks or every Great Person/civilization combination. Dedicated
command fixtures establish construction, host and route income, previews,
no-reward pillage/repair, capture cleanup, actual budget thresholds, downstream
income and installment ordering, cargo/levy cleanup, NPC financial scope, Hanno
gifts, readiness and snapshot continuity. Finance history is authoritative past
settlement data; current amenities use a per-player lookup. Destination grants
scan destination territory; no global cache or award ledger is added. City
transfer receives Ruleset for definition-owned consequences. No whole-Game
command copy or new RNG algorithm was introduced.

Public-source uncertainty remains explicit for gift progression, Coast/open
readiness, Feitoria multipliers/capture interpretation, insolvency timing/selection
and official NPC finance. The simulator budgets major/city-state economies;
Barbarian and Free City Gold upkeep/insolvency is outside its sovereign budget
profile, not a claimed verified native exemption. New choices, grants and rules
can change trajectories. Concurrent development affects timing; no controlled
speedup is claimed. All evidence is independent public-description regression,
not original-engine comparison or native parity. City-state improvement Flight
tourism and Alcázar automatic fortification are tested off-tree next-batch work,
excluded from this checkpoint. Full official gameplay coverage remains incomplete.


## City-state quests, combat assessment and culture checkpoint

Validated production source: `0fee69653d00ccc8321ca4e5d20d7e6f4a40cfc3`
on `main`, snapshot schema 24 and mechanics revision 26. This includes
city-state improvement Flight conversion, definition-owned automatic
fortification, nearby-outpost quest success/failure lifecycle, shared staged
combat admission, Biosphère renewable-generation Tourism and cultural-dominance
trade/spy/loyalty rewards. Major policies remain random; NPC policies are explicit.
All rules are independently authored from knowledge/public descriptions, with
source uncertainty documented in their owning feature pages.

`cargo test --locked --all-targets --no-fail-fast` passed **1,294 tests across
145 targets**, zero failed or ignored. `cargo test --locked --doc` passed with
zero doctests. `cargo clippy --locked --all-targets -- -D warnings` passed.
Logs: `/tmp/c6sim-final-check-w514z6jw`. The committed Cargo/src/examples/tests
export was removed after completion. Shared output used `CARGO_INCREMENTAL=0`,
`CARGO_PROFILE_DEV_DEBUG=0` and `-C metadata=c6sim-final-0fee69653d00`.
Compiler: rustc 1.98.1 (`48a229ceaefd4985c50990b14116b6d856af0985`),
x86_64-unknown-linux-gnu, LLVM 22.1.8; shared host exposes 12 AMD EPYC 7642 CPUs.

The initial combined run at `cc29f6a58f819aa98bdcfe0b0ba2aeaf21bc407f`
passed 1,291 tests and failed two Winged Hussar discovery assertions across the
same 145 targets (`/tmp/c6sim-final-check-_7ztlqil`). It stopped before doctests
and Clippy. Shared melee admission had incorrectly treated missing observed
terrain as definite impassability. `0fee696` retains complete authoritative
entry checks and preserves conditional sparse observations. Both original
Winged Hussar assertions remain unchanged; the additional sparse-knowledge
regression verifies conditional offers, known blockers and atomic authoritative
rejection. The earlier city-state-only source `02f4065` also passed all 1,277
tests/142 targets, doctests and strict Clippy (`/tmp/c6sim-final-check-xn5xna02`).
These closed debug outputs were reclaimed for disk headroom; source commits and
result logs remain intact.

Release validation at the same production pin passed all seven games and both
query probes. Build command was `cargo build --locked --release --bin c6-sim
--example expansion_bench --example worker_query_bench`, Cargo default release
profile, `CARGO_INCREMENTAL=0`, shared target and metadata
`c6sim-release-0fee69653d00`. Logs: `/tmp/c6sim-feature-replays-zpnevypc`.
CLI SHA-256: `f9c3741831c6a81e9f5ee4908a6e1ea7515ed9e648d568e4a78cf41ac78770a4`.
Army probe SHA-256: `2420cb3fbc818f1ea9dc0ac7a9e5c355cad2c6e7535e45e257ce9057ea662b9a`.
Worker probe SHA-256: `c25f598f6080e6f045832fea76fccda5b492c49c15a27092caaf7fca2552b9cd`.

All seven cases finished with Score at their requested limits. Each used seed 1,
24×16, four majors, two city-states, barbarians enabled, one game and
`--benchmark --json`. Cases were not filtered or shortened. Rosters remain
named50/named150: Rome/Russia/Korea/Japan; kupe50: Maori/Russia/Korea/Japan;
unique100: Mongolia/Portugal/Ottoman/Poland; districts100:
Khmer/Phoenicia/Vietnam/Kongo; formations100: England/Zulu/Poland/Mongolia;
dual100: Persia/Byzantium/England/Rome.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,476 | 61 | 35.904 | 208.2 |
| kupe50 | 50 | 7,364 | 53 | 35.378 | 208.2 |
| named150 | 150 | 24,815 | 111 | 174.406 | 142.3 |
| unique100 | 100 | 16,189 | 81 | 89.754 | 180.4 |
| districts100 | 100 | 15,957 | 77 | 91.418 | 174.5 |
| formations100 | 100 | 16,220 | 77 | 91.184 | 177.9 |
| dual100 | 100 | 16,282 | 84 | 95.684 | 170.2 |

The army probe passed state/RNG assertions with 200 iterations. Microseconds per
operation:

| Board | Added / total units | Frame | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3412.4 | 44.5 | 203.7 | 3408.1 | 3159.2 |
| 24×16 | 128 / 145 | 5743.2 | 64.7 | 1635.6 | 3681.6 | 3234.5 |
| 36×24 | 0 / 17 | 3756.9 | 104.4 | 242.3 | 5685.2 | 4068.1 |
| 36×24 | 128 / 145 | 6044.8 | 135.5 | 2305.7 | 6097.6 | 4647.9 |

The worker probe passed state/snapshot/RNG and choice/admission assertions with
100 iterations. Microseconds per operation:

| Builders | Total units | Builders with choices | Work choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 11434.824 | 2228.629 | NA |
| 8 | 11 | 8 | 149 | 12507.327 | 3470.396 | 0.905 |
| 24 | 27 | 24 | 448 | 14523.896 | 4904.540 | 0.898 |

Later games and both probes overlapped the next museum feature's debug build/test
work on the shared host; no controlled speedup is claimed. Random self-play and
these army/worker fixtures do not systematically exercise late renewable power,
cultural dominance, every city-state quest or every identity combination. Their
actual reward, lifecycle and turn consequences use the focused command fixtures.
The Archaeologist home feature is excluded from this release pin.

These tests exercise internal rules, discovery/admission, state/RNG continuity
and real turn effects; they do not certify every official civilization clause,
source-conflicting profile, optional mode or full-game equivalence. Archaeologist
home affiliation/capacity was separate off-tree work at this pin and is excluded
from this production checkpoint. Full official gameplay coverage remains incomplete.


## Archaeologist home collections checkpoint

Validated production source: `edbb4bcb92b0fb66dec9967e0a410fd1a53ecb99`,
following feature `68a6d7e` on `main`. Snapshots require schema 25 and mechanics
revision 27. This checkpoint adds source-city museum affiliation, one active
unit per ordinary museum, vacancy-sized charges, shared recruitment/completion
admission, home-only artifact destinations, full-collection retirement and
replacement, and city/unit/work-transfer lifecycle handling. England follows the
ordinary Gathering Storm museum profile. Public-rule uncertainty for exceptional
home loss, grants, pillage and transfers is explicit in [archaeology](archaeology.md).

`cargo test --locked --all-targets --no-fail-fast` passed **1,306 tests across
146 targets**, zero failed or ignored. `cargo test --locked --doc` passed with
zero doctests; `cargo clippy --locked --all-targets -- -D warnings` passed.
Logs: `/tmp/c6sim-final-check-wdammmcb`. All compiled source/Cargo inputs were
committed before the check. The selective temporary export was removed after
completion. Shared target environment: `CARGO_INCREMENTAL=0`,
`CARGO_PROFILE_DEV_DEBUG=0`, `-C metadata=c6sim-final-edbb4bcb92b0`.
Compiler/host match the preceding checkpoint.

The 12 new command fixtures exercise actual production and purchase, capacity
changes after selecting production, paused/resumed investment, adjacent deployment,
private home facts, final extraction, external artifact fills through checked
trade and successful heist, replacement, deletion, city transfer/raze/pillage,
exceptional unit-transfer rejection, England, missing-home grants and snapshot
continuation/rejection. Existing source-full artifact movement assertions remain.
The broad 174-test feature-owner run preceded only the reviewed performance
refinements; the final owner run passed 20 museum/culture tests and scoped Clippy,
then this root full run validated the final integrated source.

Single-city recruitment exits before scanning works for an ordinary city or
already reserved museum. It computes only that city's occupancy with shared
slot semantics. The factory carries prepared capacity through insertion.
Reconciliation batches occupancy and skips empty bindings; action facts skip
vacancy work when the actor has no binding. No second vacancy ledger, persistent
query cache, whole-Game command clone or RNG algorithm was added. These are
structural bounds, not a measured speedup claim.

The seven release games and both query tables immediately above belong to
`0fee696`, **not** this museum source. They cannot establish performance of the
new lifecycle. New command fixtures and the full suite establish the behavior
listed here; a populated museum-network benchmark has not been recorded.
Shipwreck kind/reveal/rewards, foreign digging consequences and historical site
generation remain incomplete or approximate. Typed shipwreck work is in progress
off-tree and excluded from this checkpoint. Full official gameplay remains incomplete.


## Archaeology and tier-four governments checkpoint

Validated production source: `5884f73bf3f9b0973f0e9fa9045997593de024bf`
on `main`, snapshot schema 27 and mechanics revision 30. This combines the home
museum lifecycle above with typed Antiquity/Shipwreck sites, actor-local civic
revelation, first shipwreck rewards, shared extraction/submergence exhaustion,
foreign excavation access and territorial incidents, occurrence-bound promises,
and installed tier-four government abilities, penalties, civic gates and slots.
The feature contracts and public-source uncertainties are in
[shipwrecks](shipwrecks.md), [foreign archaeology](foreign-archaeology.md) and
[tier-four governments](tier4-governments.md). Historical site generation,
political detection and several arithmetic/timing rules remain explicit simulator
profiles. Government-return anarchy is separate off-tree work and is excluded.

`cargo test --locked --all-targets --no-fail-fast` passed **1,339 tests across
149 targets**, zero failed or ignored. `cargo test --locked --doc` passed with
zero doctests; `cargo clippy --locked --all-targets -- -D warnings` passed.
Logs: `/tmp/c6sim-final-check-8wk6y8q6`. All compiled Cargo/source/test inputs
were committed before the check. The selective temporary source export was
removed after completion. Shared output used `CARGO_INCREMENTAL=0`,
`CARGO_PROFILE_DEV_DEBUG=0` and `-C metadata=c6sim-final-5884f73bf3f9`.
Compiler and host match the preceding checkpoints. Closed debug outputs were
reclaimed after terminal success; commits and result logs remain intact.

The intermediate typed-shipwreck source
`0ddcc45618dab0f16170de71530177b0ddef5223` also passed all **1,313 tests across
147 targets**, zero failed or ignored, zero doctests and strict all-target Clippy
(`/tmp/c6sim-final-check-4opvbpr0`). That pin excludes foreign excavation and
tier-four abilities; the combined check above validates their integration.

The archaeology fixtures exercise actual museum acquisition/extraction,
actor-specific reveal, sea-level removal, territorial access and explicit
promise requests/responses. Government fixtures exercise actual project rewards,
specialty Culture, amenities, power, strategic income, unit strength and Tourism,
including modified/removed installed definitions. Promise settlement selects the
latest resolved undertaking once per pair/kind and preserves original callback
order rather than repeatedly scanning the complete history per row. These are
behavior and structural checks; no controlled speedup is claimed.

Release validation at this same production pin passed all seven unfiltered games
and both query probes. Build command: `cargo build --locked --release --bin
c6-sim --example expansion_bench --example worker_query_bench`; Cargo default
release profile, `CARGO_INCREMENTAL=0`, shared target and metadata
`c6sim-release-5884f73bf3f9`. Logs: `/tmp/c6sim-feature-replays-fa0y8qbq`.
CLI SHA-256: `a3155ec05e7f40e2f432bdd9513e5f8a681830a42d5fd93fab8e485756c31950`.
Army probe SHA-256: `be51842b1b0d79f36ac0b21598e5afb177e571bde780a93817e832d93c127cd2`.
Worker probe SHA-256: `32017a5c5c916460c14c3a608a206f7f45df555f1c2adbee4d23301ed017a5bc`.

All games finished with Score at their requested limits. Seed, board dimensions,
rosters, NPC configuration and CLI flags match the seven-case checkpoint above;
no case was filtered or shortened.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,476 | 61 | 35.766 | 209.0 |
| kupe50 | 50 | 7,364 | 53 | 35.011 | 210.3 |
| named150 | 150 | 24,815 | 111 | 173.357 | 143.1 |
| unique100 | 100 | 16,189 | 81 | 89.644 | 180.6 |
| districts100 | 100 | 15,957 | 77 | 88.842 | 179.6 |
| formations100 | 100 | 16,220 | 77 | 88.819 | 182.6 |
| dual100 | 100 | 16,282 | 84 | 94.904 | 171.6 |

The army probe passed state/RNG assertions with 200 iterations. Microseconds per
operation:

| Board | Added / total units | Frame | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3508.0 | 46.9 | 195.0 | 3551.8 | 3845.9 |
| 24×16 | 128 / 145 | 5318.0 | 102.0 | 1530.3 | 3647.7 | 3141.1 |
| 36×24 | 0 / 17 | 3730.9 | 114.3 | 236.4 | 5681.7 | 3961.3 |
| 36×24 | 128 / 145 | 5913.4 | 148.2 | 2159.6 | 6055.5 | 3893.3 |

The worker probe passed state/snapshot/RNG and choice/admission assertions with
100 iterations. Microseconds per operation:

| Builders | Total units | Builders with choices | Work choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 11746.841 | 2371.943 | NA |
| 8 | 11 | 8 | 149 | 12709.975 | 3307.705 | 0.980 |
| 24 | 27 | 24 | 448 | 14496.230 | 4727.944 | 1.417 |

The release cases overlapped off-tree anarchy debug development on the shared
host; no controlled speedup is claimed. Random self-play and these query probes
do not systematically exercise populated museums, foreign promise histories or
tier-four governments; focused action/turn fixtures establish the listed feature
behavior. Anarchy is excluded from both this source and these results. The older
release tables remain measurements of their own source pins. Full official
gameplay, civilization/leader abilities and optional modes remain incomplete;
these checks do not establish original-engine equivalence.


## Government-return anarchy checkpoint

Validated production source: `60ba89de61b89d77347b1bccb8bc0c89febf6f8e`,
snapshot schema 28 and mechanics revision 31. Government adoption history and
anarchy phase belong to the player. First adoptions activate immediately;
returns suppress government/card benefits and newly generated national income
through the final complete owner settlement, with expiry at the next own incoming
activation. Transfers, refunds, upkeep, stocks and non-yield grants retain their
own semantics. Duration/repeat/speed and grant-boundary uncertainty are explicit
in [government switching](government-switching.md).

`cargo test --locked --all-targets --no-fail-fast` passed **1,353 tests across
150 targets**, zero failed or ignored. `cargo test --locked --doc` passed with
zero doctests; `cargo clippy --locked --all-targets -- -D warnings` passed.
Logs: `/tmp/c6sim-final-check-cwmvwybh`. The committed selective Cargo/source/test
export used shared output with `CARGO_INCREMENTAL=0`,
`CARGO_PROFILE_DEV_DEBUG=0`, `-C metadata=c6sim-final-60ba89de61b8`.
Compiler and host match preceding checkpoints. Temporary sources were removed
after terminal success. Closed generated debug outputs were subsequently
reclaimed; source commits and result logs remain intact.

The final feature-owner run passed 271 tests across 18 targets and scoped strict
Clippy before integration. Regressions exercise independent speed/repeat
expectations, last-settlement/foreign/round timing, command/observation bans,
generic/typed government and policy effects, effective-slot favor, production,
maintenance and strategic upkeep, saved investments/earned cards, harvest,
pillage, camp RNG, recurring founder rewards, project callbacks, bilateral
off-turn receipts, non-yield research grants and mid-interval snapshot replay.
Existing fixtures that directly install a government now install coherent
fixture history explicitly instead of relying on loading to invent it.

This pin excludes subsequent Basil city-damage work. No release measurement of
anarchy is claimed here: the preceding seven-game/probe tables belong to
`5884f73`, before anarchy. A combined combat-feature source will receive the next
release run. These regressions do not certify exact official timing, every
civilization clause, optional modes or complete official gameplay.


## Government and personal combat integration checkpoint

Validated production source: `5411b0bbd40aef131652f233df6e26dac94b63de`,
snapshot schema 28 and mechanics revision 33. This includes government-return
anarchy plus [Basil's cavalry city damage](basil-city-damage.md) and
[Sultan Saladin's military flanking](sultan-saladin-combat.md). Both personal
abilities use existing combat calculations, retain callback/capture ordering
and add no RNG draws or stored state. Bonus stacking and the underlying damage
formula remain documented simulator profiles.

`cargo test --locked --all-targets --no-fail-fast` passed **1,368 tests across
152 targets**, zero failed or ignored. `cargo test --locked --doc` passed with
zero doctests; `cargo clippy --locked --all-targets -- -D warnings` passed.
Logs: `/tmp/c6sim-final-check-krmu7xgy`. Checks used a selective committed
Cargo/source/test export, shared target, `CARGO_INCREMENTAL=0`,
`CARGO_PROFILE_DEV_DEBUG=0` and `-C metadata=c6sim-final-5411b0bbd40a`.
Compiler and host match preceding checkpoints. Temporary sources were removed
after terminal success; closed generated debug outputs were then reclaimed.
Source commits and result logs remain intact.

Basil's seven focused tests compare real wall/HP damage, retaliation and RNG
against independently controlled attacks, and cover current religion, unit
class/domain/method, leader identity, wall eras, observation redaction, snapshot
continuation and external capture decisions. Saladin's eight tests use numeric
strength substitutions to check actual damage and retaliation, land/naval
contributors, civic requirements, promotions, domain-specific empire bonuses,
support, religious combat, foreign/allied helpers and snapshot continuation.
Both focused suites and scoped strict Clippy passed before this combined run.

The release build, all seven unfiltered cases and both query probes passed at
this same pin. Logs: `/tmp/c6sim-feature-replays-1lzsbktz`, metadata
`c6sim-release-5411b0bbd40a`. Build command was `cargo build --locked --release
--bin c6-sim --example expansion_bench --example worker_query_bench`, with
`CARGO_INCREMENTAL=0` and Cargo's default release profile. CLI SHA-256:
`8cc068bacb4444b9aa10b390351617d1382ea2aa94c024e59d41974bc8aef8d8`.
Army probe SHA-256:
`6322006bd25b1a5c2590486df31151325b8349adec8e67d8f9df69920ee73c1d`.
Worker probe SHA-256:
`ae65aa677ba7b75244818510247a3a0d9c6351f7e9bb24a0f66e7eda376592b1`.
All games finished with Score at the requested limits. Configuration, rosters
and flags match the preceding seven-case checkpoints; no case was filtered or
shortened.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,476 | 61 | 35.557 | 210.3 |
| kupe50 | 50 | 7,364 | 53 | 35.360 | 208.3 |
| named150 | 150 | 24,735 | 105 | 171.393 | 144.3 |
| unique100 | 100 | 16,189 | 81 | 88.747 | 182.4 |
| districts100 | 100 | 15,957 | 77 | 88.142 | 181.0 |
| formations100 | 100 | 16,220 | 77 | 88.523 | 183.2 |
| dual100 | 100 | 16,282 | 84 | 94.261 | 172.7 |

The army probe passed state/RNG assertions with 200 iterations. Microseconds per
operation:

| Board | Added / total units | Frame | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3415.0 | 58.7 | 201.0 | 3439.9 | 3832.4 |
| 24×16 | 128 / 145 | 5264.8 | 73.3 | 1640.0 | 4209.0 | 3125.3 |
| 36×24 | 0 / 17 | 3712.2 | 108.9 | 254.5 | 5856.5 | 4085.2 |
| 36×24 | 128 / 145 | 6343.7 | 136.4 | 2256.4 | 5977.1 | 4029.9 |

The worker probe passed state/snapshot/RNG and choice/admission assertions with
100 iterations. Microseconds per operation:

| Builders | Total units | Builders with choices | Work choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 11154.151 | 2230.387 | NA |
| 8 | 11 | 8 | 149 | 12859.675 | 3433.801 | 0.915 |
| 24 | 27 | 24 | 448 | 14306.496 | 4666.744 | 0.925 |

These checks overlapped debug validation/development on the shared host; no
controlled speedup is claimed. The 150-turn game's trajectory also changed
under the new rules, so its timing is not an equivalent-work speed comparison.
Random self-play and these query fixtures do not systematically exercise every
anarchy boundary, cavalry conversion or personal combat stacking case; focused
command fixtures supply those checks. Babylon trait work remains off-tree and
excluded. Full official gameplay remains incomplete.


## Babylon, Tokugawa and the Geneva integration correction

Production source: `c71e2638564be85646b325696f9123042b82213f`, snapshot
schema 28 and mechanics revision 35. This includes [Babylon/Hammurabi](babylon-traits.md)
and [Tokugawa Tourism](tokugawa-tourism.md): recurring empire Science composition,
first-district construction assessment/history, definition-owned Palgum effects,
shared freshwater housing and rival/capital-area Tourism. The feature pages state
arithmetic, capture and lifecycle profiles and public-source limits.

The initial `cargo test --locked --all-targets --no-fail-fast` completed all
154 targets with **1,406 passed, one failed and zero ignored**. The sole failure
was `tests/diplomacy.rs:527`, `envoy_tiers_and_supported_suzerain_bonus_change_city_yields`:
its city-local Geneva expectation was 460 while the refactored city helper
returned 400. Geneva's 15% now applies at the recurring empire boundary.
Canonical log: `/tmp/c6sim-final-check-zjhkuxn0/tests.log`. Doctests and Clippy
were not run at this pin because the test command failed. The committed selective
Cargo/source/test export used `CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0`
and `-C metadata=c6sim-final-c71e2638564b`; temporary sources were removed after
terminal failure, then closed generated debug outputs were reclaimed. The failed
source commit and original observation remain intact.

Test-only correction `06556c8fee5aeea53b47d702fa985444b34cecce` preserves local
envoy-tier expectations 200/400/700 and checks national Geneva Science at three
and six envoys, its wartime removal, and actual EndTurn credit exactly once.
Its 12-test diplomacy target passed, including snapshot/event/RNG replay.
No production code changed in this correction. The later full check below
includes this correction rather than representing the original run as green.

Release validation of the original production pin passed all seven unfiltered
games and both query probes. Build: `cargo build --locked --release --bin c6-sim
--example expansion_bench --example worker_query_bench`, Cargo default release
profile, `CARGO_INCREMENTAL=0`, shared target and metadata
`c6sim-release-c71e2638564b`. Logs: `/tmp/c6sim-feature-replays-6zd80tom`.
CLI SHA-256: `f596a4c18039fc772d6be19dcd694ac27dc2e250d7839b9d63250380d6e8b94a`.
Army probe SHA-256: `51a6369434d2936ee9dab7325477d8e3fd3db21a2101193a4c413baebe46bbcf`.
Worker probe SHA-256: `994c905370f9d28a0d910329021f5ff54fb5b6367e01d456932e3cb99f5a3093`.
Hashes were captured before subsequent release builds replaced shared binaries.

All seven games finished with Score at their requested limits. Seed, map,
rosters, NPC settings and CLI flags match the preceding seven-case checkpoints;
no case was filtered or shortened.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,476 | 61 | 36.141 | 206.9 |
| kupe50 | 50 | 7,364 | 53 | 35.323 | 208.5 |
| named150 | 150 | 24,735 | 105 | 171.870 | 143.9 |
| unique100 | 100 | 16,189 | 81 | 89.107 | 181.7 |
| districts100 | 100 | 15,957 | 77 | 88.597 | 180.1 |
| formations100 | 100 | 16,220 | 77 | 88.615 | 183.0 |
| dual100 | 100 | 16,282 | 84 | 94.688 | 172.0 |

The army probe passed state/RNG assertions with 200 iterations. Microseconds per
operation:

| Board | Added / total units | Frame | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3350.4 | 46.1 | 208.7 | 3427.6 | 3958.4 |
| 24×16 | 128 / 145 | 5222.9 | 66.5 | 1548.8 | 3614.6 | 3238.2 |
| 36×24 | 0 / 17 | 3652.9 | 108.5 | 241.4 | 5696.2 | 3961.8 |
| 36×24 | 128 / 145 | 6312.7 | 140.8 | 2239.2 | 5935.0 | 3973.1 |

The worker probe passed state/snapshot/RNG and choice/admission assertions with
100 iterations. Microseconds per operation:

| Builders | Total units | Builders with choices | Work choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 11056.460 | 2238.574 | NA |
| 8 | 11 | 8 | 149 | 12906.112 | 3169.741 | 0.904 |
| 24 | 27 | 24 | 448 | 14144.570 | 4666.446 | 1.295 |

Checks overlapped debug validation/development on the shared host; no controlled
speedup is claimed. The fixed rosters and army/worker fixtures do not
systematically populate Babylon museums, Mission/Palgum networks or every
Tokugawa district/route case. Focused command/turn fixtures supply those feature
checks. The subsequent Philip feature is excluded from this release source.

## Philip and corrected Science integration

Validated production source: `214c52b1f8775c32c66b667f2733a3f228913042`,
snapshot schema 28 and mechanics revision 36. This includes the preceding
Babylon/Tokugawa behavior, the Geneva test correction and [Philip II](philip-inquisition.md).
Founded faith, empire-majority faith and a unit's faith are distinct; Tourism and
El Escorial share one pure majority query. Full purge uses the installed trait,
retains ordinary action/retirement sequencing and clears rival fractional
pressure. Existing extra charges and the current +5 bonus remain.

`cargo test --locked --all-targets --no-fail-fast` passed **1,416 tests across
155 targets**, zero failed or ignored. `cargo test --locked --doc` passed with
zero doctests; `cargo clippy --locked --all-targets -- -D warnings` passed.
Logs: `/tmp/c6sim-final-check-anb5wkdn`. The selective committed Cargo/source/test
export used shared target, `CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0`,
`-C metadata=c6sim-final-214c52b1f877`. Compiler and host match preceding
checkpoints. Temporary sources were removed after terminal success; closed
generated debug outputs were subsequently reclaimed. Commits and logs remain.

Philip's final focused source passed 116 tests across ten suites plus scoped
strict Clippy. New actual-purchase/purge/combat tests cover typed identity,
majorities versus founded/carried faith, carry, final-charge retirement, atomic
rejection, anarchy and validated snapshot/upkeep replay. No new RNG draws,
mutable majority cache or additional authoritative fields were added.

Release validation at this same pin passed the build, all seven unfiltered
games and both query probes. Logs: `/tmp/c6sim-feature-replays-dn7bjhs0`;
metadata `c6sim-release-214c52b1f877`. Build command/profile/environment match
the preceding checkpoint. CLI SHA-256:
`48514817ce15a0a05c56e006efc4410e4bdb8d4477c0f169067045b622f95354`.
Army probe SHA-256:
`f4a7d53363a4ee0cbcb144c04bcffa3464b976ff9f6b3f94304d005c3f12d683`.
Worker probe SHA-256:
`bd5d5c61a6128ab8a269a99602faaad3e5c739039df9fd0b21cde29a2dd4b832`.

All games finished with Score at their requested limits, using the same seed,
board, rosters, NPC settings and flags as the preceding cases. No filtering or
shortening was applied.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,476 | 61 | 36.558 | 204.5 |
| kupe50 | 50 | 7,364 | 53 | 35.596 | 206.9 |
| named150 | 150 | 24,735 | 105 | 172.018 | 143.8 |
| unique100 | 100 | 16,189 | 81 | 89.215 | 181.5 |
| districts100 | 100 | 15,957 | 77 | 89.598 | 178.1 |
| formations100 | 100 | 16,220 | 77 | 88.910 | 182.4 |
| dual100 | 100 | 16,282 | 84 | 94.167 | 172.9 |

The army probe passed state/RNG assertions with 200 iterations. Microseconds per
operation:

| Board | Added / total units | Frame | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3302.7 | 45.6 | 200.4 | 3451.3 | 3786.4 |
| 24×16 | 128 / 145 | 5285.1 | 66.1 | 1534.0 | 3612.4 | 3150.2 |
| 36×24 | 0 / 17 | 3672.2 | 103.7 | 239.9 | 5808.2 | 3930.2 |
| 36×24 | 128 / 145 | 6110.3 | 142.8 | 2248.9 | 6129.3 | 3953.0 |

The worker probe passed state/snapshot/RNG and choice/admission assertions with
100 iterations. Microseconds per operation:

| Builders | Total units | Builders with choices | Work choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 11967.177 | 2278.836 | NA |
| 8 | 11 | 8 | 149 | 13695.689 | 3472.559 | 1.181 |
| 24 | 27 | 24 | 448 | 15208.610 | 4941.699 | 1.008 |

Checks overlapped debug validation/development on the shared host; no controlled
speedup is claimed. These fixed self-play rosters and query fixtures do not
systematically exercise Philip's religious capture/pressure edge cases; focused
command/combat/replay tests supply those checks. Spain civilization/unique-content
work remains off-tree and excluded. Full official gameplay and optional modes
remain incomplete; none of these results establish original-engine equivalence.


## Spain and shared capture integration

Validated production source: `fe5d9509b75ce6061e1f1d3486c718a09bb050b8`,
snapshot schema 28 and mechanics revision 37. This includes the preceding
Philip/Babylon/Tokugawa work and [Spain content](spain-content.md).
Mission effects are installed definitions; military capture preserves immutable
faith/war facts and uses the ordinary acquisition, conversion, reward and
historic-moment kernels. No additional authoritative Game fields were added.

`cargo test --locked --all-targets --no-fail-fast` passed **1,441 tests across
156 targets**, zero failed or ignored. `cargo test --locked --doc` passed with
zero doctests; `cargo clippy --locked --all-targets -- -D warnings` passed.
Logs: `/tmp/c6sim-final-check-w903tdpo`. The selective committed Cargo/source/test
export used shared target, `CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0`,
`-C metadata=c6sim-final-fe5d9509b75c`. Compiler and host match preceding
checkpoints. Temporary sources were removed after terminal success; only the
closed generated debug outputs were subsequently reclaimed. Commits and logs
remain.

Final focused Spain validation passed 99 tests (25 Spain, 48 Philip/religion,
26 environment) and scoped strict Clippy. An earlier 98-test related batch
preceded the final scoring refinement. Actual capture fixtures exposed duplicate
Exodus credit (7 instead of the existing model's expected 5); a base-only entry
point now uses the same moment recorder after the first-faith hook settles its
separate dedication. Those regression totals establish this simulator's profile,
not official-game equivalence. Broader source attribution, holy/war stacking and
repeated conversion moments are separate subsequent shared-rules work and are
excluded from this source pin.

Release validation at this same pin passed the build, all seven unfiltered
games and both query probes. Logs: `/tmp/c6sim-feature-replays-kkyzjk1a`;
metadata `c6sim-release-fe5d9509b75c`. Build command/profile/environment match
the preceding checkpoint. CLI SHA-256:
`693dce0e20a51f589b7de129c793d64798fe5a324add9994fddb46c866c42fb3`.
Army probe SHA-256:
`5b4658fd32aaf82ac6c7a8ef82e9f96472935cdb39a18234d0f28f672c58fa3f`.
Worker probe SHA-256:
`024474d061ea4f689498a7d231a5df4a5b8d178ebd38612ddd1d93725db17a31`.

All games finished with Score at their requested limits, using the same seed,
board, rosters, NPC settings and flags as the preceding cases. No filtering or
shortening was applied.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,476 | 61 | 36.160 | 206.7 |
| kupe50 | 50 | 7,364 | 53 | 35.387 | 208.1 |
| named150 | 150 | 24,735 | 105 | 171.424 | 144.3 |
| unique100 | 100 | 16,189 | 81 | 89.645 | 180.6 |
| districts100 | 100 | 15,957 | 77 | 88.791 | 179.7 |
| formations100 | 100 | 16,220 | 77 | 88.912 | 182.4 |
| dual100 | 100 | 16,282 | 84 | 95.001 | 171.4 |

The army probe passed state/RNG assertions with 200 iterations. Microseconds per
operation:

| Board | Added / total units | Frame | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3448.9 | 45.8 | 212.4 | 3584.9 | 3883.0 |
| 24×16 | 128 / 145 | 5367.0 | 71.8 | 1529.9 | 3620.4 | 3389.6 |
| 36×24 | 0 / 17 | 3539.6 | 102.7 | 234.4 | 5744.5 | 4125.5 |
| 36×24 | 128 / 145 | 5932.8 | 135.3 | 2244.4 | 5926.2 | 3926.9 |

The worker probe passed state/snapshot/RNG and choice/admission assertions with
100 iterations. Microseconds per operation:

| Builders | Total units | Builders with choices | Work choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 11091.043 | 2278.302 | NA |
| 8 | 11 | 8 | 149 | 12842.408 | 3440.840 | 0.958 |
| 24 | 27 | 24 | 448 | 14457.104 | 4816.816 | 1.328 |

Checks overlapped debug validation/development on the shared host; no controlled
speedup is claimed. The fixed rosters and synthetic army/worker fixtures do not
systematically exercise Mission networks or Conquistador religious capture;
focused command/turn/replay fixtures supply those checks. The next shared
conversion implementation remains excluded from this pin. Complete official
gameplay and optional modes remain incomplete.


## Shared conversion integration

Production source: `a4cf8f272a4fef736614f068fa85a4ab6f7c447e`, snapshot
schema 29 and mechanics revision 38. [Shared conversions](shared-conversion-rules.md)
use one majority-transition consequence kernel with concrete sources and optional
actual converters. Existing religion/city founder history and actor/city Fez
history remain separate. No new authoritative cache, RNG draw or generic effect
framework was introduced. Older snapshot event/history contracts reject.

The final focused candidate passed **170 tests across nine targets** and scoped
strict Clippy (`--lib --test shared_conversion_rules --test spain_content`).
Seven unchanged direct-consumer suites passed 135 tests, followed by all ten new
shared-conversion tests and 25 migrated Spain tests. Tests cover actual Spread,
Remove Heresy, Condemn, defending theological combat, military attack and passive
EndTurn paths, including full snapshot continuation and separate RNG streams.
The selective export used the exact final production sources before root's
schema/mechanics constant bump, temporary `autobins=false`, shared target,
jobs 2, incremental 0, dev/test debug 0 and metadata
`c6sim-shared-conversion-fe5d950`. Final logs:
`/tmp/c6sim-shared-conversion-tests.log`,
`/tmp/c6sim-shared-conversion-final-tests.log`,
`/tmp/c6sim-shared-conversion-clippy.log`. Source/build-input manifest:
`/tmp/c6sim-shared-conversion-hashes.json`.

Initial synthetic board fixtures failed full snapshot admission; identities,
continent/wonder/cliff metadata and promise incident bindings were corrected.
Those failures remain in the iteration logs. An extreme custom strength 1000
fixture also exposed an existing wounded-HP arithmetic overflow after saturated
damage. The final defender-win regression uses ordinary-scale strengths
110/130; extreme custom combat arithmetic is not claimed fixed by this feature.

The preceding seven-game release and query measurements remain tied to Spain's
`fe5d950` source and exclude these conversion changes. Focused action/turn tests
supply conversion coverage; a subsequent combined release batch may measure later
shared-content work. Fez eligibility/history, holy recurrence, passive base
moments, Taj components and emergency source restrictions retain the explicit
public-rule interpretations in the feature document. Complete official religion
or game coverage is not claimed.


The first committed full run at `a4cf8f2` completed **1,448 passed and three
failed tests across 157 targets**, zero ignored. Command:
`cargo test --locked --all-targets --no-fail-fast`; log:
`/tmp/c6sim-final-check-qt8_7otb/tests.log`, metadata
`c6sim-final-a4cf8f272a4f`, shared target, incremental 0 and dev debug 0.
Failures were `shared_religious_conversion_hook_remains_available_to_custom_trait_combinations`
in `tests/dutch_rivers.rs`, plus
`engineer_fort_converts_founded_faith_with_lifecycle_and_snapshot_determinism`
and `citystate_conversion_semantic_event_grants_quest_and_religious_unity_once`
in `tests/poland_culture_bombs.rs`. Each expected one conversion-ledger entry
and observed zero. The feature owner is checking these against the intentional
Spread-only diplomacy profile while preserving actual ability conversion,
founder rewards and quests. This run is a failure, not a passing full-suite
claim. Docs and all-target Clippy were not executed after the test command
failed. The temporary source was removed and only closed generated debug
outputs were reclaimed; the committed source and failure logs remain.


The same feature owner confirmed all three failures were stale expectations:
culture-bomb abilities are conversions, while the documented promise/emergency
profile requires explicit Spread. A test-only follow-up retains actual majority,
founder Unity, quest completion and first-faith history assertions, adds actor
history, and checks accepted promises/incidents/grievances/emergencies remain
unchanged. The holy-city fixture retains +2 Exodus and +4 holy score; full
snapshot/RNG replay remains checked. Dutch 11, Poland 10 and shared conversion
10 tests passed (31 distinct); the final exact-byte affected 21 were rerun and
scoped strict Clippy passed. Logs: `/tmp/c6sim-conversion-contract-tests.log`,
`/tmp/c6sim-conversion-contract-final-tests.log`,
`/tmp/c6sim-conversion-contract-clippy.log`. Metadata:
`c6sim-conversion-contract-a4cf8f2`, jobs 2, incremental/dev/test debug 0,
shared target, temporary `autobins=false`. All 182 production source files were
verified unchanged from `a4cf8f2`. This closes the three focused contracts;
a full test/Clippy rerun is deferred to the next combined government checkpoint.
The earlier full failure remains recorded above.


## Ordinary government integration

Production source: `e9cbe9efb30210707380998225ae559ef4c9da56`, snapshot
schema 29 and mechanics revision 39. [Ordinary governments](ordinary-governments.md)
replace broad placeholders and stock-name fallbacks with bounded installed clauses
consumed by existing city, housing, production, experience, culture, trade,
diplomacy and purchase owners. One Favor settlement owns government base/wall and
slotted-card income; the old global +1 is removed. There are no new authoritative
Game fields, government caches or RNG streams. This source includes the preceding
shared conversion rules and their test-only contract corrections.

The final focused candidate passed **151 tests across twelve suites** plus strict
Clippy for the library and those targets. Counts: ordinary governments 15, anarchy
8, tier-four governments 15, policy effects 8, formations 11, housing 4, Babylon
26, tourism 8, Congress 13, religion 26, production 13 and combat XP 4. A final
15-test run aligned the literal source after removing unrelated formatting hunks.
The selective source export used shared target, jobs 2, incremental 0,
dev/test debug 0, temporary `autobins=false`, metadata
`c6sim-ordinary-governments-a4cf8f2`; root subsequently advanced only its owned
mechanics constant to 39. The CLI-dependent `policy_expansion` suite was excluded
from these focused checks because it requires the Cargo binary; no focused pass
is claimed for it. The full committed build includes it.

Focused report: `/tmp/c6sim-ordinary-governments.report.md`; final test log:
`/tmp/c6sim-ordinary-governments.final-tests.log`. Exact changed-file and complete
build-input manifests share that prefix. Build-input manifest SHA-256:
`ac35083bd543d52d0dcd901832d6b35284afaa25e2f896003b909cc5679e2599`.
Integration verified all 31 changed paths and 339 build-input files, excluding
only the temporary manifest and the two separately committed conversion test
corrections. Temporary sources were removed after terminal focused checks;
closed generated debug outputs were reclaimed after process completion.

Tests caught incorrect whole-unit/hundredth declaration inputs and duplicate
Favor before integration. Two older focused expectations depended on the removed
global +1; the American slot/anarchy contract now checks slot-derived Favor,
while the Nobel Peace fixture uses an actual Pagoda producer. Real purchases
check advertisement, affordability, debit and rejected-state/RNG continuity;
religious purchases retain their separate action. Clause-specific tests include
owner queries as well as actual adoption, combat, acquisition, completion,
anarchy and snapshot continuation; every possible combination is not covered.

Government Plaza legacy-award history and paid policy changes remain separate
unsupported lifecycle/economy work. District operationality, price stacking,
rounding and exceptional purchase scope follow the documented approximate
profile. No full official-government or native-equivalence claim is made.


The first committed full run at `e9cbe9e` completed **1,464 passed and two
failed tests across 158 targets**, zero ignored. Command:
`cargo test --locked --all-targets --no-fail-fast`; log:
`/tmp/c6sim-final-check-o35md96z/tests.log`, metadata
`c6sim-final-e9cbe9efb302`, shared target, incremental 0 and dev debug 0.
`capital_identity::relocation_completes_in_live_settlement_and_transfers_protection_and_palace`
expected the removed flat +1 Favor grant (21 versus actual 20).
`world::derived_economy_obeys_catalog_and_active_modifiers` expected Monarchy's
removed flat +2 Housing (7 versus actual 5 without walls). These are recorded
failures; no full-suite pass is claimed. Docs and all-target Clippy did not run
after the failed test command. The temporary source was removed and only closed
generated debug outputs were reclaimed; committed source and logs remain.

The same feature owner delivered a test-only correction. Capital tests preserve
all relocation, Palace, work-slot, protection, snapshot and domination assertions;
Favor checks now isolate unchanged balance versus the existing -5 occupation
penalty. World tests retain Urban Planning/research checks, assert no wall-less
Monarchy Housing, +1/+2/+3 for installed walls and +2 after Renaissance pillage.
All 26 selected tests (capital 2, world 9, ordinary governments 15) and scoped
strict Clippy passed. Logs:
`/tmp/c6sim-ordinary-governments-contract.tests.log`,
`/tmp/c6sim-ordinary-governments-contract.clippy.log`; metadata
`c6sim-government-contract-e9cbe9e`, jobs 2, incremental/dev/test debug 0,
shared target and temporary `autobins=false`. All production inputs remain
unchanged from `e9cbe9e`. The passing focused correction does not replace the
recorded full-run result; the next combined full run will include these tests.

Release build, all seven unfiltered games and both probes passed at the original
`e9cbe9e` production pin. Logs: `/tmp/c6sim-feature-replays-1chuxc3h`, metadata
`c6sim-release-e9cbe9efb302`; build command/profile/environment match preceding
release checkpoints. CLI SHA-256:
`9fdb1857b0fe4d6317cdf661a4e98b6ca63c62ee64f0d49612baab525186c8a4`.
Army probe SHA-256:
`9fb3778341277d5c0d9f65180957104b5d8924ae434a68bcb57fc4ae71f4e64d`.
Worker probe SHA-256:
`a230fdd4344a868a0e97f931bc597b106aff35b1373d8ec8e2e77a0086c2a5ab`.

All games finished with Score at their requested limits, using unchanged seed,
map, rosters, NPC settings and flags. No filtering or shortening was applied.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,476 | 61 | 35.774 | 209.0 |
| kupe50 | 50 | 7,364 | 53 | 34.682 | 212.3 |
| named150 | 150 | 24,706 | 100 | 169.659 | 145.6 |
| unique100 | 100 | 16,189 | 81 | 88.875 | 182.2 |
| districts100 | 100 | 15,957 | 77 | 87.734 | 181.9 |
| formations100 | 100 | 16,220 | 77 | 88.717 | 182.8 |
| dual100 | 100 | 16,282 | 84 | 94.178 | 172.9 |

The army probe passed state/RNG assertions with 200 iterations. Microseconds per
operation:

| Board | Added / total units | Frame | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3366.2 | 47.7 | 200.2 | 3532.6 | 3217.5 |
| 24×16 | 128 / 145 | 5340.6 | 65.6 | 1578.4 | 3854.2 | 3204.2 |
| 36×24 | 0 / 17 | 4099.7 | 107.4 | 253.1 | 5806.6 | 4151.2 |
| 36×24 | 128 / 145 | 6014.6 | 143.9 | 2170.1 | 6021.7 | 4148.3 |

The worker probe passed state/snapshot/RNG and choice/admission assertions with
100 iterations. Microseconds per operation:

| Builders | Total units | Builders with choices | Work choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 11775.698 | 2218.105 | NA |
| 8 | 11 | 8 | 149 | 12590.376 | 3291.409 | 1.295 |
| 24 | 27 | 24 | 448 | 15118.947 | 4874.217 | 1.222 |

The named150 result changed from the preceding 24,735 commands/105 units to
24,706/100 under the new mechanics. Different work and overlapping debug/shared
host activity prevent a controlled speedup claim. Fixed rosters and synthetic
query fixtures do not systematically cover all nine government clauses or
religious conversion edge cases; focused action/turn tests supply those checks.
Government Plaza lifecycle work remains off-tree and excluded from this pin.
Full official gameplay remains incomplete.


At the committed test-correction pin
`b70328c7d3ccbb14522444ff691d1e18f4a72cd0` (production still `e9cbe9e`),
`cargo test --locked --doc` passed with zero doctests and
`cargo clippy --locked --all-targets -- -D warnings` passed. Logs:
`/tmp/c6sim-contract-check-wvy061ua`, metadata
`c6sim-contract-b70328c7d3cc`, shared target, incremental 0 and dev debug 0.
This includes CLI-dependent target compilation. Temporary sources were removed
on terminal success. The earlier full test result remains 1,464/2, with the two
corrected contracts verified by the 26-test focused run; a passing repeated full
suite is not claimed. The next Government Plaza checkpoint will rerun it.


## Government Plaza lifecycle integration

Validated production source: `2c6267992671b616152b3fe56e9918b061308e28`,
snapshot schema 30 and mechanics revision 40. [Government Plaza lifecycle](government-plaza-lifecycle.md)
adds installed government tiers, latest successful adoption by tier and independent
player/slot title eligibility. Legacy cards remain the sole earned-card ledger.
Physical uniqueness and teardown derive from existing district facts; culture
retains lost Work records in existing tombstones. Installed tier also replaces
stock-name classification in envoy influence, with unchanged numerical rates.

`cargo test --locked --all-targets --no-fail-fast` passed **1,480 tests across
159 targets**, zero failed or ignored. `cargo test --locked --doc` passed with
zero doctests; `cargo clippy --locked --all-targets -- -D warnings` passed.
Logs: `/tmp/c6sim-final-check-u7sazigi`. Selective committed Cargo/source/example/test
export, shared target, incremental 0, dev debug 0 and metadata
`c6sim-final-2c6267992671`; host/compiler match preceding checkpoints. Temporary
sources were removed after terminal success. Only verified closed generated
debug outputs were subsequently reclaimed. Commits and logs remain reachable.
This passing full run includes the prior government and conversion contract
corrections; their historical failed pins/results remain recorded above.

Focused checks had passed 201 tests across 19 targets before the final influence
change. The final affected government/lifecycle/city-state run passed 54 tests
across four targets, followed by the final exact-source 13-test lifecycle rerun
and scoped strict Clippy. The report preserves sequencing rather than claiming
the earlier broad run checked later source. Report:
`/tmp/c6sim-government-plaza-lifecycle-report.md`; final logs:
`/tmp/c6sim-plaza-tier-recheck.log`, `/tmp/c6sim-plaza-final-lifecycle.log`,
`/tmp/c6sim-plaza-final-clippy.log`. Source/build-input manifest:
`/tmp/c6sim-government-plaza-lifecycle-build-inputs.json`, SHA-256
`703bdebe5da6534a42fae5744caba724d6f4129bb8f82fc019b0d9756bbb3864`.
Integration verified all 45 changed paths and 342 exported source/build inputs
plus the original Cargo manifest before applying the root-owned schema/mechanics
constants. Focused checks used base constants 29/39, temporary `autobins=false`,
shared target, jobs 2, incremental/dev/test debug 0 and metadata
`c6sim-government-plaza-e9cbe9e`; the committed full run checks final 30/40.

Actual production/government-switch ordering, lower-tier continuation rejection,
queued original actors, Keep/Liberate/Raze decisions, rebuild identities, blocked
Agency deployment, import no-reward, uniqueness/resume, replacement families,
work loss, dependent commitments, malformed snapshots and RNG continuation are
covered. Initial lifetime/private-helper/fixture selection/knowledge-refresh
failures were corrected and retained in iteration logs. Dido's former captured
Plaza retention profile is deliberately replaced by shared transfer teardown.

Permanent cards/one identity per tier, lifetime title slots, rebuilt Agency spy
rewards and Plaza Work tombstones are explicit approximate choices where public
rebuild/loss evidence is weak or conflicting. Trusted grant/production helpers
may defer callbacks and use dispatch-time government selection; standard checked
commands settle before the next decision. Neither this full run nor focused
checks prove complete official-game equivalence. Political configuration pricing,
free windows and complete-loadout repair are the next separate shared feature;
they remain excluded from this source pin.


The release build, all seven unfiltered games and both query probes passed at
this same `2c62679` production pin. Logs:
`/tmp/c6sim-feature-replays-dxxw4s5u`, metadata
`c6sim-release-2c6267992671`; build command/profile/environment match the
preceding checkpoints. Executable SHA-256s:

- CLI: `3af82e7f8585997bf6238894eb5314d3a3571d2460c5bfffb453a6337d7235b8`.
- Army probe: `5e0103cdbbe5a8712aec6b46d2e305263fa75e577f486cf32578c0c3429bd747`.
- Worker probe: `1883ddf578e118f51810e3d4c3ee01e6368574ccb7d7baf145a8094af08d9ea8`.

All games finished with Score at their requested limits with unchanged seed,
board, rosters, NPC settings and flags. No case was filtered or shortened.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,476 | 61 | 36.829 | 203.0 |
| kupe50 | 50 | 7,364 | 53 | 35.566 | 207.1 |
| named150 | 150 | 24,575 | 113 | 175.397 | 140.1 |
| unique100 | 100 | 16,183 | 81 | 89.937 | 179.9 |
| districts100 | 100 | 15,957 | 77 | 89.907 | 177.5 |
| formations100 | 100 | 16,220 | 77 | 89.258 | 181.7 |
| dual100 | 100 | 15,916 | 82 | 90.910 | 175.1 |

The army probe passed state/RNG assertions with 200 iterations. Microseconds per
operation:

| Board | Added / total units | Frame | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 3401.5 | 46.3 | 195.9 | 3500.7 | 4071.4 |
| 24×16 | 128 / 145 | 5542.1 | 66.8 | 1514.4 | 3793.3 | 3186.1 |
| 36×24 | 0 / 17 | 3782.2 | 103.2 | 231.9 | 5896.1 | 4067.0 |
| 36×24 | 128 / 145 | 6163.7 | 153.6 | 2176.5 | 5985.6 | 4058.1 |

The worker probe passed state/snapshot/RNG and choice/admission assertions with
100 iterations. Microseconds per operation:

| Builders | Total units | Builders with choices | Work choices | Frame | Observe | Validate one order |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 11443.123 | 2300.632 | NA |
| 8 | 11 | 8 | 149 | 12681.960 | 3229.105 | 1.040 |
| 24 | 27 | 24 | 448 | 14475.174 | 4730.492 | 0.891 |

Named150 changed to 24,575 commands/113 units (previously 24,706/100), unique100
to 16,183 commands (previously 16,189), and dual100 to 15,916 commands/82 units
(previously 16,282/84). Changed work and overlapping debug/shared-host activity
prevent a controlled speedup claim. Fixed self-play rosters and synthetic query
fixtures do not systematically exercise all Plaza loss/rebuild/work-slot cases;
focused capture/completion/snapshot tests supply those checks. The next political
configuration implementation remains off-tree and excluded. Full official game
coverage remains incomplete.


## Political configuration integration and initial full failures

Production source: `941999b13b474557db9dd47e6d70fba85f1c002f`, schema 31,
mechanics revision 41. [Political configuration](policy-configuration.md) adds
one free-opportunity bit, command-specific quotes/debits, maximum-feasible
complete loadouts, external repair and fresh eligible-card effects. Structural
overcapacity suspends all card benefits until the policy repairs them. Pricing
is deliberately provisional (100 Gold plus 5 per distinct completed civic,
speed-scaled); no public official equation has been verified.

The final selected candidate passed 97 distinct tests across nine suites and
scoped strict Clippy. The broad selected run passed 96, followed by the final
16-test policy target after two bounded matching/empty-repair assertions. Input
manifest: `/tmp/c6sim-policy-configuration-input-hashes.json`, SHA-256
`68023b52f8e2b1a2be1374d95c15908df2a29b11323f0c10c4645977dc35e089`;
canonical compiled-input hash
`2803fc29b59aff07dcd5c6e372da713f2e2523a00b507bbe2319ed12d94cca25`.
Integration verified all 44 changed files, 182 source files, twelve selected
fixture/test inputs and delivered Cargo manifest before root's 31/41 bump.
Selected checks used base constants 30/40, shared target, jobs 2,
incremental/dev/test debug 0, metadata `c6sim-policy-configuration-2c62679`,
and temporary `autobins=false` only. Final logs:
`/tmp/c6sim-policy-configuration-focused-final.log`,
`/tmp/c6sim-policy-configuration-policy-final.log`,
`/tmp/c6sim-policy-configuration-clippy-final.log`.

The committed all-target run completed **1,335 passed and 161 failed tests
across 160 targets**, zero ignored; 55 targets failed. Command:
`cargo test --locked --all-targets --no-fail-fast`. Log:
`/tmp/c6sim-final-check-q9_5de67/tests.log`; metadata
`c6sim-final-941999b13b47`, selective committed export, shared target,
incremental 0, dev debug 0. Docs/all-target Clippy were not executed after
this failure. The raw log and frozen source remain; the temporary source was
removed and only verified closed generated debug outputs were reclaimed.

Many old fixtures had civic-unlocked empty/sparse loadouts, unearned card perks,
Dark Age cards outside their era, or two Economic cards in Chiefdom. The same
feature owner is migrating explicit preconditions/complete external choices
while preserving each original movement, yield, privacy, snapshot and RNG test.
The Babylon fixture's simultaneous Inquisition/Disinformation expectation is
incompatible with their disjoint public eras; their scope/removal checks move
to separately eligible contexts. No passing full run is claimed for this pin.
The derived first-divergence summary is
`/tmp/c6sim-policy-configuration-full-first-divergences.txt`; the full log is
authoritative. Subsequent focused fixes will not overwrite this result.

The release build and all seven unfiltered games passed at the same frozen
source. Logs: `/tmp/c6sim-feature-replays-dcmqy1yv`, metadata
`c6sim-release-941999b13b47`; unchanged build/profile and seven-case CLI flags.
Executable SHA-256s:

- CLI: `6b5e7d7925318abd961e076146b8b7b6a1b1d0c39461f17122a70096a52506f3`.
- Army probe: `3a08b69b7ba69d93f00fd0b0bfc0eec69da853adc4b0ffb72cd1a2d3b1bf6fa8`.
- Worker probe: `66e62ba7b798a1297bebe7edbfd1e84fc50086768923f50ace339894c63b7d0a`.

All games finished with Score at their requested limits; no filtering or shortening.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,312 | 58 | 37.534 | 194.8 |
| kupe50 | 50 | 7,318 | 52 | 37.322 | 196.1 |
| named150 | 150 | 23,875 | 97 | 157.798 | 151.3 |
| unique100 | 100 | 15,787 | 92 | 94.249 | 167.5 |
| districts100 | 100 | 15,871 | 79 | 92.432 | 171.7 |
| formations100 | 100 | 15,872 | 85 | 95.082 | 166.9 |
| dual100 | 100 | 15,847 | 78 | 90.920 | 174.3 |

The army probe passed its 200-iteration state/RNG assertions. Microseconds per
operation:

| Board | Added / total units | Frame | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 6366.1 | 47.7 | 211.9 | 3477.0 | 3766.3 |
| 24×16 | 128 / 145 | 10069.9 | 69.6 | 1697.8 | 3716.1 | 3245.4 |
| 36×24 | 0 / 17 | 6720.8 | 115.7 | 257.1 | 5835.3 | 4015.1 |
| 36×24 | 128 / 145 | 10745.1 | 135.8 | 2329.1 | 6005.3 | 4014.9 |

The worker probe **failed**, exit 101: after its zero-Builder row, the eight-Builder
fixture had zero advertised work choices and expected eight workers with choices
(`examples/worker_query_bench.rs:196`). Its all-research fixture now requires an
external complete loadout. The owner is adding a deterministic stock-card choice
before timing/snapshot setup; no worker case or assertion is removed. The complete
release runner therefore failed despite seven passing games and the army probe.
The failing worker log remains at the release directory above.

Army frame costs were higher than the preceding checkpoint (about 6.4/10.1 ms
on the 24×16 fixtures versus 3.4/5.5 ms). Changed semantics/work and overlapping
compilation/shared-host activity prevent a controlled regression or speedup claim.
A narrow empty-card short-circuit is being checked because an empty active-card
iterator need not derive structural capacity. The initial army fixture remains
unchanged; it will not be made artificially card-ready to hide the case. The next
source/fixture benchmark must report its actual work and setup change. No native
or complete-game coverage claim follows from any of these measurements.


The political feature owner then completed the closed 55-target integration
migration plus the policy regression suite: **637 passed across 56 targets**,
zero failed or ignored. Strict Clippy over those targets/library and a static
worker-example check passed. Final logs:
`/tmp/c6sim-policy-contract-final-tests.log`,
`/tmp/c6sim-policy-contract-final-clippy.log`; metadata
`c6sim-policy-contract-941999b`, shared target, jobs 2,
incremental/dev/test debug 0 and temporary `autobins=false` only. Report:
`/tmp/c6sim-policy-configuration-contract-report.md`; exact input manifest:
`/tmp/c6sim-policy-configuration-contract-input-hashes.json`, SHA-256
`bbe17e3ee7b71031c63abf6506153698a888d5c6ec8d56c651b510473881e18b`.
Its compiled-input identity is
`96e0f37fc7243b4fea3525e63a4e10ac1d7b83399d4210ec0b3f8c064116c9ac`.
Integration verified all 57 changed paths, 182 source and 59 selected test/support
paths plus the delivered manifest. All 621 original affected cases remain;
per-assertion review preserves their original mechanics while replacing the
impossible simultaneous Dark Age-card context and the old configuration contract.
Assertion counts alone are not a gameplay-equivalence proof; the focused tests
and subsequent committed checks supply behavior evidence.

The only production-library change skips structural capacity derivation for an
empty policy set, retaining anarchy suppression. No army-fixture change, new
persistent cache or policy-eligibility relaxation was made. The worker example
now makes a deterministic, complete **stock** card selection after its research
setup and before timing/snapshot baseline; it consumes no random draw or test
filler definitions. The example passed a static check, not a release probe in
this task. Its changed setup must be disclosed in the next measurement. Initial
visibility setup and synthetic-civic harvest/pillage denominator effects were
corrected in fixtures, with exact original payouts retained via stock selections.
The frozen941 full/worker failures above remain failures. No passing rerun is
claimed until the next committed combined checkpoint is checked.


The ordinary quest-lifecycle checkpoint adds 22 focused regressions. Its seven
related suites passed **114 tests**, zero failed, and strict Clippy passed
(metadata `c6sim-citystate-quests-941999b`, jobs 2, incremental/dev/test debug 0,
temporary `autobins=false` only). Logs:
`/tmp/c6sim-citystate-quest-lifecycle-related-tests.log` and
`/tmp/c6sim-citystate-quest-lifecycle-canonical-related-clippy.log`.
Patch SHA-256: `fa5c58a2fa749cd9403777f109c4224165ead547686365bc075710a84600363d`;
report and exact source hashes are retained at
`/tmp/c6sim-citystate-quest-lifecycle-report.md` and
`/tmp/c6sim-citystate-quest-lifecycle-hashes.json`. Integration verified all ten
changed paths and all 192 compiled inputs, including the temporary-manifest
transformation, before the root schema32/mechanics42 bump and documentation edits.
The source combines committed236 political fixtures with scoped quest changes;
the parent paths are excluded from the quest patch. Full tests and the seven-case
release/probe batch must validate the combined committed checkpoint. No result
from earlier source pins is promoted to a passing check of this checkpoint.


## Shared quest and political configuration integration

Production source `002fd3d74f36f5ddfd6427bd4b4f84e4983e47ce` (schema32,
mechanics42) passed the combined committed-source check: **1,518 tests across
161 targets, zero failures or ignored**, doc tests (zero), and strict all-target
Clippy. Commands: `cargo test --locked --all-targets --no-fail-fast`,
`cargo test --locked --doc`, and
`cargo clippy --locked --all-targets -- -D warnings`. The root runner exported
only committed Cargo/source/test/example inputs to a temporary directory,
removed it after terminal completion, and used the shared target with
`CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0` and
`RUSTFLAGS='-C metadata=c6sim-final-002fd3d74f36'`. Logs:
`/tmp/c6sim-final-check-jgpbgbxg/{tests,docs,clippy}.log`.

This verifies the political fixture migration, 22 quest-lifecycle regressions,
and their integrated callers at the actual committed source, including the
root version bump. The frozen941 failures remain historical failures. Release
games and query probes are a separate pending check at this same source pin.
No complete official gameplay, native parity or controlled speedup claim follows.

The release batch at the same frozen002 source also passed: all seven unfiltered
games, army query probe (200 iterations), and worker query probe (100). Logs:
`/tmp/c6sim-feature-replays-baluj08p`, metadata
`c6sim-release-002fd3d74f36`. The build remained locked release/optimized,
incremental 0, with the existing seed1, 24×16, four-major/two-city-state,
barbarians-enabled case commands and unchanged rosters/limits. All games
finished with Score at their requested limit. Executable SHA-256s:

- CLI: `e7389c270da404e520de5b21de60c7db41346ec329c53d7546c266472fb7c061`.
- Army probe: `93f1d92283ab640348d3f77f4c8028e5a0d5c039b810f2735b09350886aa657f`.
- Worker probe: `f8c7018484df540752c9ba5564b6b62e4b6df8b6667503889354afe02b444097`.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,312 | 58 | 38.054 | 192.1 |
| kupe50 | 50 | 7,318 | 52 | 38.427 | 190.4 |
| named150 | 150 | 23,875 | 97 | 161.429 | 147.9 |
| unique100 | 100 | 15,787 | 92 | 95.653 | 165.0 |
| districts100 | 100 | 15,871 | 79 | 93.143 | 170.4 |
| formations100 | 100 | 15,872 | 85 | 96.999 | 163.6 |
| dual100 | 100 | 15,847 | 78 | 92.964 | 170.5 |

Army probe, microseconds per operation:

| Board | Added / total units | Frame | Observe | Refresh | Snapshot | Clean reload |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 6590.6 | 51.3 | 196.5 | 3497.7 | 3447.8 |
| 24×16 | 128 / 145 | 10427.9 | 67.7 | 1523.0 | 3679.6 | 3225.6 |
| 36×24 | 0 / 17 | 6607.6 | 106.2 | 238.3 | 6011.6 | 4176.4 |
| 36×24 | 128 / 145 | 10964.9 | 150.2 | 2401.7 | 6322.7 | 4109.0 |

Worker probe, microseconds per operation:

| Builders | Total units | Builders with choices | Work choices | Frame | Observe | Validate one |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 0 | 0 | 12175.411 | 2933.578 | NA |
| 8 | 11 | 8 | 149 | 13620.530 | 4091.702 | 2.230 |
| 24 | 27 | 24 | 448 | 16002.987 | 5760.479 | 1.989 |

The worker fixture now explicitly selects a complete stock policy loadout after
its all-research setup, before timing and snapshot baseline. No cases, commands
or assertions were removed, and setup consumes no random draw. This measurement
therefore has a disclosed fixture change; it does not repair or relabel the
frozen941 failure. Army fixtures are unchanged, including initial empty cards.
The army frame increase persists at roughly 6.6/10.4 ms on 24×16 versus
3.4/5.5 ms before political configuration. This is an unresolved performance
concern; shared-host/compiler overlap prevents a controlled causal comparison.
The political owner is investigating repeated query work without changing
legality, fixtures or storing a new mutable cache. These finite replays/probes
verify only the implemented approximate profile, not complete official rules.

## Shared unit availability focused validation

The independent unit-availability patch
`79b38dadfbd3167dca1027b6d50c176e870fd983b3cc22d9bd0cccf6a791a51e`
is based on committed002, excludes root version/docs changes and passes its
scoped checks. Before the final orchestration-only move, **164 tests/12 targets**
and scoped strict Clippy passed. After moving production round reconciliation
from diplomacy into the round orchestrator and adding its regression, the final
**30 tests/2 targets** (17 availability, 13 production) and strict library/two-target
Clippy passed. These are distinct source-stage results, not a claim of a final
12-target rerun. Root verified all 21 changed files and all 357 actual source/build
inputs before its mechanics43/doc edits. Report, logs and hashes:
`/tmp/c6sim-ordinary-unit-availability.report.md`,
`/tmp/c6sim-ordinary-unit-availability.hashes.json`. Metadata
`c6sim-unit-availability-002fd3d`; jobs2, incremental/dev/test debug0, temporary
`autobins = false` only, no agent CLI/release/full/probe run.

The old all-research Warrior-purchase fixture now checks a non-obsolete Scout
and explicit Warrior absence. The Swordsman payment fixture unlocks its actual
owner-specific target while preserving all receipt/resume assertions. No stock
cutoff is disabled. Initial compatibility failures remain in the recorded logs.
The 28 sourced hard stops, 37 unconfirmed rows, specialized-acquisition boundaries,
real acquisition callbacks, banked payments and replay safety have focused tests.
Integrated committed-source checks remain required; full official rules, soft
successor suppression and exact conversion/payment behavior remain incomplete.

The related political-query follow-up removes avoidable rejection-string
construction and repeated player/definition lookup from Boolean catalog scans.
A shared borrowed assessment preserves public diagnostics; readiness rejects
early only when a visited subset already proves a larger feasible loadout.
The repeated outer primitive-candidate scans remain. Four focused targets
passed **70 tests** and strict scoped Clippy. Report and exact hashes:
`/tmp/c6sim-policy-configuration-perf-followup.md`,
`/tmp/c6sim-policy-configuration-perf-input-hashes.json`; patch SHA-256
`19d039f7d3307907172da1766c066d3e801208c6478beb4abf2bc745163050d2`.
Root verified both changed files and the 182-source/7-test inventory against its
frozen002 base plus scoped patch; committed unit changes are a separate delta.
Metadata `c6sim-policy-perf-002fd3d`, jobs2, incremental/dev/test debug0 and
temporary `autobins=false` only. The feature owner ran no benchmark. Final
combined committed-source checks and existing probes will measure actual cost;
no speedup is claimed from source inspection.

## Unit availability and policy-query integration: initial full result

Frozen production source `f38fa2ec64b5136bb571ea80f44c3cd791994936`
(schema32/mechanics43) completed all-target tests with **1,536 passed, one failed,
162 targets, zero ignored**. Exit101; doc tests and all-target Clippy were not
run after that failure. Canonical log:
`/tmp/c6sim-final-check-_zvirxbo/tests.log`; metadata
`c6sim-final-f38fa2ec64b5`. Locked command, committed selective export and
shared-target/incremental0/dev-debug0 environment match the preceding root check.

The sole failure is
`golden_gate::build_selected_span_roads_snapshot_no_embark_and_observed_movement`,
`tests/golden_gate.rs:184`: its all-research bridge fixture attempts Warrior
production only to interrupt/resume the bridge commitment. The new shared
hard-stop rule correctly rejects that order as permanently obsolete. The same
feature owner is checking a resource-free eligible Scout interruption instead,
retaining every bridge/work/snapshot/movement assertion and the later existing
field Warrior. No runtime obsolescence relaxation or case removal is proposed.
This frozen result remains a failure. The release/probe batch is independently
running at the same source; it cannot turn this test result into a passing check.

At the same frozenf38 source, the release build, all seven unchanged unfiltered
games, army200 and worker100 probes passed. Logs:
`/tmp/c6sim-feature-replays-6ctcj3vv`; metadata
`c6sim-release-f38fa2ec64b5`, locked optimized release/incremental0, committed
selective export removed after completion. Case flags/rosters match preceding
checkpoints. All games reached Score at the requested limit. Executable SHA-256s:

- CLI: `7c9ef2447dee70d0f124f0908ca2a1c3b174250f4905a14e40b953a833e9fb4b`.
- Army: `e779917f493b10d6c5544f7117434c8ce89449c13b23718c68d5a6e0db036ebc`.
- Worker: `8bfb0d983835b298285af085d40cddfce5e93135753279fb3d8635d5a0110709`.

| Case | Rounds | Commands | Final units | Seconds | Commands/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,312 | 58 | 37.323 | 195.9 |
| kupe50 | 50 | 7,318 | 52 | 36.933 | 198.1 |
| named150 | 150 | 23,875 | 97 | 159.862 | 149.3 |
| unique100 | 100 | 15,787 | 92 | 93.678 | 168.5 |
| districts100 | 100 | 15,871 | 79 | 91.754 | 173.0 |
| formations100 | 100 | 15,872 | 85 | 95.196 | 166.7 |
| dual100 | 100 | 15,847 | 78 | 90.194 | 175.7 |

Army fixture decision-frame microseconds:

| Board | Added / total units | Commands | Frame |
| --- | ---: | ---: | ---: |
| 24×16 | 0 / 17 | 40 | 4082.3 |
| 24×16 | 128 / 145 | 193 | 6212.8 |
| 36×24 | 0 / 17 | 40 | 4315.3 |
| 36×24 | 128 / 145 | 208 | 7294.3 |

Worker100 passed with 0/8/24 Builders and 0/149/448 legal work choices.
Frame times were 13040.686/13987.599/15935.181 microseconds; observation
3023.947/4042.200/5645.792, single-order validation NA/1.973/2.162.
The previously disclosed complete-stock-policy fixture setup remains.

Army24×16 frame measurements fell from the preceding002 run's 6590.6/10427.9
to 4082.3/6212.8 microseconds with the same fixture/command counts. The combined
source includes unit metadata changes as well as the borrowed-policy assessment;
compiler/shared-host overlap remains. These are observed costs, not a controlled
causal speedup claim. Cost remains above the prepolitical3.4/5.5ms reference,
and outer per-candidate catalog checks remain explicit. No additional mutable
cache, case filtering or admission relaxation was introduced. The passing
replays/probes do not repair the frozen full-suite fixture failure or prove
complete official rules.

The same unit-feature owner checked the Golden Gate fixture correction:
**14/14 tests and strict library/target Clippy passed**. The sole changed line
uses Scout for the production interruption; the later field Warrior and every
bridge/work/snapshot/movement assertion remain. Patch SHA-256:
`1ad5f9b9dec36adb2c29ac4e1ab0d3370b2e2b74594ea99da12e8f92caf07dd6`.
Root verified the changed file and 355 actual input hashes before integration.
Report/log inventory: `/tmp/c6sim-unit-availability-contract.report.md` and
`/tmp/c6sim-unit-availability-contract.hashes.json`; shared target/jobs2,
incremental/dev/test debug0, temporary `autobins = false`, metadata
`c6sim-unit-contract-f38fa2e`. The frozenf38 full failure remains recorded; the
next combined committed check must establish the integrated result.

## Atomic field progression focused validation

The field-upgrade patch
`19f609e0fcc6c25accb4b0109858adbdce74ee7b53191ebbb66fb60ead992aae`
passed **124 distinct tests across 12 related targets** and strict Clippy over
those targets. The eight new tests cover actual commands/frames, final funding,
research gaps, actual unique replacements, invalid graphs, endpoint material
costs/discounts, preserved unit state, final-only quest rewards and snapshots.
The existing Spain test now grants Military Science after its Conquistador stage,
preserving both original upgrade-stage/ability assertions. New fixture setup
failures and the original Spain failure remain in the recorded logs.

Report and exact inputs: `/tmp/c6sim-field-upgrade-progression.report.md`,
`/tmp/c6sim-field-upgrade-progression.hashes.json`. Root verified all six changed
paths, 195 actual compiled c6sim source inputs and the Cargo manifest override
before its mechanics44/doc edits. Base is frozenf38 plus the scoped patch; the
Golden Gate fixture correction is a separate checked delta. Shared target, jobs2,
incremental/dev/test debug0, temporary `autobins=false` only; metadata
`c6sim-field-upgrades-f38fa2e`. No agent CLI/full/release/probe run.

The traversal is an explicit approximate inference from public reports, with
production migration and resource-sensitive predecessor suppression unchanged.
Final integrated committed-source checks remain required; these focused results
do not establish all official upgrade behavior or complete standard-game rules.

## Field progression and fixture integration full validation

Production source `58420a5c859f2475b2f1acd82bc413e71bfe1394`
(schema32/mechanics44) passed **1,545 tests across 163 targets, zero failures
or ignored**, doc tests (zero) and strict all-target Clippy. The combined source
includes the Golden Gate interruption correction and atomic field progression.
Locked test/doc/Clippy commands and committed selective-export setup match the
preceding root runs; shared target, incremental0/dev-debug0, metadata
`c6sim-final-58420a5c859f`. Logs:
`/tmp/c6sim-final-check-cp1apz7t/{tests,docs,clippy}.log`. Temporary sources were
removed after terminal completion. The earlier frozenf38 failure remains a
failure of that source. Release/probe validation is a separate running check at
this584 production pin; focused colonial-policy work is excluded. No complete
official-rules or native-equivalence claim is made.

The release batch also passed at frozen584: all seven unfiltered games, army200
and worker100, with unchanged commands, seed/board/rosters/NPC settings and
requested limits. Logs: `/tmp/c6sim-feature-replays-7_06zz0q`; metadata
`c6sim-release-58420a5c859f`, locked optimized release/incremental0. All games
finished with Score. Executable SHA-256s:

- CLI: `ca5da8736d3f4b916e12662bee9a8c9ad197a69573072a85c13b135d02652044`.
- Army: `3cb771afdbd61203767c15c234c7d5f0452f1b709609353a367ae04f1dcbc5b9`.
- Worker: `09094fa196685ca43a19a1161b9e1669a584f487cb5d8ae94d717be2bba5443e`.

| Case | Rounds | Commands | Final units | Seconds |
| --- | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,312 | 58 | 37.618 |
| kupe50 | 50 | 7,318 | 52 | 36.807 |
| named150 | 150 | 23,875 | 97 | 160.315 |
| unique100 | 100 | 15,787 | 92 | 93.605 |
| districts100 | 100 | 15,871 | 79 | 92.753 |
| formations100 | 100 | 15,872 | 85 | 95.833 |
| dual100 | 100 | 15,847 | 78 | 91.228 |

Army frame microseconds were 4201.181/6420.331 (24×16, 0/128 added units)
and 4351.576/7070.692 (36×24), with unchanged 40/193 and 40/208 command
counts. Worker frames were 12210.601/13812.630/15963.627 microseconds for
0/8/24 Builders with 0/149/448 work choices; observation and validation details
remain in the raw probe logs. Both probes passed their state/snapshot/RNG and
choice/admission assertions. The disclosed complete-stock-policy worker setup
remains. Frame costs are near the preceding f38 measurements; shared-host/compiler
overlap and different committed semantics prevent a controlled causal timing
claim. The fixed games do not systematically exercise every multi-edge upgrade;
the focused and full tests supply those cases. Complete official gameplay remains
unproven and incomplete.

## Colonial policy expansion clauses: focused validation

The scoped stock-data patch
`3bdf5e4f06c153f1c9e46dff834909af3c2cacb58897ea2f01701d6d5c5aa5a8`
adds Offices' +3 loyalty and Taxes' +10% whole-city production through existing
typed consumers, retaining growth/Gold and the documented current-seat profile.
**38 tests across five targets** and scoped strict Clippy passed, including five
new stock-card integration tests. Actual unit/project bank deltas, a continuous
process, round loyalty, item-rate composition, suppression and query/rejection
purity are covered. Initial fixture setup failures remain in the source-stage logs.

Report/inputs: `/tmp/c6sim-colonial-policies.report.md`,
`/tmp/c6sim-colonial-policies.hashes.json`; root verified all four changed paths,
188 inventoried source inputs and the Cargo manifest transformation. Shared target,
jobs2, incremental/dev/test debug0, temporary `autobins=false`; metadata
`c6sim-colonial-policies-58420a5`. No agent full/CLI/release/probe run.
The change is entirely immutable stock rules data: schema32/mechanics44 remain,
while serialized installed definitions change the rules digest. No transition
algorithm or new Game field justifies a separate version bump. The earlier584
release excludes this new data; integrated committed checks remain required.

## GS policy catalog correction: focused validation

The stock Meritocracy correction passed **49 focused tests across four targets**
and scoped strict Clippy. Its three new tests cover observable removal reason,
action exclusion and atomic rejection, snapshot-retained-card suppression and
external repair, plus custom redeclaration through generic data. The existing
catalog-body assertion now permits an empty effect/modifier body only with an
explicit nonempty unsupported reason; all other assertions/counts remain. The
initial assertion failure is retained in the task logs. Colonial data is unchanged.

Actual patch SHA-256:
`ff3810fef58632c4602eca00d14ac0181bf92417f1ba69efd9d70db198730fac`.
Report and source/build inventory: `/tmp/c6sim-gs-policy-catalog.report.md`,
`/tmp/c6sim-gs-policy-catalog.hashes.json`. The initial handoff mistakenly reported
a test-executable digest as the patch digest due to a reused packaging variable.
Reconstruction and root verification proved all five changed files and 189 source/
build inputs match the checked candidate; only packaging metadata was corrected.
The source-map identity remains
`93099f9a4c5313431b745d7248ba2baec24819ae2b49ee3d36328cfbdfe2c2c1`.
Shared target/jobs2, incremental/dev/test debug0, temporary `autobins=false`;
metadata `c6sim-gs-policy-catalog-46a4f6b`. Temporary reconstruction/export removed.

The immutable-data changes retain schema32/mechanics44 and change installed
rules identity. Root batches this with the colonial data for a committed full
suite/doc/strict all-target Clippy check. Focused late-card settlement and catalog
tests exercise the new behavior; the earlier seven-game/probe release remains
a passing observation of584 only. No new replay or performance claim is made
for these later stock-data edits. Full official gameplay remains incomplete.

## Combined stock policy data validation

Committed source `afcfaf7f3184f7cc68855648b4374fe4d554f5f7`
(schema32/mechanics44) passed **1,553 tests across 165 targets, zero failed
or ignored**, doc tests (zero) and strict all-target Clippy. This jointly checks
the colonial clauses and removed-card catalog behavior against the complete
suite. Canonical logs: `/tmp/c6sim-final-check-5h1xqw3w/{tests,docs,clippy}.log`;
locked commands and committed selective-export setup match prior root runs,
shared target/incremental0/dev-debug0, metadata `c6sim-final-afcfaf7f3184`.
Temporary source removed after terminal completion.

No new seven-game/probe release was run for these data-only late-card edits.
Their live settlement, eligibility, suppression and repair paths are exercised
by focused/full tests; the optimized seven-game/probe observations remain tied
to584. This distinction is deliberate and does not imply replay validation or
performance measurements forafc. Scientist-site implementation remains off-tree
and is excluded from this passing source pin. Full official rules remain incomplete.

## Contextual Scientist activation sites: focused validation

The corrected site candidate
`ad289fe7bb71a17b8d4c4e151eb5dddb1415f8f790f48f871f816c355adf6e85`
passed **77 tests across seven focused targets** and strict scoped library/test
Clippy. Eleven new tests cover physical-site/alias checks, access direction,
Campus replacements, installed-family metadata edits, current artifact inventory,
pillage, actor/host reward separation, foreign production protection, decisions,
query/rejection/RNG purity and snapshots. Generic noncreator fixture assertions
remain; typed setup supplies the newly required contexts.

The initial76-test source used legacy hardcoded family aliases. Root review
required the new current-site path to use installed Ruleset replacement metadata;
a parameterized custom/edited-family test now catches that distinction. Earlier
source-stage results remain separate, not promoted to the corrected candidate.
Report and exact inputs: `/tmp/c6sim-scientist-activation-sites.report.md`,
`/tmp/c6sim-scientist-activation-sites.hashes.json`; root verified all eight changed
paths and 192 source/manifest inputs before its mechanics45/doc edits. Source-map
SHA-256: `bcd00008cc23611fc49e5dcc2fef112535cc2223c358b27daf9d0cb3fc9e4f05`.
Shared target/jobs2, incremental/dev/test debug0, temporary `autobins=false`;
metadata `c6sim-scientist-sites-afcfaf7`. Final logs:
`/tmp/c6sim-scientist-sites-final-focused.log`,
`/tmp/c6sim-scientist-sites-clippy.log`. Temporary exports removed after terminal
checks. No agent full/CLI/release/probe/native run.

The compiled roster metadata is not serialized Ruleset/Game state; mechanics45
binds these transition changes without expanding schema32. Public friendship,
ownership and pillage ambiguities follow the linked explicit simulator profile.
The earlier afc full result and584 release exclude this new code; integrated
committed full/release/probe checks remain required. Standard-game completion
and native parity are not claimed.

## Contextual Scientist sites: integrated validation

Production source `e641ed459fbb0a032465aadc49d4707a512e1fa4`
(schema32/mechanics45) passed **1,564 tests across 166 targets, zero failed or
ignored**, doc tests (zero), and strict all-target Clippy. Logs:
`/tmp/c6sim-final-check-e3o_f5w2/{tests,docs,clippy}.log`; metadata
`c6sim-final-e641ed459fbb`, locked commands, committed selective export, shared
target/incremental0/dev-debug0. Temporary sources removed after completion.

The optimized release build, all seven unfiltered unchanged games, army200 and
worker100 also passed. Logs: `/tmp/c6sim-feature-replays-7p498s0r`; metadata
`c6sim-release-e641ed459fbb`. Source includes both preceding stock-policy data
corrections, corrected Scientist family metadata and the root mechanics bump.
All games finished with Score at their requested limits; no filtering/shortening.
Executable SHA-256s:

- CLI: `a6cebc5cb7cf2349ea59f9d2cb39dacdc75232ed4f0592d0b8bfc9bf60018137`.
- Army: `a734ffffe16c4290e20ecf99555ca2033864eebd0a6646c7f8843222aa409626`.
- Worker: `7a4064368dcc4d5624fc50f4d052c9724f82574e0c820714ba8c6d883a681159`.

| Case | Rounds | Commands | Final units | Seconds |
| --- | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,312 | 58 | 37.453 |
| kupe50 | 50 | 7,318 | 52 | 36.981 |
| named150 | 150 | 23,875 | 97 | 159.768 |
| unique100 | 100 | 15,787 | 92 | 93.720 |
| districts100 | 100 | 15,871 | 79 | 91.717 |
| formations100 | 100 | 15,872 | 85 | 95.440 |
| dual100 | 100 | 15,847 | 78 | 91.352 |

Army decision-frame microseconds: 4109.025/6339.627 (24×16, 0/128 added),
4310.634/7319.035 (36×24), with unchanged command counts. Worker frames were
12898.138/13587.510/16543.019 microseconds for 0/8/24 Builders and 0/149/448
work choices; raw logs retain all observation/validation/snapshot columns.
Both probes passed their query/admission/state/RNG assertions. The prior disclosed
stock-policy worker setup remains. These fixtures do not contain contextual
Scientists or stress large Artifact inventories; focused/full tests supply those
behavior checks, and these timings are not Scientist-specific cost measurements.
Shared-host/compiler overlap prevents a controlled causal performance claim.
National city-state policy income work is off-tree and excluded. Full official
gameplay remains incomplete; these are independent simulator checks.

## National city-state policy income: focused validation

Candidate patch
`8b2b91c8355646a70694f3d2f921d97f845bb1bf3ad48ef0352cfeda6f6471e5`
passed 195 tests across 11 related targets, including 14 new national-income
tests, and scoped strict library/test Clippy. Tests cover actual settlement,
founder and cityless income, local borders, instant rewards, installed effects,
eligibility, counts, installments, bankruptcy, saturation and snapshot/RNG purity.
The existing Lay Ministry test retains its exact founder-income amount at the
moved boundary; a new EndTurn test verifies payment under Collective Activism.

Root verified all 11 changed blobs and 196 compiled input hashes before its
mechanics46 and documentation edits. Report/source map:
`/tmp/c6sim-national-citystate-policy-income.{report.md,hashes.json}`;
compiled-input manifest digest
`c609add2193ffc22bc03b5265b00f35a13239ea532b46eec409673d682f5e9da`.
Logs: `/tmp/c6sim-national-policy-final-checks.log` and
`/tmp/c6sim-national-policy-strict.log`. Shared target/jobs2/incremental0/dev+test
debug0, metadata `c6sim-national-policies-e641ed4`, selective export removed.
An initial Babylon-only test preceded the temporary `autobins=false` override
and may have compiled CLI prerequisites; no CLI was executed. Later checks used
the override. No agent release/full/probe/native run occurred.

The preceding e641 full/release checks exclude this change. Integrated committed
full/release/probe validation remains pending. These focused checks establish
simulator behavior, not complete official gameplay or original-engine parity.

## National city-state policy income: integrated validation

Production source `fe9b16f28129db45349d11a9a371262c5eff435d`
(schema32/mechanics46) passed **1,578 tests across 167 targets**, zero failed or
ignored, doc tests (zero), and strict all-target Clippy. Logs:
`/tmp/c6sim-final-check-czc_1c5z/{tests,docs,clippy}.log`; metadata
`c6sim-final-fe9b16f28129`. Locked commands, committed selective export, shared
target/jobs2/incremental0/dev-debug0 match the existing root procedure. Temporary
sources were removed on terminal success; closed generated debug outputs were
reclaimed afterward, preserving source pins and logs.

The release build, all seven unfiltered unchanged games, army200 and worker100
passed at the same source pin. Logs:
`/tmp/c6sim-feature-replays-v7uem0rl`; metadata
`c6sim-release-fe9b16f28129`. All games finished with Score at their requested
limits, with unchanged command and final-unit counts from e641. Executable hashes:

- CLI: `95bd5c0b4059fb63b0c68e3cb9545839ad4d2a6b8eb64bb1e4ef7bc84def6519`.
- Army: `8f3794b964c96bff9a0d976f49c7ea000048eea7d8fe1ffdb6339dccc2328d86`.
- Worker: `8a0b8cd9080d8bb58ef1a64fb65e8d87fb7de02d768f4757299ab1f2829ebb56`.

| Case | Rounds | Commands | Final units | Seconds |
| --- | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,312 | 58 | 37.614 |
| kupe50 | 50 | 7,318 | 52 | 37.338 |
| named150 | 150 | 23,875 | 97 | 161.494 |
| unique100 | 100 | 15,787 | 92 | 94.430 |
| districts100 | 100 | 15,871 | 79 | 91.940 |
| formations100 | 100 | 15,872 | 85 | 96.132 |
| dual100 | 100 | 15,847 | 78 | 91.826 |

Army decision-frame microseconds were 3950.586/6223.465 (24×16, 0/128 added)
and 4183.310/6927.307 (36×24), with unchanged command counts. Worker frames were
11923.999/13482.551/16853.614 microseconds for 0/8/24 Builders and 0/149/448 work
choices. Raw logs retain all measurement columns. Both probes passed their
query/admission/state/RNG assertions. The existing disclosed worker stock-policy
setup remains. Shared-host/compiler overlap prevents a controlled causal
performance claim. These cases do not deliberately stress large city-state
policy counts; focused/full tests establish the changed settlement boundaries.
The next trade-capacity implementation is off-tree and excluded from this pin.
Full official gameplay remains incomplete; no native comparison was performed.

## Ordinary trade capacity: focused validation

Candidate patch
`b3ad86ddc421def940325edf69108a94b59420e46f9e09cf1395a685b882d0aa`
passed **125 tests across ten related targets** and strict scoped library/test
Clippy. New tests execute completion, purchase, targeted pillage, repair, capture,
initial civic grants, nonstacking/replacement/custom definitions, acquisition,
production continuation, overcapacity routes and snapshots. Existing world,
Sukiennice, Dido and two systems fixtures retain their outcome assertions with
the intended Foreign Trade prerequisite or corrected building-based capacity.

Root review removed unrelated construction capacity calculations and whole-world
unit/city scans from the new helpers. Owner indexes and demand-only acquisition
facts now bound that work. Missing imported capacity facts also mark the primitive
domain incomplete, while known full capacity is ordinary unavailability. The
125-test/strict result is from the final source including both review changes.

Root verified all 196 compiled local inputs, ten test executables plus the
library, nine log hashes, patch and report before its mechanics47/doc edits.
Artifacts: `/tmp/c6sim-ordinary-trade-capacity.{patch,report.md,hashes.json}`.
Final logs: `/tmp/c6sim-trade-capacity-boundary-tests.log` and
`/tmp/c6sim-trade-capacity-boundary-clippy.log`. Shared target/jobs2/incremental0/
dev+test-debug0, temporary `autobins=false` before all builds, metadata
`c6sim-trade-capacity-fe9b16f`. Temporary sources removed. No agent full/CLI/
release/probe/native run. Earlier intermediate results remain separately labeled.

Integrated full/release/probe checks will cover this change and the next shared
specialist feature together; the preceding fe9 results cover neither. Selected
production and mixed-pillage behavior remain documented simulator profiles.

## Ordinary specialists: focused validation

Candidate patch
`5787520aff2bc555478d56b32a2ba3b31a3a1cf5dd4098043852ec3eaae8a33e`
passed **139 tests across the library and 11 integration targets**, including 14
new specialist tests, and strict scoped Clippy. Coverage includes all ordinary
families/counts, worship/plant alternatives, replacements/custom definitions,
operational capacity, modifiers and power, local/regional separation, observations,
assignment/rejection RNG, population loss/capture/deletion, actual pillage and
production repairs, snapshots, all six turn-yield sinks and frozen completion.

Root verified six changed blobs against current trade-integrated source and all
197 compiled inputs against the candidate's fe9 base plus patch, as well as 12
executables and three logs. Artifacts:
`/tmp/c6sim-ordinary-specialists.{patch,report.md,hashes.json}`;
inventory SHA-256
`4abbe5fac7312289f58dc2e978acd3a441602bd68a648268f92916926000167f`.
Original final logs: `/tmp/c6sim-specialists-related.log`,
`/tmp/c6sim-specialists-strict.log`. Initial power/regional fixture failures are
explicitly labeled tool-output transcriptions, not preserved original full logs;
their corrected assertions retain complete output expectations. Shared target/
jobs2/incremental0/dev+test-debug0, temporary `autobins=false` before the first
build, metadata `c6sim-specialists-fe9b16f`; selective export removed. No agent
full/CLI/release/probe/native run.

Root's mechanics48 and installed specialist fields change rules identity without
changing Game schema32. Combined committed full/release/probe checks for this
feature and trade capacity remain pending. Full official gameplay is incomplete.

## Trade capacity and specialists: integrated validation

Production source `b72642b60f051882725acf3bae138f2ce4909391`
(schema32/mechanics48) passed **1,601 tests across 169 targets**, zero failed or
ignored, doc tests (zero), and strict all-target Clippy. This jointly validates
trade-capacity source 9a and the specialist feature. Logs:
`/tmp/c6sim-final-check-bpi_8q8r/{tests,docs,clippy}.log`; metadata
`c6sim-final-b72642b60f05`. Locked commands, committed selective export, shared
target/jobs2/incremental0/dev-debug0 follow the existing root procedure. Temporary
sources were removed after terminal success; closed generated debug outputs were
then reclaimed. No extra broad-fixture migrations or production followups were
needed for this combined source.

Release build, all seven unfiltered unchanged cases, army200 and worker100 passed
at the same source pin. Logs: `/tmp/c6sim-feature-replays-sgetj6uc`; metadata
`c6sim-release-b72642b60f05`. Every game finished with Score at its requested
limit. Work counts changed in five longer trajectories; cases were not filtered,
shortened or forced to match the old trajectories. Executable SHA-256s:

- CLI: `8a74f09434373d6ba3f36e3df8cf995cb4a1ac854f141b40cbe4b0c4abdf0fcd`.
- Army: `f45f88bd16342d11f7789d7ca29e44d2581e6b3977050f583cb1f6ea355e1bd5`.
- Worker: `594418db6e87ee7cbb606c8fb7487e8b1ffc788295eb224505deee38f66327eb`.

| Case | Rounds | Commands | Final units | Seconds |
| --- | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,312 | 58 | 37.715 |
| kupe50 | 50 | 7,318 | 52 | 37.219 |
| named150 | 150 | 23,886 | 100 | 161.482 |
| unique100 | 100 | 15,767 | 73 | 91.239 |
| districts100 | 100 | 15,951 | 82 | 92.953 |
| formations100 | 100 | 15,898 | 76 | 94.999 |
| dual100 | 100 | 15,697 | 79 | 90.036 |

Army decision-frame microseconds were 4103.368/6717.417 (24×16, 0/128 added)
and 4306.426/7412.846 (36×24), with unchanged command counts. Worker frames were
12013.472/13404.955/15461.429 microseconds for 0/8/24 Builders and 0/149/448 work
choices. Both probes passed query/admission/state/RNG assertions; raw logs retain
all columns and the previously disclosed worker stock-policy setup remains.
Shared-host/compiler overlap and changed trajectory work prevent a controlled
causal speed comparison. These probes do not stress large specialist inventories;
focused/full tests cover the new assignment and settlement behavior. District
pricing remains off-tree and excluded. Full official gameplay is incomplete;
no original-engine comparison was performed.

## District pricing: focused validation

Candidate patch
`2f4861e16e72f12138b73177dec214b28fa799e5743d95005e7ed2f0aefc53a8`
passed **57 tests across five related targets**, including 13 new pricing tests,
and strict scoped library/test Clippy. Tests execute reservations, fractional
thresholds, deferred/free/unlocking/repeat research refresh, fresh/Ready/restore
boundaries, both-currency new/placed purchases, retained investment and locks,
observed affordability, missing/invalid context, cycle rejection, owner changes,
custom definitions and complete-state/RNG atomicity.

Root review required explicit replacement-cycle rejection, once-only initialization
that preserves Ready history, and observable incompleteness for missing/invalid
pricing facts. The final 57-test/strict checks include those changes. Canonical
validation checks both rules and historical owner coverage. Root verified all
191 compiled local inputs, five final executables, eight logs, 12 depfiles and
12 fingerprints before its schema33/mechanics49/documentation edits.
Artifacts: `/tmp/c6sim-district-pricing.{patch,report.md,hashes.json}`;
inventory SHA-256
`875d244aef004f93fcbe37b78049d8d6aeaf6d8edd6754b3da961a149c6c5792`.
Final logs: `/tmp/c6sim-district-pricing-review-related.log` and
`/tmp/c6sim-district-pricing-review-clippy.log`. Initial exhaustive-constructor
compile failure and intermediate results remain separately recorded. Shared
target/jobs2/incremental0/dev+test-debug0, temporary `autobins=false` before the
first build, metadata `c6sim-district-pricing-b72642b`; source export removed.
No agent full/CLI/release/probe/native run.

Integrated committed full/release/probe validation remains pending. The prior
b726 results exclude district pricing. Historical refresh, first-family fresh
purchase and retained foreign-unique behavior are explicit simulator profiles;
full official gameplay remains incomplete.

## District pricing: frozen integrated results

Production source `a40c4ea07428853a7ca5d200565fca1f31c8a574`
(schema33/mechanics49) completed the full no-fail-fast test run with **1,600
passing and 14 failing tests across 170 targets**, zero ignored. All 14 failures
were `Snapshot("missing or malformed district pricing history")` in four targets:
bankruptcy, citystate_policy_income, outpost_quests and shared_conversion_rules.
Their synthetic helpers append players after setup without registering the new
owner's required history. Original assertions remain pending scoped fixture
repair; no production divergence was established by these failures. Raw frozen
log: `/tmp/c6sim-final-check-libluln1/tests.log`, metadata
`c6sim-final-a40c4ea07428`, locked committed-source root procedure. **Doc tests
and all-target Clippy were not run** because the script stops after a failed
test stage. The prior scoped Clippy pass is not a substitute for those checks.

The release build, all seven unfiltered unchanged cases, army200 and worker100
passed at this same source pin. Logs:
`/tmp/c6sim-feature-replays-52u_bu2i`; metadata
`c6sim-release-a40c4ea07428`. Every game finished with Score at its requested
limit, with the same command/unit counts as b726. Executable SHA-256s:

- CLI: `09aff07ab6a3316f88ed1e54da698c561c4f1835ceee233f6e2f55e478f87e46`.
- Army: `c69abff3a0c67ed51e23e0f1ed20bdf34aef0fbbcafa9dddcf1c95ab55596e61`.
- Worker: `fba9b00f2275ecac1be3c91faecf54c3fbf5f47707dcf3f1abc164f2d2804455`.

| Case | Rounds | Commands | Final units | Seconds |
| --- | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,312 | 58 | 37.029 |
| kupe50 | 50 | 7,318 | 52 | 37.182 |
| named150 | 150 | 23,886 | 100 | 158.328 |
| unique100 | 100 | 15,767 | 73 | 92.648 |
| districts100 | 100 | 15,951 | 82 | 92.043 |
| formations100 | 100 | 15,898 | 76 | 92.847 |
| dual100 | 100 | 15,697 | 79 | 89.456 |

Army decision-frame microseconds were 3906.838/6194.556 (24×16, 0/128 added)
and 4328.123/7040.589 (36×24). Worker frames were
12542.424/14079.010/16103.618 microseconds for 0/8/24 Builders and 0/149/448 work
choices. Probe command counts and query/admission/state/RNG assertions passed;
raw logs retain all columns and the disclosed worker stock-policy setup remains.
Shared-host/compiler overlap prevents a controlled speed claim. These cases do
not force a large discounted district empire; focused pricing tests supply those
mechanical checks. Temporary root exports were removed, then closed generated
debug outputs reclaimed; source pins and actual logs remain. Capture-normalization
work is off-tree and excluded. Full official gameplay is incomplete; no native
comparison was performed.

## District pricing: explicit fixture-owner registration

The four failing target helpers now refresh pricing only for newly appended NPC
or city-state owners. Existing owners' delayed/zero history and every original
test assertion remain unchanged. Fez setup accepts the actual Ruleset explicitly.
The patch changes only bankruptcy, citystate_policy_income, outpost_quests and
shared_conversion_rules test fixtures; production sources are unchanged.

Candidate
`cfd1732d6f5612c03e8b7e03e9bcb25a8544c50f2c09ec5774f445ed3ffce6bb`
passed **60 tests across those four targets plus district_pricing**, including
all 14 frozen restore failures, and scoped strict Clippy. Root verified 191
compiled inputs, including all 183 production inputs byte-equal to a40, five
executables, three logs and 12 depfile/fingerprint pairs before integration.
Artifacts: `/tmp/c6sim-district-pricing-contract.{patch,report.md,hashes.json}`;
inventory SHA-256
`92b04c93ae65d9f5c6b3c43756cd195e0ed19d353d0b68fac2a32a50b02efeeb`.
Shared target/jobs2/incremental0/dev+test-debug0, temporary `autobins=false`,
metadata `c6sim-district-pricing-contract-a40c4ea`; source export removed.
Root full/doc/all-target Clippy retry remains pending. The a40 seven-case release
and probe results above remain tied to that unchanged production source; they
are not relabeled as a new executable run for fixture-only changes.

## District pricing: full fixture-contract validation

Committed fixture-only descendant
`c3771d25d1daab85bbbe1ada550e5b6ddf2b0b31` passed **1,614 tests across 170
targets**, zero failed or ignored, doc tests (zero), and strict all-target
Clippy. All 14 frozen a40 failures pass without changing their assertions or
production rules. Logs:
`/tmp/c6sim-final-check-hpckpq5_/{tests,docs,clippy}.log`; metadata
`c6sim-final-c3771d25d1da`. Locked commands, committed selective export, shared
target/jobs2/incremental0/dev-debug0 follow the existing root procedure. Temporary
sources removed after terminal success, then closed generated debug outputs
reclaimed; committed code and original logs remain.

Production remains byte-identical to a40; schema33/mechanics49 and the passing
seven-case release/army200/worker100 observations above therefore retain their
original a40 source/executable identity. No duplicate release batch was run for
four synthetic fixture changes and documentation. Capture normalization remains
off-tree and excluded. Full official gameplay and native equivalence remain
unproven; this is independent simulator validation.

## Captured infrastructure: focused validation

Candidate patch
`56c778cacd4cf6bbdab0a68a7ddf7cd193b4085297de9425ef33680b2b3a0c23`
passed **277 tests across 23 targets**, zero failed or ignored, including 19 new
feature tests. Final strict Clippy passed for the library, final feature target
and changed Cothon target; this is not an all-target Clippy claim. Tests cover
real combat/disposition, treaties, loyalty/unrest, preserved investments/status,
recipient completion once, nested aliases, specific removal cleanup, compatible
and reserve works, Medici/Film Studio slots, age constraints, observations,
snapshot continuation and rejected-command full-state/RNG purity.

Root review removed duplicate graph validation and divergent removal/investment
handling, preserved valid alias ancestry and foreign-only removal, restored
Medici family slots and Art age, and closed silent automatic-rebellion failure.
Constructor and demand-bounded end-turn preflight share actual sequencing and
include due unrest with a conservative roster-loss view. Intermediate compile,
driver, alias, Clippy and invalid-Cothon fixture failures remain separately
recorded; the final source includes every review correction.

Root verified all 52 changed blobs, 211 compiled local inputs, 25 depfiles,
two library fingerprints, three library artifacts, 23 executed binaries and
19 logs before its schema34/mechanics50/doc edits. Artifacts:
`/tmp/c6sim-captured-infrastructure.{patch,report.md,hashes.json}`;
inventory SHA-256
`080214c6f98f84ce5f19805893c97a7d73d7f3d37dfec9bc3d25c4fb46a649a4`.
Final logs: `/tmp/c6sim-captured-infrastructure-final-tests.log` and
`/tmp/c6sim-captured-infrastructure-final-clippy.log`. Shared target/jobs2/
incremental0/dev+test-debug0, export-only `autobins = false` after the edition
line before the first build, metadata `c6sim-captured-infrastructure-a40c4ea`.
Temporary source export removed. No agent full/CLI/release/probe/native run.

Integrated committed full/release/probe checks remain pending. Prior c377 full
and a40 release observations exclude this transition/location change. Native
equivalence and full official gameplay remain incomplete.

## Captured infrastructure: integrated run and contract failures

Production source `06e3bd5a2c5e1d557704187ade7898663892b7a4`, schema34 /
mechanics50, completed the locked all-target no-fail-fast run with **1,628
passing tests and five failures across 171 targets**, zero ignored. Logs:
`/tmp/c6sim-final-check-fcw7yv3e/tests.log`, SHA-256
`b07f3ddfd38f051b2956c92de5380671ab6bce72e8208f7940765430f57b2221`.
Documentation tests and all-target Clippy were **not run** after these failures.
The existing root committed-source procedure used shared target/jobs2/
incremental0/dev-debug0 and metadata `c6sim-final-06e3bd5a2c5e`; its temporary
source export was removed after terminal failure. Only the closed generated
outputs were reclaimed afterward; source and logs remain.

The five failures were former foreign-unique retention assumptions in
`district_pricing`, `grand_bazaar`, `lavra_borders`, `ordinary_trade_capacity`
and `sukiennice`. Common transfer now converts their installed identities to
the recipient's replacement or base definition. The raw failures remain in the
log; `/tmp/c6sim-capture-full-first-divergences.txt` summarizes them. A narrow
test-contract correction is being validated without changing production rules.
The failed run is not relabeled as passing.

The same production source passed the unchanged **seven release games,
army-query 200-iteration probe and worker-query 100-iteration probe**. Logs:
`/tmp/c6sim-feature-replays-cdipzdf6`. Locked release CLI and both examples used
the shared target, incremental0 and metadata `c6sim-release-06e3bd5a2c5e`.
Executable hashes were recorded before execution:

- CLI: `fde2486280d95d421c3224c0334bea27c1b02ff6413cd439425802bbf907f7ee`.
- Army probe: `41d389518d3506558039cc9066a0ac927c85f4fbb160edbea25f87d7d7b7f29c`.
- Worker probe: `451790839db20d0e5a2c07c25aee69a54d09d617d4eb1632a96daf916845576f`.

All games used seed1, 24×16, four majors, two city-states, barbarians enabled,
one game, benchmark and JSON output, with the existing roster/turn arguments:

| Case | Turns | Commands | Final units | Wall seconds |
| --- | ---: | ---: | ---: | ---: |
| named50 | 50 | 7,312 | 58 | 37.67 |
| kupe50 | 50 | 7,318 | 52 | 37.27 |
| named150 | 150 | 23,886 | 100 | 160.25 |
| unique100 | 100 | 15,767 | 73 | 93.80 |
| districts100 | 100 | 15,951 | 82 | 92.69 |
| formations100 | 100 | 15,898 | 76 | 94.26 |
| dual100 | 100 | 15,697 | 79 | 89.67 |

Each finished at its configured score limit. Command and unit counts match the
prior a40 trajectories. This does not measure dense ownership conversions or
prove rule equivalence. Army decision-frame times for 0/128 added units were
4,046.811/6,253.867 microseconds at 24×16 and 4,424.521/6,833.682 at 36×24.
Worker frames for 0/8/24 Builders were 12,258.032/14,285.687/16,019.375
microseconds, with 0/149/448 legal work choices. All probe assertions passed.
Concurrent development and shared-host load preclude a causal performance
conclusion. Full official gameplay remains incomplete; the forthcoming
fortification and governor-memory features are excluded from this source.

The five-target fixture follow-up passed **46 tests**, zero failed or ignored,
and strict library plus all five affected-test Clippy. It changes only the five
regression functions and narrow trait documentation: pricing retains physical
identity, damage and locked cost; Bank/Market retain their ordinary income,
Merchant points and specialist slots; Lavra has a real Russian return-transfer
positive case; final Market pillage/repair/removal retains capacity behavior;
route cancellation, establishment and serialized continuation remain exercised.
Production, schema and mechanics are unchanged.

Root verified six changed blobs, 191 compiled local inputs (all 184 production
inputs equal to 06e3), seven depfiles, two library fingerprints, three library
artifacts, five executed binaries and five logs before integration. Artifacts:
`/tmp/c6sim-capture-contract.{patch,report.md,hashes.json}`; inventory SHA-256
`78d9a2a6a435db0180db96f89585a13dc5e2c2c3bc169093a7d52f073829e473`.
Final logs: `/tmp/c6sim-capture-contract-final-tests.log` and
`/tmp/c6sim-capture-contract-final-clippy.log`. Export-only `autobins=false`,
shared target/jobs2/incremental0/dev+test-debug0 and metadata
`c6sim-capture-contract-06e3bd5`; temporary export removed and cache ownership
released. Full integrated test/doc/all-target Clippy retry is pending. The
release results above retain their actual unchanged 06e3 production identity;
no duplicate release batch is needed for these test/documentation changes.

## Captured infrastructure: full contract validation

Committed fixture-only descendant
`a27e1d12355ffd952ed71a4f7120aaa8871a4d47` passed **1,633 tests across 171
targets**, zero failed or ignored, documentation tests (zero), and strict
all-target Clippy. The five frozen 06e3 failures now pass under the final
recipient/base identity contract, with the ordinary building roles and physical
history assertions described above. No production guard or rule was changed
to obtain this result.

Logs: `/tmp/c6sim-final-check-7ny3ghhs/{tests,docs,clippy}.log`; SHA-256 values
respectively `6c5960b2639ddbd3d895548d7c2f47932a286f88d259285d8464f03d452fe77b`,
`6f3bc29d28b2a5b91bafa09c40b633911d97f9a477cea610384cca4efd674e7d`,
and `96668ae4626b74f10a44d852392ec75c9510ccc128b1a989cdb70bc8b938bcd0`.
The locked committed-source root procedure used shared target/jobs2/
incremental0/dev-debug0 and metadata `c6sim-final-a27e1d12355f`. Its temporary
selective source export was removed after success. Closed generated debug
outputs were reclaimed afterward; committed source and canonical logs remain.

Production remains byte-identical to 06e3, schema34/mechanics50. The passing
seven-case release and army200/worker100 observations retain that original
06e3 source/executable identity. Fortification combat/recovery and governor
return-memory work remain separate unintegrated candidates, excluded from
this validation. Complete official gameplay and native equivalence remain
unproven; these are checks of the independently authored simulator profile.

## Governor return memory: focused validation

The candidate based on `a27e1d12355ffd952ed71a4f7120aaa8871a4d47` passed
**159 tests across ten targets**, including six new command/round scenarios,
and strict library plus new-target Clippy. All eight governors exercise their
3/5-round thresholds and return behavior; cases cover partial stays,
displacement, promotions, neutralization, lifecycle reset, snapshots, query/RNG
purity, immediate versus established effects, Amani and hidden foreign history.
The final privacy regression retains a known historical city while removing
current visibility, then checks both observation paths across unseen transfer
and removal; an earlier test covered only unknown IDs and was strengthened.

The first compiler/API migration failure and six initial fixture-admission
failures remain in their original logs. The latter came from removing setup
units while retaining their geography grants; preserving initial registries
fixed the fixture without changing production guards. Earlier passing candidate
identities remain distinct from the final corrected test source.

Final logs: `/tmp/c6sim-governor-memory-review2-tests.log` and
`/tmp/c6sim-governor-memory-review2-clippy.log`. Root verified 21 changed blobs,
197 compiled local inputs, 162 dependency source inputs, 75 compiler outputs,
164 fingerprints and 19 logs/input manifests, plus the full patch and two-file
review delta. Artifacts: `/tmp/c6sim-governor-memory.{patch,report.md,hashes.json}`;
final inventory SHA-256
`969944b0a339cc0b11cf54d8afa64e083d57adb259ff99fab9e46ea6d3f7c95e`.
Builds used shared target/jobs2/incremental0/dev+test-debug0, export-only
`autobins = false` immediately after `[package]`, and metadata
`c6sim-governor-memory-06e3bd5`. Temporary source/helpers were removed after
checks; no agent full/CLI/release execution occurred.

Root's integration advances mechanics51 while retaining schema34; the scoped
candidate was compiled with its actual mechanics50 identity before that explicit
version edit. Integrated full/release/probe validation is pending, to include
the separate fortification feature. Prior a27 full and 06e3 release observations
exclude governor-memory behavior. Numerical return/partial-stay/ownership rules
remain the documented simulator profile, not native or full-game equivalence.

## Fortified sites: focused validation and governor integration

The final fortification candidate based on a27 passed **322 tests across 25
targets**, zero failed or ignored: 28 library tests, 27 new feature tests,
263 affected regressions and four scenarios. The military matrix executes and
snapshot-replays 80 real captures across prior/captor Steel flags, five physical
wall tiers and positive/depleted outer HP. Strict library plus all 24 selected
integration-target Clippy passed. Ordinary/air/WMD attacks, protection, independent
shots, construction, finite repair/pause/overflow, peaceful transfer, conquest,
role changes and actual Oppidum production/fuel-power loss and production repair
are covered. Numerical profiles remain approximate.

Root verified 56 candidate blobs, 216 compiled local inputs, 52 fingerprints,
52 depfiles, 25 executed binaries and 26 canonical logs, plus the build manifest,
source freeze, patch and report. Artifacts:
`/tmp/c6sim-fortified-sites.{patch,report.md,hashes.json}`; inventory SHA-256
`ec937217f99d280de04086e4ef477f6cd278e1da15ca7b16b367cf5f2e57599b`.
Final logs are under `/tmp/c6sim-fortified-sites-evidence/logs/`:
`c6sim-fortified-final-test-02.log` and
`c6sim-fortified-final-clippy-02.log`. The owner used shared target/jobs2/
incremental0/dev+test-debug0, export-only autobins=false and metadata
`c6sim-fortified-sites-06e3bd5`. Temporary source/helpers were removed and
cache ownership released. Intermediate failures remain in canonical logs.

Root preserved the existing capture/governor validation history, excluding the
candidate's unrelated performance-document deletion. Its other 55 owned paths
were integrated, with exact three-way preservation of committed governor changes
in Engine, lifecycle, model, visibility and Babylon fixtures. No whole source
archive was retained. Root advances schema35/mechanics52 after the candidate's
actual schema34/mechanics50 focused checks; those candidate identities are not
relabeled. The committed combined full/doc/all-target Clippy and unchanged
seven-case release/probe runs remain pending. Prior mainline results exclude
these new behaviors. Complete official gameplay and native parity remain unproven.
