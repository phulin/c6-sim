# Independent simulator architecture

This project is a clean-slate Civilization VI-inspired strategy simulation. Its first rules are approximate, based on memory and public descriptions. It does not use original engine code or reverse engineering and does not claim exactness. Its objective is a useful, broad, deterministic arena in which external policies make every major player's decision. The original c6 exactness project remains separate.

## Objects and ownership

`Simulator` owns a mutable `Game` and an `Arc<Ruleset>`. `Game` owns all authoritative state without references: board, players, cities, districts, units, routes, diplomacy, religions, world progress, turn flow and PRNG streams. `Ruleset` is immutable declarative content indexed by stable string keys. Keys support readable snapshots and rapid content extension; resolved numeric registries can replace repeated lookup on measured hot paths later.

Typed integer IDs distinguish players, cities, districts, units, routes, religions and plots. Entity stores are dense vectors with tombstones: IDs increase monotonically, never reuse a deleted identity, and iterate in numeric order. Districts have their own store and cities reference district IDs. Buildings are district-owned definition keys. Improvements live on plots. Wonders have a separate plot-local optional definition key; World.wonders indexes each unique wonder to its owning city. Units derive capabilities and baseline combat/movement from their definitions, while mutable damage, movement, promotions, charges and religion belong to the unit instance.

The rectangular board uses odd-row offset storage with axial coordinate operations and optional east-west wrap. Plot IDs are row-major. Terrain, feature, resource, hills, road and ownership are explicit. Rivers are canonical shared plot edges, with a synchronized plot freshwater flag for convenient queries. A board yields unique neighbors in fixed direction order even on tiny wrapped maps.

## Stored and derived state

Store facts and commitments: owners, territory, population, food and production stockpiles, selected production/research/civic, health, policies, progress, citizen assignment, diplomacy, religious followers and pressure, trade duration, envoys, congress votes, governors, great person progress, wonder claims and victory progress. Store explored and visible knowledge separately from omniscient truth so observations can retain stale information without leaking unseen changes.

Derive tile and city yields, adjacency, housing, amenities, movement cost, legal placements, combat strength, visibility reach and available actions through pure query functions. Do not cache derived answers until profiling justifies an explicit invalidation design. Yields, money, research and production use signed i32 hundredths; one unit of yield is 100. Population, housing and amenities are whole counts. Movement uses whole points. Percentage arithmetic widens to i64 and truncates toward zero; yield sums saturate rather than depend on debug/release overflow behavior.

## Modifiers

A modifier has a bounded typed target, condition and effect. Context is passed explicitly to pure condition evaluation. Effects include flat and percentage yields, strength, movement, housing, amenities, production, trade capacity and religious strength. Definitions, policies, beliefs and instance state may hold modifiers. This avoids an untyped scripting system; new mechanics extend enums and query handling deliberately. Adding a declaration without implementing its effect is not feature completion.

## Decisions and lifecycle

Commands are explicit player decisions and validate ownership, eligibility, resources and placement before mutation. External policies receive observations and semantic legal decisions; a random placeholder policy is acceptable for exercising the arena and is separate from engine mechanics. Neutral and NPC policies are explicit systems, not hidden substitutes for a major player's choice. Research, civic and production commitments persist until resolved. Turn flow identifies the active player and finished state. Upkeep advances deterministic rules and then yields to the next external decision boundary.

The implementation can cover eight main eras and a Future extension, unit movement and combat/capture, founding and citizen growth, housing and amenities, production and purchases, technology/civics and boosts, governments/policies, improvements and resource access, trade/diplomacy, religion, city states/envoys, congress, governors/great people, wonders/projects and victory progression. Coverage and simplifications must be described by actual implementation and tests; this design is not a claim that every subsystem is complete.

## Determinism, persistence and performance

The gameplay, map generation and placeholder policy streams have independent explicit SplitMix64 states. All random outcomes specify their consuming stream. This algorithm is independent of any native game RNG. Ordered maps/sets and stable store traversal avoid hash iteration effects. Snapshots serialize the complete owned Game with schema/rules identity and PRNG state; reloading requires the matching rules identity and supported schema. Snapshots are the simulator's format, not Civilization VI save files.

A flat plot vector and dense entity stores favor locality; commands update only affected state and query helpers iterate narrowly where practical. Preflight command validation once before mutation; avoid per-action whole-game clones. String content lookup is an initial tradeoff to revisit with measured hot-path costs. Reuse shared Ruleset allocation. Keep observations separate from authoritative state and make information leaks testable. Before optimization, establish deterministic replay, save/load continuity and representative complete-game smoke coverage.

## Transition and observation boundary

Each domain owns its persisted facts in `SystemsState`; science expedition progress has a dedicated `science` map. Culture owns great person claims and tourism ledgers. Unsupported legacy command aliases reject, and no duplicate proposal, governor timer or Congress ballot state remains in the shared systems layer.

Commands validate before mutation. Authoritative transitions emit concrete `GameEvent` facts into `Game.flow`; a small fixed resolver applies semantic consequences, reconciles entities, refreshes knowledge and resolves one-time research triggers before publishing the next decision. Human-readable report strings do not control rules. Pending capture and civilian disposition choices remain serialized external decisions. The pre-release snapshot schema is version 3, declared once by `SNAPSHOT_VERSION`; older schemas reject explicitly.

`CityView` and `UnitView` contain visible public facts and an optional exact owned entity. Foreign private state is absent rather than filled with gameplay defaults. `observe_with_rules` adds each domain's redacted view; its optional domain fields distinguish an unrequested view from a known empty collection. `Decision.action_space` is the primary external-policy contract. Its finite families and lazy parameter ranges are built from the actor observation; `legal_commands` contains deterministic representatives from that same space, rather than an omniscient enumeration. Both supplied policies consume the structured space, and sampling advances only their private policy RNG. The rule-free `observe` conservatively exposes owned units; `observe_with_rules` applies the shared concealment predicate for foreign units.

Unknown destination movement is admitted as an attempted order. Resolution can spend the remaining movement, reveal the attempted plot with strategic resources still redacted, and return a typed `MovementOutcome` with `MovementResult::Stopped` instead of an unchanged-state legality probe. This is a bounded implementation: actor-known movement costs and resource-sensitive primitive builder eligibility do not yet share a complete knowledge-aware predicate. A `Conditional` family does not establish that every such order has a finished resolution contract.

Construction now shares concrete borrowed facts and placement predicates between the truth query and observation path. This removes independent placement formulas, but does not finish per-item production investment, upfront resource payment or research investment preservation. Those commitments still require semantic transitions beyond the current scalar progress fields. Activation timing also remains a known limitation: outgoing end-turn readiness resets can conceal a naval raider before the opponent's activation.

Map-size rule metadata is explicit and independent of custom board dimensions or player count. `GameConfig.map_size` defaults to Standard; the CLI exposes `--map-size` and an optional positive `--max-religions` override. The canonical Game stores these settings, and religious capacity follows the configured map preset (2 through 7), rather than inferring a cap from the roster.
