# Performance

This standalone model approximates Civilization-inspired gameplay. These numbers
measure implemented rules, external random major policies and explicit NPC
policies. They do not measure complete Civilization VI gameplay or establish
native parity.

## Reproduce

```sh
cargo build --release --bin c6-sim --example query_bench
target/release/c6-sim --seed 1 --turns 50 --width 24 --height 16 --players 2 --city-states 2 --barbarians true --games 3 --benchmark --json
target/release/c6-sim --seed 1 --turns 150 --width 24 --height 16 --players 2 --city-states 2 --barbarians true --games 3 --benchmark --json
target/release/examples/query_bench 1000
```

`--games 3` runs consecutive seeds 1, 2 and 3. Repeat each self-play command twice.
CLI timing includes world setup, observations, legal-action enumeration, policy
selection and command execution. It excludes compilation and summary printing.
No `--save` or `--load` is used here. Actions count accepted commands, including
choices and explicit end-turn commands. A round traverses all active players;
`total_turns` sums completed round counters across games, not player activations.

Measurements use Cargo's default optimized release profile, Linux x86_64,
`rustc 1.98.1 (48a229cea 2026-09-01)`, LLVM 22.1.8, and a KVM guest exposing 12
AMD EPYC 7642 vCPUs. Single-process runs are not pinned; other development work
can affect timings. Rules identity is `c6-sim-stock-v1`. Date: 2026-11-10.

## Recorded baseline

All compiled sources and benchmark code were committed at
`268d7f0f2bc4c32b7ca6c5761413116329711083`; only this report was untracked during
measurement. There were no source changes during the build or runs. Later production fixes
may be descendants of this measured pin; timings are tied to this pin. CLI binary
SHA-256: `9dd11bf67b2e80252a78f586685b877059883f436742fb34ee15cbe32ad177e6`.

| Rounds/game | Games | Total commands | Elapsed seconds, run 1 / 2 | Commands/s, run 1 / 2 |
| --- | --- | --- | --- | --- |
| 50 | 3 | 7,712 | 2.332 / 2.285 | 3,307 / 3,374 |
| 150 | 3 | 32,152 | 12.973 / 12.910 | 2,478 / 2,490 |

Every game completed with a score victory at its configured round limit. Both
repetitions produced identical gameplay summaries. All games had five players
and four cities. Per-seed results are retained here to detect policy/gameplay
changes that would make timing comparisons misleading:

| Round limit | Seed | Commands | Final units | Winner player ID |
| --- | --- | --- | --- | --- |
| 50 | 1 | 2,506 | 10 | 1 |
| 50 | 2 | 2,417 | 13 | 1 |
| 50 | 3 | 2,789 | 17 | 0 |
| 150 | 1 | 10,391 | 12 | 1 |
| 150 | 2 | 10,387 | 30 | 1 |
| 150 | 3 | 11,374 | 19 | 0 |

Query timings below are microseconds per call, from one sequential probe run
following self-play. Every actor knows the full board; there are five players,
eight starting units, and two city-state cities in these setup-only stress fixtures.

| Board | Total units | Legal commands | Decision µs | Observe µs | Refresh all players µs | JSON snapshot µs |
| --- | --- | --- | --- | --- | --- | --- |
| 24×16 | 8 | 23 | 44.4 | 30.7 | 18.6 | 1,366 |
| 24×16 | 72 | 98 | 170.8 | 30.9 | 240.8 | 1,401 |
| 24×16 | 264 | 201 | 696.6 | 47.1 | 576.5 | 1,501 |
| 48×32 | 8 | 23 | 38.7 | 99.3 | 21.2 | 4,679 |
| 48×32 | 72 | 83 | 173.0 | 109.2 | 307.5 | 4,576 |
| 48×32 | 264 | 310 | 1,133.9 | 126.2 | 1,180.9 | 4,593 |

The concrete scaling concerns are dense-army decision enumeration and visibility
refresh. Observations and snapshots grow with known terrain. The small starting
army does not establish late-game throughput; the synthetic dense army does not
establish late-game gameplay performance. This baseline includes the delivered
attack prefilter, removal of duplicate observation map copies, and borrowed JSON
snapshot serialization. Earlier runs used evolving mechanics and different action
counts, so no before/after speedup is claimed.

## Scope of the query probe

`examples/query_bench.rs` uses seed 42, two major players, two city states and
barbarians, varying 24×16/48×32 boards and 0/64/256 extra warriors. Added warriors
are synthetic stress data: positions can overlap or be unsuitable terrain. This
is an allocation/query scaling probe, not a legal late-game fixture. Every player
initially knows and sees every tile to stress observation copies and legal target
enumeration. Legal-command counts therefore differ from normal hidden-map play.

Each operation has three warmup calls; decision, observation and visibility use
1,000 timed iterations, JSON snapshots use 20. Setup and fixture construction are
excluded. Visibility refresh runs after immutable queries and returns visibility
to sight-derived values; known terrain remains full. Snapshots include all five
players' knowledge and the rules fingerprint. The probe checks that all RNG
streams remain unchanged. Visibility refresh changes derived knowledge, so it is
reported separately from pure queries. These timings are not a sampled profile
of self-play, and their percentages cannot be extrapolated to a full game.

## Sight-only visibility refresh

On 2026-11-21, the release build at `31914e35de35` and a build with the sight
query and direct-sight scan changes each ran `query_bench 300` three times on
the same pinned virtual CPU with rustc 1.98.1. The probe reported identical
legal-command and known-tile counts, and its RNG assertions passed.

| Board | Total units | Baseline refresh µs, min–max | Updated refresh µs, min–max |
| --- | --- | --- | --- |
| 24×16 | 10 | 113–115 | 99–308 |
| 24×16 | 74 | 864–1,101 | 779–1,835 |
| 24×16 | 266 | 2,231–2,385 | 1,951–3,708 |
| 48×32 | 10 | 145–171 | 136–412 |
| 48×32 | 74 | 1,175–1,227 | 1,155–2,478 |
| 48×32 | 266 | 4,476–14,169 | 4,093–9,695 |

The fastest run per fixture took 2–13% less time after the change. Other
development builds ran on the shared host, and the wide ranges limit the
precision of the comparison. These measurements cover the synthetic refresh
probe.

## Repeated visibility refresh

Sight sources trace line of sight for plots still missing from their owner's
current sight. The contact scan tests entity visibility for unmet foreign
owners and retains the original player, unit and city visitation order for
first-meet effects.

On 2026-11-21, release builds from `ec478d924ab9` and the same sources with these
changes each ran `query_bench 200` three times, interleaved on vCPU 9 of the
same AMD EPYC 7642 guest with rustc 1.98.1. Legal-command and known-tile counts
matched in every fixture, and the probe's RNG assertions passed.

| Board | Total units | Baseline refresh µs, median (range) | Updated refresh µs, median (range) |
| --- | --- | --- | --- |
| 24×16 | 10 | 102.2 (99.0–102.3) | 93.3 (93.3–100.9) |
| 24×16 | 74 | 772.1 (750.1–788.7) | 733.3 (732.6–735.2) |
| 24×16 | 266 | 1,765.7 (1,751.5–1,790.2) | 1,477.5 (1,449.5–1,545.6) |
| 48×32 | 10 | 131.2 (129.5–134.8) | 121.5 (120.8–127.1) |
| 48×32 | 74 | 1,072.0 (1,048.5–1,091.6) | 1,091.0 (1,072.7–1,097.3) |
| 48×32 | 266 | 3,913.7 (3,891.6–4,736.8) | 3,960.7 (3,931.5–4,030.9) |

Median refresh took 5–16% less time on the smaller board and 7% less on the
larger starting fixture. The two denser large-board fixtures had overlapping
ranges and medians 1–2% higher. These measurements cover repeated refresh on
synthetic fixtures, and variability on the shared host limits precision.

## Tactical attack discovery

The optional hostile probe uses the same boards, seed, and unit placement as
the default query probe. The two major players start at war and the added
warriors are ready to attack. `attack_targets` counts targets across all attack
families from the same observation. `tactics_us` times tactical action
enumeration with that observation already built. `decision_us` includes the
rest of decision enumeration and observation construction.

```sh
cargo build --release --example query_bench
taskset -c 4 target/release/examples/query_bench 120 --hostile
```

Dense observations lazily index visible enemy units, cities, and fortified
districts by plot. The mode's range bounds the plots examined. Candidates are
then visited in observation order and evaluated by the existing combat
assessment. Small observations and modes whose ranges would require many row
lookups use a linear scan.

On 2026-11-21, the same hostile probe ran three times against production at
`b8459cb37f1e` and three times with the attack discovery change. Both builds
used the default release profile and rustc 1.98.1 on the same pinned AMD EPYC
7642 virtual CPU. Each run used 120 timed decision and tactical calls per
fixture. Legal-command, attack-target, and known-tile counts matched. The RNG
assertions passed throughout.

| Board | Total units | Legal commands | Attack targets | Tactical baseline µs, median (range) | Tactical updated µs, median (range) | Decision µs, median before / after |
| --- | --- | --- | --- | --- | --- | --- |
| 24×16 | 10 | 29 | 0 | 3.15 (3.02–3.20) | 2.99 (2.87–3.09) | 1,241 / 1,240 |
| 24×16 | 74 | 143 | 3 | 184 (182–187) | 71 (64–141) | 2,484 / 2,464 |
| 24×16 | 266 | 391 | 30 | 2,558 (2,490–2,756) | 776 (753–1,607) | 13,797 / 12,201 |
| 48×32 | 10 | 29 | 0 | 3.05 (3.04–3.12) | 3.02 (3.00–3.02) | 1,694 / 2,173 |
| 48×32 | 74 | 127 | 1 | 183 (181–184) | 81 (63–149) | 3,040 / 3,005 |
| 48×32 | 266 | 467 | 1 | 2,545 (2,503–2,620) | 700 (683–1,492) | 16,417 / 14,241 |

Median tactical enumeration took 70–72% less time at 266 units. Other
development builds ran on the shared host and widened the timing ranges.
Dense full-decision timings overlapped between builds and include work from
other action families. The probe measures a synthetic query workload with a
fully visible board.

## Nearby tactical choices

```sh
cargo build --locked --release --example query_bench
taskset -c 6 target/release/examples/query_bench 600 --local-tactics
```

The probe times the tactical menu from a prebuilt observation of a synthetic
48×32 board. Each cluster has a co-located Warrior and Builder, an adjacent
Warrior ready to form a Corps, and a visible enemy Settler. An enemy Slinger
guards the Settler in half of the clusters. The probe counts all three kinds of
orders and checks the serialized tactical families and RNG streams across
queries.

A CPU-clock sample at `0891e94` concentrated in tactical enumeration, including
string comparisons and hex distance checks. Dense observations now lazily
index disclosed units by plot for escort, formation and civilian capture
candidates, including capture blockers. The index returns entries in observation
order and accounts for distinct public and owned positions on imported views.
The existing tactical rules evaluate each candidate. Observations with fewer
than 32 disclosed units use linear scans.

On 2026-11-22, release builds at `0891e94` and with this change ran three
interleaved trials on vCPU 6 of the AMD EPYC 7642 guest with rustc 1.98.1.
Each trial timed 600 menus per fixture. Ordered menu checksums and command
counts matched, and the RNG assertions passed.

| Owned / disclosed units | Escort / formation / capture orders | Baseline µs, median (range) | Updated µs, median (range) |
| --- | --- | --- | --- |
| 6 / 10 | 2 / 4 / 1 | 10.46 (10.45–14.97) | 9.52 (9.29–21.49) |
| 36 / 60 | 12 / 24 / 6 | 113.28 (111.28–170.05) | 52.29 (50.41–52.95) |
| 252 / 420 | 84 / 168 / 42 | 3,291.73 (3,240.16–3,580.43) | 484.07 (457.86–484.48) |

Median tactical query time fell 54% at 60 disclosed units and 85% at 420.
The sparse timing ranges overlap.

For stock self-play seeds 1–3 on a 24×16 board with a 50-round limit, the two
builds produced byte-identical ordered action spaces, selected commands,
execution reports and final snapshots across 17,054 actions. The snapshots
include all RNG streams. Two interleaved CLI benchmark runs per build took
37.73 and 37.43 seconds at baseline, and 37.46 and 37.44 seconds with the update.

## Pillage and Coastal Raid discovery

The tactical menu uses its existing per-plot unit index to check for guards
at district and building targets and to find possible civilian targets for
Coastal Raid. The checks use disclosed unit positions and preserve observation
order. A baseline CPU-clock profile attributed 43% of 737 samples to the
Coastal Raid civilian scan and 5% to district target selection.

On 2026-11-22, release builds at `f5b3f31` and with the update ran five
interleaved trials on vCPU 7 of an AMD EPYC 7642 guest with rustc 1.98.1.
The temporary probe placed 2, 12, or 84 separated coastal groups on a 48×32
board. Each group included an owned Privateer and Warrior, two hostile Campus
districts, and five disclosed enemy units. An enemy military unit guarded one
of the districts in every second group.

Each trial timed 1,500 calls to `tactics::action_options` per fixture after
three warmups. The timings measure tactical menu construction from a prepared
observation. Ordered checksums of the complete families matched across both
builds, including an imported observation with a repeated civilian ID and
different disclosed and owned positions. Gameplay, map, and policy RNG states
matched before and after the probe. Other builds ran concurrently on the
shared host.

| Owned units | Disclosed units | Ordered checksum | Imported checksum | Baseline µs, median (range) | Updated µs, median (range) |
| --- | --- | --- | --- | --- | --- |
| 4 | 14 | `8c92d9a41f304b8a` | `6aaec97bcc7b9e70` | 18.795 (18.747–19.085) | 17.678 (17.540–18.593) |
| 24 | 84 | `d93d8198c77b5df8` | `cbe3e1578ace702c` | 142.412 (139.383–143.792) | 116.536 (111.968–119.613) |
| 168 | 588 | `c96cc0a73b757ef3` | `f4cf184824b53b8f` | 2,208.278 (2,179.507–2,213.849) | 1,047.877 (1,044.097–1,082.472) |

Median tactical menu time fell by 6%, 18%, and 53% as the fixture grew.

## Production choice discovery

```sh
cargo build --release --example query_bench
taskset -c 5 target/release/examples/query_bench 350 --construction
```

The probe times construction choices from a prebuilt observation on a fully
visible 48×32 board with seed 42. One fixture uses a newly founded city. Two
fixtures expand four owned cities to three rings and population 12. One uses
starting research and the other installs every technology and civic. Each row
includes a checksum of the serialized action families in their original order.

Discovery filters civilization and unlock requirements for districts, and
research requirements and known completion claims for wonders, before generating
layouts. It only evaluates district purchases in the city's disclosed purchase
currency. Placement and queue eligibility still use the existing assessment.

A CPU-clock sample of the release baseline at `cde2692` placed 25% of samples
in string comparison and 7% in civilization replacement lookup. Construction
placement, feature clearing and allocation also appeared among the top samples.

On 2026-11-21, the baseline and updated release builds each ran the probe three
times on the same pinned AMD EPYC 7642 virtual CPU with rustc 1.98.1. Family
counts and ordered checksums matched in all six runs.

| Cities | Territory plots | Research | Families | Ordered checksum | Baseline ms, median (range) | Updated ms, median (range) |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 7 | Starting | 5 | `38d539d4d597ebcf` | 1.947 (1.848–2.225) | 0.679 (0.652–0.714) |
| 4 | 148 | Starting | 24 | `7a3ebec06f85fa35` | 28.061 (27.961–42.495) | 2.699 (2.652–2.718) |
| 4 | 148 | All | 1,816 | `3c91dfcf897e1d15` | 45.787 (43.833–70.375) | 18.339 (18.081–18.375) |

Median elapsed time fell by 60–90% across these fixtures. Other development
builds were running on the host, which widened timing ranges. Observation
construction and the rest of decision enumeration were outside the timed region.

## District and wonder placement discovery

```sh
cargo build --locked --release --bin c6-sim --example query_bench
taskset -c 5 target/release/examples/query_bench 350 --construction
taskset -c 5 target/release/c6-sim --seed 1 --turns 212 --width 32 --height 20 --players 3 --city-states 1 --barbarians false --start-era renaissance --games 2 --benchmark --json
```

A CPU-clock sample of the construction probe at `9a15f12` found district
unlock checks, civilization placement traits, and eager formatting of wonder
requirements on 8%, 8%, and 6% of recorded stacks, respectively. Renaissance
self-play spent about 11% of its sampled stacks in production choice discovery.

Discovery reuses the owner's district unlocks and placement traits across
cities and applies Start Era wonder restrictions before generating layouts.
Each placement reuses its target tile, and wonder checks format detailed
reasons on rejection or when recording the first uncertainty.

On 2026-11-22, default release builds at `9a15f12` and with this change ran
three interleaved trials each on vCPU 5 of the AMD EPYC 7642 guest with
rustc 1.98.1. For the supplemental Renaissance row, the four-city query probe
installs technologies and civics through the Renaissance in place of the full
catalog. Family counts and ordered checksums matched in every trial.

| Cities | Research | Families | Ordered checksum | Baseline µs, median (range) | Updated µs, median (range) |
| --- | --- | --- | --- | --- | --- |
| 1 | Starting | 5 | `38d539d4d597ebcf` | 106.0 (95.2–161.6) | 91.6 (90.4–93.6) |
| 4 | Starting | 24 | `7a3ebec06f85fa35` | 325.6 (323.9–325.7) | 272.7 (267.6–274.8) |
| 4 | Through Renaissance | 1,433 | `370c41b86d62e20e` | 11,738 (11,717–12,053) | 7,620 (7,465–7,621) |
| 4 | All | 1,740 | `ef3b4d6ce6b45e64` | 17,497 (17,402–18,906) | 11,167 (11,021–11,519) |

The four-city queries took 16–36% less time at the median. The two-seed
Renaissance self-play run completed 2,398 actions and took 6.58 seconds
(6.54–6.65) at baseline and 6.44 seconds (6.35–6.56) with the update. The
end-to-end timing ranges overlap. Across both Renaissance seeds and a 24×16
Ancient start through round 35, replay checksums matched for ordered construction
facts, action spaces, selected commands, execution reports, and final snapshots
including all RNG streams, covering 6,487 actions.

## Trade order discovery

```sh
cargo build --release --example query_bench
taskset -c 7 target/release/examples/query_bench 8 --trade
```

The probe times the trade observation on a fully known 64×40 synthetic board
with seed 42.
The 24-city cases include domestic and foreign destinations both within and
beyond range. The coastal board adds a sea channel, Shipbuilding and trading
posts on the opposite bank. The two-city case has one foreign destination six
tiles from the origin. Each row includes a checksum of the complete serialized
order list.

Trade discovery reuses the observation's capacity and computes order choices once
per eligible origin. The shared reachability search retains the greatest
remaining range per plot and domain. It checks remaining candidates individually
when a destination-only port could open another path. Checked commands and
previews use the deterministic weighted itinerary search.

On 2026-11-21, baseline `20b9d24` and the updated release build each ran three
times on the same pinned AMD EPYC 7642 vCPU with rustc 1.98.1.
The complete list counts and ordered checksums matched across all runs.

| Board | Cities | Traders | Origins | Orders | Ordered checksum | Baseline µs, median (range) | Updated µs, median (range) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Land | 24 | 0 | 0 | 0 | `09612b07b5ecb5a5` | 9.33 (9.23–9.39) | 1.23 (1.21–2.70) |
| Land | 2 | 1 | 1 | 1 | `f06b663eeed69fdc` | 2,004 (1,748–2,246) | 71 (54–105) |
| Land | 24 | 1 | 1 | 19 | `28515701c844390a` | 171,908 (154,201–187,039) | 329 (329–577) |
| Land | 24 | 3 | 1 | 57 | `ed76c172c0fa1937` | 416,173 (398,054–473,150) | 331 (323–579) |
| Land | 24 | 3 | 3 | 60 | `4adf9660f9e424c9` | 358,432 (341,698–441,479) | 1,123 (1,039–1,778) |
| Coastal | 24 | 1 | 1 | 28 | `3b08f1cd607b3d84` | 683,321 (518,884–879,214) | 1,061 (1,031–1,730) |

Concurrent development builds widened the timing ranges. These timings cover
only the trade observation.

## Powered Amenity queries

```sh
cargo build --release --example query_bench
target/release/examples/query_bench 300 --power-amenities
```

The probe queries the powered Amenity bonus for every city on a synthetic
48×32 board with seed 42. One player owns four or 24 cities with five districts
each. Coal Power Plants settle Power before new Research Labs add load to some
cities. The fixture with Amenity buildings distributes Shopping Malls, Stadiums,
and Aquatics Centers across the cities.

The query now checks operational buildings, ownership, and district range
before checking Power. Eligible districts in the same source city use the same
Power result, and each query can replay its owner's paid network at most once.

On 2026-11-21, the same probe ran twice against baseline `51191e8` and twice
against the updated query on an AMD EPYC 7642 host with rustc 1.98.1. Each run
timed 300 sweeps after three warmup sweeps. Checksums cover the ordered Amenity
results for every city and matched across all runs.

| Cities | Districts | Amenity buildings | Ordered checksum | Baseline µs/sweep | Updated µs/sweep |
| --- | --- | --- | --- | --- | --- |
| 4 | 20 | Present | `efd3185e588b8c53` | 145–199 | 8.32–9.65 |
| 24 | 120 | Absent | `81d23fd7003c2305` | 12,390–12,538 | 51.0–52.7 |
| 24 | 120 | Present | `33f4db6638c823a4` | 13,145–13,182 | 187–221 |

These timings cover the powered Amenity query. The processes were unpinned and
development builds ran concurrently.

## Research trigger eligibility

```sh
cargo build --locked --release --example query_bench
taskset -c 10 target/release/examples/query_bench 2000 --research-triggers
```

The probe checks one major player's eligibility on a generated 48×32 board
with seed 42. The fresh fixture uses the starting game. The developed fixture
adds six cities for the player and six for a rival, with districts, units,
improvements, completed research, and event history. The checksum covers every
eligible technology and civic in result order. The probe also checks all RNG
streams.

The eligibility pass evaluates conditions only for research that can still
receive a Eureka or Inspiration. It collects owned cities, operational
districts, units, and improvements on first use and reuses those inputs
throughout that player's pass.

On 2026-11-21, baseline `2de51a0` and the updated release build each ran
three times on the same pinned AMD EPYC 7642 vCPU with rustc 1.98.1. Each run
timed 2,000 eligibility queries per fixture after three warmup calls. Counts,
ordered checksums, and RNG checks matched across both builds.

| Fixture | Total cities | Total districts | Total units | Eligible boosts | Ordered checksum | Baseline µs, median (range) | Updated µs, median (range) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Fresh | 3 | 3 | 19 | 0 | `09612b07b5ecb5a5` | 136.92 (136.73–149.49) | 7.29 (7.26–7.39) |
| Developed | 15 | 39 | 91 | 9 | `95c4c1e499565067` | 246.75 (238.20–249.62) | 82.68 (82.50–82.91) |

A second batch with the updated build alongside concurrent compilation
measured 13.04–13.66 µs in the fresh fixture and 169.33–178.02 µs in the
developed fixture. The timed region contains the eligibility query.

## End Turn with contested luxuries

```sh
cargo build --locked --release --example query_bench
taskset -c 8 target/release/examples/query_bench 100 --city-yield-settlement
```

The ordinary fixture founds one city on a generated 24×16 board with seed 42.
The developed fixture places 16 synthetic cities with Campuses, Entertainment
Complexes, and five contested luxury types on a 48×32 board. The timed region
covers `Simulator::execute` for End Turn. Fixture setup, cloning the starting
state, and serializing the ordered command report and resulting game are outside
the timed region.

End Turn shares one owner's luxury assignment while sampling city yields and
Production rates. Growth and subsequent systems use the live Amenity queries.

On 2026-11-21, the baseline `3ab756c` and updated release builds ran three times
each on the same pinned AMD EPYC 7642 vCPU with rustc 1.98.1. Each run timed 100
End Turns per fixture after warmup. The ordered checksums matched in every run.

| Fixture | Cities | Luxury types | Ordered checksum | Baseline µs, median (range) | Updated µs, median (range) |
| --- | --- | --- | --- | --- | --- |
| Ordinary | 1 | 0 | `66e2fe80a466858c` | 511.95 (457.60–608.27) | 446.53 (443.58–455.45) |
| Developed | 16 | 5 | `c55c9fde6fe5b715` | 19,749.58 (19,279.86–20,351.59) | 7,354.39 (7,213.82–7,383.67) |

The developed fixture took 63% less time at the median. The ordinary fixture's
baseline timing varied by 151 µs across the three runs on the shared host.

## Adjacent movement discovery

```sh
cargo build --locked --release --example query_bench
taskset -c 3 target/release/examples/query_bench 350 --navigation
```

The probe builds a 48×32 wrapped grassland board with scattered hills and
visible opposing armies at war. The sparse fixture has six owned units and 18
disclosed units. The dense fixture has 256 owned units and 640 disclosed units.
The timed region builds the public action menu from a prebuilt observation.
Unrelated domain contexts are omitted, and the Congress context for movement
budget adjustments is present.

The menu indexes disclosed units by destination and ID for the duration of
one pass. The mover and any disclosed escort use the same entry checks on the
destination's occupants. Affordability uses the current step cost and budget.
Zone of control still affects remaining movement at step resolution.

On 2026-11-21, baseline `dcfecdf` and the updated release build ran three
times each on the same pinned AMD EPYC 7642 vCPU with rustc 1.98.1. Each run
timed 350 menus after three warmup calls. The counts and checksums of the
serialized movement families in menu order matched across both builds. The
gameplay, map and policy RNG states also matched before and after each run.

| Owned units | Disclosed units | Adjacent orders | Move To orders | Ordered checksum | Baseline µs, median (range) | Updated µs, median (range) |
| --- | --- | --- | --- | --- | --- | --- |
| 6 | 18 | 30 | 105 | `d390b42c4d3d5806` | 368.741 (361.653–432.689) | 252.913 (251.664–303.130) |
| 256 | 640 | 836 | 4,447 | `ab1ef466839db5ef` | 145,018.620 (142,045.232–153,073.333) | 4,345.630 (4,302.053–4,441.886) |

Median time fell by 31% on the sparse board and 97% on the dense board.
Development builds ran on the host during the baseline. The updated table
uses runs after the focused test build finished. An earlier updated batch
overlapped that build and measured 258.822–331.796 µs on the sparse board and
4,309.065–4,383.161 µs on the dense board, with the same ordered checksums.

## Cliff edge visibility

A CPU-clock sample of stock Gathering Storm self-play through round 50 placed
visibility refresh on 714 of 6,369 recorded stacks. In the dense query probe,
cliff edge lookups were prominent within the refresh. The visibility scratch
array now also marks the lower endpoints of physical cliffs. Refresh looks up
physical edges only at those endpoints and continues to record both cliff and
cliff-free edges whenever both endpoints are visible together.

On 2026-11-22, release builds at `9272c4b` and with the update ran the existing
`query_bench 200` three times each, interleaved on vCPU 9 of the AMD EPYC 7642
guest with rustc 1.98.1. The two probe boards had 9 and 32 physical cliffs.
Legal-command and known-tile counts matched, and the RNG assertions passed.

| Board | Total units | Baseline refresh µs, median (range) | Updated refresh µs, median (range) |
| --- | --- | --- | --- |
| 24×16 | 10 | 60.8 (59.9–61.7) | 55.6 (54.4–57.0) |
| 24×16 | 74 | 497.4 (487.5–506.5) | 467.1 (461.6–481.7) |
| 24×16 | 266 | 955.5 (950.9–993.6) | 927.9 (924.0–956.9) |
| 48×32 | 10 | 72.6 (72.5–89.2) | 63.3 (62.5–65.2) |
| 48×32 | 74 | 673.3 (672.2–680.5) | 628.1 (615.4–663.3) |
| 48×32 | 266 | 2,481.0 (2,449.8–2,512.4) | 2,285.9 (2,279.1–2,307.5) |

Median refresh time fell by 3–13%. The 24×16 fixture with 266 units had
overlapping timing ranges. Seed 1 stock self-play on 24×16 through round 50
completed 5,986 actions and produced byte-identical final snapshots and matching
gameplay summaries in both builds. Two interleaved runs per build on vCPU 10,
including the final save to memory, took 12.90 and 12.89 seconds at baseline
and 12.72 and 12.85 seconds with the update. The end-to-end gain was small
across these two repetitions. Both builds also produced matching summaries and
byte-identical final snapshots after resuming the same 48×32 Renaissance start
checkpoint for 900 actions. The snapshots include all RNG streams.

## Sight and cliff geometry

```sh
cargo build --locked --release --bin c6-sim --example query_bench
taskset -c 10 target/release/examples/query_bench 120
taskset -c 10 target/release/examples/query_bench 120 --city-yield-settlement
taskset -c 10 target/release/c6-sim --seed 1 --turns 50 --width 24 --height 16 --players 2 --city-states 2 --barbarians true --games 2 --benchmark --json
```

A CPU-clock sample of stock self-play at `37ebbb4` placed 2.19% of samples
in cliff recording and 1.22% in ground ray checks. Visibility refresh reuses
the unwrapped axial target of each radius candidate when it is the unique
shortest image. Narrow wrapped boards retain the existing ray selection. Cliff
recording scans the directions that can reach higher plot IDs, including the
horizontal wrap seam. Known cliff edges are updated only while both endpoints
are observed together.

On 2026-11-22, default release builds at `37ebbb4` and with these changes ran
`query_bench 120` three times each, interleaved on vCPU 10 of the AMD EPYC 7642
guest with rustc 1.98.1. Legal-command and known-tile counts matched, and the
probe's RNG assertions passed.

| Board | Total units | Baseline refresh µs, median (range) | Updated refresh µs, median (range) |
| --- | --- | --- | --- |
| 24×16 | 10 | 55.91 (54.59–56.65) | 51.45 (50.98–52.71) |
| 24×16 | 74 | 468.91 (467.60–493.80) | 450.73 (445.11–464.26) |
| 24×16 | 266 | 916.33 (882.86–941.70) | 867.05 (865.66–882.29) |
| 48×32 | 10 | 62.22 (60.66–64.45) | 60.76 (58.21–61.68) |
| 48×32 | 74 | 642.00 (627.59–652.87) | 595.62 (591.83–602.46) |
| 48×32 | 266 | 2,285.84 (2,252.82–2,308.43) | 2,186.22 (2,166.97–2,208.31) |

Median refresh time fell by 2–8%. Timing ranges overlapped on the 48×32
starting fixture. Development builds ran concurrently on the shared host.

The End Turn probe used three interleaved trials of 120 executions per fixture
on the same vCPU. The one-city fixture's median fell from 293.94 µs
(287.49–399.28) to 273.48 µs (271.91–276.53). The 16-city fixture's median was
5,409.59 µs (5,367.67–5,592.69) at baseline and 5,499.56 µs
(5,486.81–5,556.05) with the update. Both fixtures' ordered checksums of the
command report and resulting game matched across all trials.

Three interleaved CLI runs per build completed 10,710 actions across seeds 1
and 2. The baseline median was 22.348 seconds (22.137–22.893) and the updated
median was 22.356 seconds (22.350–22.584). Both builds produced matching CLI
summaries and byte-identical final in-memory snapshots for those games and a
900-action 48×32 Renaissance start. The snapshots include all RNG streams.

## Infrastructure lookup during observation

```sh
cargo build --locked --release --bin c6-sim --example query_bench
taskset -c 1 target/release/examples/query_bench 120
taskset -c 1 target/release/examples/query_bench 120 --construction
taskset -c 1 target/release/c6-sim --seed 1 --turns 50 --width 24 --height 16 --players 2 --city-states 2 --barbarians true --benchmark --json
taskset -c 1 target/release/c6-sim --seed 1 --turns 212 --width 32 --height 20 --players 3 --city-states 1 --barbarians false --start-era renaissance --benchmark --json
```

CPU-clock samples of the release baseline at `ac8476e` put movement facts on
less than 2% of recorded stacks in the stock Ancient and Renaissance runs.
Construction facts appeared on 259 of 2,220 recorded stacks in the Ancient run
and 121 of 950 in the Renaissance run. Construction observation checks
infrastructure building restrictions across the installed catalog. Each check
now walks the building's declared replacement ancestry once and selects the
earliest matching profile in table order.

On 2026-11-22, the baseline and updated default release builds ran three
interleaved trials on vCPU 1 of the AMD EPYC 7642 guest with rustc 1.98.1.
A temporary probe reused the three fixtures from `query_bench --construction`
and timed 200 calls each to `construction::observe_facts` and
`visibility::observe_with_rules` after three warmup calls. Full observation
and ordered construction-family checksums matched, and the RNG assertions
passed.

| Owned cities | Research | Baseline construction facts (ms) | Updated construction facts (ms) | Baseline full observation (ms) | Updated full observation (ms) |
| --- | --- | --- | --- | --- | --- |
| 1 | Starting | 0.743 (0.737–0.758) | 0.692 (0.690–0.897) | 2.470 (2.461–2.527) | 2.438 (2.376–2.620) |
| 4 | Starting | 2.766 (2.690–2.767) | 2.591 (2.435–2.723) | 7.493 (7.476–7.611) | 8.126 (8.089–8.517) |
| 4 | All | 3.123 (3.066–3.161) | 2.736 (2.656–2.780) | 6.353 (6.335–6.640) | 6.147 (5.924–6.465) |

Median construction facts time fell by 6–12%. In this batch, full observation
for the four-city starting fixture took 8% longer at the median. Four pairs
of isolated trials alternated build order and timed 500 full observations of
that fixture per trial. The baseline median was 7.683 ms (7.542–7.830) and the
updated median was 7.359 ms (7.125–7.473), a 4.2% reduction. The isolated
checksums matched the first batch. The existing query benchmark reported
overlapping decision timings on all six fixtures and matching legal-command
and known-tile counts. The existing construction benchmark's ordered
checksums matched and its timings overlapped.

| Stock self-play | Actions | Baseline seconds, median (range) | Updated seconds, median (range) |
| --- | --- | --- | --- |
| Ancient, seed 1 | 5,353 | 11.338 (11.260–11.642) | 11.278 (11.114–11.347) |
| Renaissance, seed 1 | 1,207 | 3.291 (3.238–3.410) | 3.140 (3.137–3.148) |

Each timed CLI run included the final save to memory. Gameplay summaries
and byte-for-byte final snapshots matched within each fixture, including all
three RNG streams. Renaissance self-play took 4.6% less time at the median.
The Ancient timing ranges overlapped.

## Culture turn settlement

Culture settlement borrows the active player's contacts while preparing Tourism
pressure, then applies the ordered quotes and Great Person points. The turn
calculates base Tourism, including Level 3 Cultural Alliance sharing, once for
the eligible rivals that need it.

A CPU-clock sample of the release baseline at `468bcc7` put recursive copies of
the known-plot map on about 20% of stacks in the settlement probe. The probe uses
two seed 42 fixtures. The Ancient fixture has one founded city on a generated
24×16 map. The synthetic Modern fixture has eight owned cities, seven Film
Studios, five met rivals, and an active Level 3 Cultural Alliance. The actor has
explored the entire 48×32 map and has current sight over a subset of it.

The timed region contains repeated calls to `culture::on_player_turn` on a
mutable copy of the fixture. Setup, an independent Player clone measurement, and
serialization run outside the timed region.

On 2026-11-22, default release builds before and after the change ran five
interleaved trials on vCPU 11 of the AMD EPYC 7642 guest with rustc 1.98.1.
Each trial timed 10,000 settlements per fixture after three warmup calls.
The ordered reports and game states from a single settlement matched byte for
byte in memory, including the gameplay, map, and policy RNG streams.

| Fixture | Known plots | Met rivals | Ordered checksum | Baseline µs, median (range) | Updated µs, median (range) |
| --- | --- | --- | --- | --- | --- |
| Ancient | 31 | 1 | `12319f9f22b8d3a9` | 8.500 (8.339–8.862) | 5.156 (5.114–5.290) |
| Modern | 1,536 | 5 | `4d6b1cacd77e13fb` | 343.024 (341.129–353.848) | 217.195 (216.311–226.459) |

Median Culture settlement took 39% less time on the Ancient fixture and
37% less time on the Modern fixture. Development builds ran concurrently on
the shared host.

Two stock self-play runs per build produced byte-identical summaries and
versioned snapshots in memory. The seed 1 Ancient game on 24×16 completed
5,353 actions through round 50. The seed 1 Renaissance start on 48×32 ran
900 actions. Wall-clock timing ranges overlapped for both workloads.

## Review and next measurements

- Legal-command enumeration constructs and validates production, placement,
  purchase, research and policy candidates at every decision. With more unlocks,
  construction still evaluates district and wonder layouts across city territory.
- Attack, escort, formation, civilian capture, district Pillage, and Coastal
  Raid discovery use temporary plot indexes in dense observations.
- Every accepted command refreshes sight and known tiles for every player,
  including commands that do not change map visibility. With more entities this
  repeats radius sets, tree inserts, terrain clones and entity scans. Skipping a
  refresh would require accounting for public `Game` edits and synchronous
  effects such as research boost quests that can change City-State suzerainty.
- Observations now move knowledge and visibility out of their cloned player into
  the top-level fields, eliminating duplicate tree copies. This is documented in
  `Observation`; policies use the top-level maps. Observation cost still scales
  with explored terrain because the API returns an owned snapshot.
- `Store::len()` scans historical slots including tombstones. The self-play
  safety check calls player length every command; a once-per-run count would be
  cheaper, but five players make this lower priority. Dense entity iteration
  also scales with lifetime slots, not just live count.
- `Board::neighbors()` allocates up to six IDs per call. An iterator or fixed
  buffer could reduce small allocations without a global cache, after measuring
  a workload dominated by movement/adjacency queries.
- Rules and state use deterministic BTree collections and string keys. This
  supports reproducibility and simple extension. No measurements here justify
  an interned registry, ECS rewrite, global query cache or extra benchmark
  framework. Snapshot serialization already borrows the game instead of cloning
  it; snapshot work is excluded from the self-play runs above.

Keep the CLI benchmark for end-to-end regressions and this small query probe for
scaling investigations. Recheck gameplay summaries and RNG invariants after a
performance change; faster execution with different accepted actions is not a
like-for-like improvement.
