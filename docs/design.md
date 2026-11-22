# Architecture

## State and ownership

`Simulator` holds an immutable `Arc<Ruleset>` and owns the mutable `Game`. The ruleset contains definitions indexed by stable content keys. The game contains the board, entities, memberships, current commitments, turn flow and random streams. Durable domain facts live on the owning entity or in `Game.systems`. Derived values such as Tile Yields, Power, route income and movement costs come from current rules and state.

Stores use typed integer IDs and preserve removed IDs as tombstones. Entity lifecycle functions maintain store membership, map occupancy and references through capture, destruction and removal. Domain modules decide the effects of those transitions. Historical claims and event records can retain IDs after an entity is gone.

## Decisions and transitions

The public command boundary checks the actor and prepares an operation before changing state. Preparation can borrow a domain's shared assessment for prices, reachability, requirements or effects. The prepared operation applies authoritative changes and emits typed events such as `ProductionCompleted`, `ResearchCompleted` and `CityCaptured`. The resolver settles semantic effects, reconciles entities, refreshes visibility and evaluates research triggers before publishing decisions. Report text describes the result and never controls rules.

Each player's economy settles at the start of their activation, including their first, before the policy sees its decisions. The empire collects Science, settles treasury income and maintenance, then collects Culture and Faith. Passive religious pressure spreads on the founder's activation before Great Person points accrue. Uncapped strategic resource extraction and unit resource upkeep follow. Each city then reconciles orders, advances eligible queues and settles Production, growth, borders, Loyalty and citizen assignments. A completion can contribute Food and Housing to that city's growth. After all cities settle and Loyalty transfers resolve, the owner pays for Power using the remaining strategic resources and current operating plants. Earlier yield settlement can use the preceding paid Power. Trade Routes progress after their city income is credited.

An explicit command ends the activation and settles recurring systems such as Tourism. Purchases, upgrades, Railroad construction, unit resource upkeep and Power use the stock available after production reservations. Ending an activation trims available strategic stock above capacity and preserves reserved stock. Climate settles at the round boundary. Standing orders can continue through their explicit activation rules. A resumed game exposes the saved actor's obligations at its published decision.

All choices for major civilizations belong to external policies. Required decisions such as city dispositions, research choices, policy repair and ballots remain pending at their gameplay boundary. City-states, barbarians and free cities use explicit NPC policies.

## Observation and admission

The observation path projects current visible facts, remembered facts and actor-owned details. It redacts unrevealed strategic resources and concealed units. The action space is a pure function of that projection and the rules. Keep permission facts bounded to what the actor can attempt. For example, a purchase can be unavailable after an unseen ownership change while the remembered tile still omits the present owner.

A shared assessment can expose documented conditional choices when hidden facts affect outcomes. Navigation permits a known destination even if a hidden obstruction will stop the movement and update knowledge. Typed diplomacy proposals defer private counterpart resource checks until the recipient accepts. Use [the library contract](api-contract.md#structured-choices-and-fog-of-war) for the policy-facing behavior.

## Queries and modifiers

Calculate a recurring effect in the query that owns the value and reuse that calculation for settlement or previews. City yields combine plots, specialists, districts, buildings, live routes and local adjustments. Empire recurring Science applies its national rate once after aggregating local inputs. Production has a separate selected-item rate stage. Costs, selected-item investment and completion rewards keep their own owners. Use domain computations for transitions such as a one-time grant, an interruption, or a conversion.

The installed effect fields determine what stock and custom definitions do. Typed conditional rules identify the recipient, requirements and operations. A completed wonder, operating building or active policy can contribute through the appropriate evaluator. Evaluate source ownership, installed replacements and operation status against the current game. Keep unit and religious strength separate and evaluate opponent-dependent effects in combat context.

Selected-unit Production uses the shared [production rule evaluator](../src/production_rules.rs) and its world adapter. Item-specific policies select wonders, buildings, districts or projects through the selected-item calculation. General city yield rates apply upstream. Matching rates add before the item-stage multiplication, with a single truncation in that stage. The [modifier definitions](../src/modifier.rs) and [conditional evaluator](../src/modifier/conditional.rs) define the accepted operations and recipient scopes.

The older `Modifier` shape remains supported for bounded effects. Admission checks the combination of target and effect in rules and authoritative state. The target identifies the recipient even when the modifier is stored on another entity.

| Legacy target | Supported effects |
| --- | --- |
| Player | Trade Route capacity and the Science component of recurring yield percentages |
| City | Flat and percentage yields, Amenities, Housing, Production rates and district adjacency percentages |
| Unit | Combat Strength, Religious Strength and movement |
| Plot | Use typed plot rules and improvement effects |

## Determinism

Gameplay, map generation and policy seeding use separate explicit streams whose states are serialized with the game. Queries consume none. Ordered maps, sets and stable store traversal give repeatable results. Private external policy state stays with the caller. See [snapshots and replay](api-contract.md#snapshots-and-replay) for the compatibility boundary.
