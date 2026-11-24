# Simulator architecture review

At `bd7811d9`, the strongest parts of the design are the single authoritative `Game`, the policy interface that borrows a `PlayerView`, and domain operations that turn a checked request into a plan. These boundaries hold across ordinary play, including moves into fog, city purchases, conquest and snapshot continuation. The first refactor I would make is to give the publisher an explicit signal when reconciliation changes the world. The best small code-reuse change is to put construction affordability behind one currency-aware predicate.

## Decisions and publication

```mermaid
flowchart TD
    R["Installed Ruleset"] --> V["PlayerView"]
    G["Game at a published decision"] --> V
    V --> P["External major-player policy or bundled NPC policy"]
    P --> C["Command"]
    C --> A["Check actor and obligations, then prepare a domain operation"]
    A --> M["Apply to Game"]
    M --> E["Settle semantic events and reconcile entities"]
    E --> S["Refresh visibility and evaluate research triggers"]
    S -->|"New effects"| E
    S -->|"Settled"| D["Check victory and publish next decision or finish"]
```

The host owns the full state. A policy receives the active player's knowledge and returns a command. The standalone executor and the faster decision session use the same preparation and application path. The session can narrow the publication work and reuse compiled definitions. Its verification mode executes a command both ways and compares the report, RNG streams and serialized game. That gives maintainers a reference implementation for changing the faster path. A full snapshot belongs to the host and includes the board, decision phase and three random streams. An external policy owns its private memory between decisions. [Policy interface](../src/policy.rs#L20) · [Shared executor](../src/engine.rs#L686) · [Session verification](../src/engine.rs#L74) · [Game](../src/model.rs#L2306) · [Snapshot contract](api-contract.md#snapshots-and-replay)

## Rules and modifiers

```mermaid
flowchart LR
    S["Stock definitions and domain installers"] --> R["Ruleset with stable content keys"]
    R --> D["Installed policies, buildings, abilities and unit Production rules"]
    G["Game supplies owner, city, selected order and operating status"] --> Q["Domain evaluator"]
    D --> Q
    Q --> V["Quote or breakdown"]
    Q --> T["Settlement"]
```

Selected-unit Production is a good example of code reuse. Stock assembly compiles unit Production declarations into the owned ruleset. At evaluation time, the adapter gathers live facts such as which buildings operate and who owns them. The numerical rate and the contribution breakdown call the same evaluator. That makes the breakdown an explanation of the value the simulator uses. General city Production, investment in the selected item and one-time completion rewards each retain their own arithmetic and timing. [Stock assembly](../src/content.rs#L514) · [Authoring compiler](../src/production_rules/catalog.rs#L34) · [Rate and breakdown](../src/production_rules/adapter.rs#L37) · [Live source lookup](../src/production_rules/adapter.rs#L97)

## Turn flow and city economy

The first activation and later activations share `begin_activation`. Ending a turn settles the outgoing player, advances the roster and runs round systems when the roster wraps. Congress can interrupt that progression for a ballot. At the next activation, the engine checks victory, processes opening effects, settles the owner's economy and restores unit readiness before handing choices to the next policy. The runner supplies policies for city-states, barbarians and Free Cities. Scheduled world behavior, such as the stock barbarian scout activation, also has an explicit place in turn flow. [End Turn](../src/engine/turn.rs#L18) · [First activation](../src/engine/turn.rs#L343) · [Activation and readiness](../src/engine/turn.rs#L360) · [Bundled runner](../src/policy.rs#L239)

```mermaid
flowchart TD
    O["Read opening city yields and empire effects"] --> I["Settle Science, treasury, Culture and Faith in order"]
    I --> R["Passive religious pressure, Great Person points and resource settlement"]
    R --> C["Settle each city's Production"]
    C --> F["Resolve completion and its effects"]
    F --> B["Settle growth, borders, Loyalty and citizen assignments"]
    B -->|"Next city"| C
    B -->|"All cities settled"| L["Complete pending Loyalty transfers"]
    L --> W["Settle Power with current owners, plants and remaining stock"]
```

Two ordering details matter for reuse. A Technology completion can change the sources used by the treasury or the Civic track, so the engine reads the opening yields again when needed. A building completed during city settlement can change that same city's Food or Housing before growth. Research selection and income meet in the research investment/completion code. Production selection, queueing and purchases share a construction evaluator parameterized by acquisition method. Currency quotes, invested work and physical deployment each have a different job and an identifiable owner. [Income settlement](../src/engine/turn.rs#L866) · [City settlement](../src/engine/turn.rs#L1009) · [Research investment](../src/research.rs#L724) · [Construction assessment](../src/query/construction.rs#L3234) · [Production completion](../src/engine.rs#L780)

## Movement, combat and ownership

```mermaid
flowchart TD
    V["PlayerView with visible and remembered facts"] --> N["Movement and route choices"]
    V --> T["Disclosed attack targets"]
    N --> M["Engine checks movement against current state"]
    M --> X["Move, transit or stop at a hidden obstruction"]
    T --> A["Combat assessment and checked attack"]
    A --> U["Unit defeated → unit lifecycle cleanup"]
    A --> C["City captured"]
    C --> O["CityTransfer updates rosters, city, territory and dependent systems"]
    H["Treaty transfer or Loyalty accession"] --> O
    O --> D["Victory retests at defined points in the transfer"]
    C --> P["Pending capture disposition when required"]
```

Movement has two valid perspectives. A player can order a move toward a remembered plot. Execution knows its current occupants and can report a stop. Combat similarly supplies disclosed or authoritative facts to an assessment. City capture, treaty transfers and Loyalty accessions converge on the transfer lifecycle. It gives the previous owner, incoming owner and victory system explicit points to observe the change. This ordering has a regression case in which the city still counts for its previous holder during a Domination Victory retest. Preserve those intermediate observations when extracting code. [Movement preparation](../src/query/movement.rs#L1139) · [Route execution](../src/engine/routes.rs#L126) · [Combat facts](../src/tactics/combat_assessment.rs#L218) · [Transfer lifecycle](../src/lifecycle.rs#L635) · [Domination timing test](../tests/domination_victory.rs#L129)

## Refactors in recommended order

### 1. Report state changes explicitly to the publisher

Entity reconciliation records the trace length, advances levies and reconciles aircraft, then requests a full refresh if those calls appended a message. Air reconciliation can relocate an aircraft or recall a patrol silently. Movement already forces full publication when aircraft are present, which covers that route. The concern is that a future caller or reporting change can invalidate this assumption. City settlement uses the same convention when it treats a nonempty border report as a reason to invalidate cached inputs. [Publication decision](../src/engine/events.rs#L242) · [Aircraft relocation](../src/air.rs#L1294) · [Movement fallback](../src/engine/events.rs#L514) · [Border settlement](../src/engine/turn.rs#L1055)

Start with levies and aircraft. Have their internal reconciliation operations return whether they changed state relevant to publication, alongside any messages. Feed that fact into the existing full-refresh fallback. Keep the public report format and event order. Test a silent relocation and a levy return against the full publisher, comparing sightings, choices, reports and RNG. Apply the same pattern to border claims when touching city settlement.

### 2. Share the construction affordability decision

The bulk purchase list, the individual construction assessment and engine preparation each choose between checking Gold in cents and comparing the exact Faith balance. The Faith precision change needed a follow-up in commit `1fcca4ae` to bring the bulk prefilter into line. Put that decision in one private predicate taking the player, `Currency` and quoted cost. Call it from all three paths. Keep placement, resource payment and fog-specific availability in their current assessments. Test bulk membership, individual availability and engine admission with balances immediately below and at the price, including a fractional Faith balance. [Bulk filter](../src/query/construction/player.rs#L680) · [Single-item assessment](../src/query/construction/player.rs#L1025) · [Engine admission](../src/engine/actions.rs#L501) · [Faith precision](../src/religion/faith.rs#L34)

### 3. Evaluate the selected Production rate once per quote

`production_yield` first computes `production_percent` and then calls `production_work_rate`. For an ordinary stock unit the latter ignores the supplied percentage and calls the unit evaluator again for the fixed-point factor. For an ordinary stock building both paths collect the item's Production terms. The recurring settlement path already avoids the first evaluation for ordinary stock work by passing zero. That convention makes each caller responsible for knowing which input the callee consumes. [Quote](../src/query.rs#L2839) · [Stock factor](../src/query.rs#L2854) · [Percentage](../src/query.rs#L2934) · [Unit evaluator](../src/production_rules/adapter.rs#L48) · [Turn settlement](../src/engine/turn.rs#L984)

Start at the quote entry point. Select stock or authored arithmetic before gathering modifiers and obtain the applicable `WorkRate` in one evaluation. Keep the distinct repair calculation, per-effect rounding and category multiplication order. Check a stock unit, a wonder with two multiplicative sources, an authored order and an outer-defense repair against their current quotes and credited work. The duplicate evaluation follows from the call graph. Its effect on match throughput needs measurement. [Production rate fixtures](../tests/production_rules.rs#L106) · [Wonder factor test](../tests/production_rules.rs#L1434)

### 4. Let domains own their command dispatch

Religion already has typed plans for its operations, but the command-to-plan mapping is repeated in the engine, the domain validator and direct application. Adding an Apostle action means editing several exhaustive matches even when its mechanics live in one place. Espionage and City Economy already demonstrate a smaller interface with one domain preparation function and one plan passed to the engine. [Engine religion dispatch](../src/engine/actions.rs#L900) · [Religion validation](../src/religion.rs#L634) · [Religion application](../src/religion.rs#L1635) · [Espionage plan](../src/espionage.rs#L715) · [City Economy plan](../src/city_economy.rs#L541)

Pilot a private `religion::Plan` that wraps the existing operations. Delegate domain validation and direct application to it, and give the engine one religion arm plus its existing legacy alias translation. Preserve engine actor and obligation checks, atomic rejection for direct callers, RNG draw order and event text. Compare valid and rejected Spread Religion and purchase commands through both entry points at the appropriate boundary. Expand to another domain only when the pilot removes real duplication.

### 5. Reuse the existing definition key implementation for projects

Projects locally implement named and catalog-bound keys, lexical comparison across catalogs, hashing, rebinding and string serialization. Units, districts, buildings, resources, improvements and wonders already share `RuleKey` and `rule_kind!` for those operations. Move the project key onto that implementation, keeping `ProjectKind`, string lookup and the project-specific prerequisite index. The existing tests exercise rebinding after catalog edits, map lookup by name and the exact JSON representation. This is a small independent cleanup with a clear compatibility check. [Project identity](../src/rules/compiled_projects.rs#L19) · [Shared key](../src/rules/rule_keys.rs#L74) · [Wonder example](../src/rules/compiled_wonders.rs#L6) · [Project identity tests](../src/rules/compiled_projects.rs#L269)

## A longer term ruleset decision

The ruleset ID serves two purposes. It identifies a catalog for snapshots and selects stock versus authored mechanics across movement, research, Production, victory and other domains. Renaming a copy of the stock catalog can therefore change the simulation even when its definitions are identical. Several tests deliberately use a new ID to request authored behavior. First document that convention and put the decision behind a common predicate usable from both rules and game state. If independently named catalogs need stock behavior, introduce an explicit mechanics profile, preserve the existing ID-based default for older inputs, and include the resolved choice in snapshot admission. Treat the schema change as a separate compatibility decision. [Snapshot identity](../src/engine.rs#L606) · [Research pricing](../src/research.rs#L334) · [Victory](../src/systems/victory.rs#L57) · [Authored fixture](../tests/production_game_speed.rs#L53)

## Verification

All 134 tests in the `action_contracts`, `invariants` and `scenarios` targets passed on the reviewed revision. They cover advertised commands, rejection without mutation, hidden information, ownership changes and replay across snapshots. The seed 1 activation-resume scenario also passed with `C6_VERIFY_PUBLICATION=1`, comparing session execution against full publication after each command. These checks exercise simulator consistency. Measuring fidelity to the game executable and the throughput impact of the proposed refactors are separate tasks. [Action contracts](../tests/suites/action_contracts.rs) · [Invariants](../tests/invariants.rs#L114) · [Replay scenarios](../tests/scenarios.rs#L181)
