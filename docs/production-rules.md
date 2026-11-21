# Production rate rules

## Unit production

The unit branch of `query::production_yield`, including the production accrued by `EndTurn`, evaluates installed policy production effects and `Ruleset.unit_production_rules` through one pure calculator. This is an architectural slice of the independent approximate simulator, not a claim of official Civ VI completeness or native parity. Non-unit rate rules, item costs, purchase prices, upkeep, production banks and completion lifecycles remain their existing separate domains.

`production_rules::evaluate` receives borrowed Ruleset, Player, City and target UnitDef values, activated owned sources, neutral runtime facts and borrowed bounded Modifiers. It imports no Game, observation, command, engine or policy-selection types. Policy, government, civilization, leader, pantheon, district, building, wonder, industry, corporation and product contributions share the same additive arithmetic.

Agoge declares one `PolicyEffect::UnitProduction` in its installed policy definition, with `AddPercent(Production(50))` as the operation. Its selector matches Ancient and Classical melee, anti-cavalry, and ranged units. Existing civic and government checks determine when Agoge is active. The modifier uses the same selectors and optional runtime facts as other unit production rules. Ruleset admission checks the selector and requires a percentage operation on Production.

The stock builder compiles ability authoring data once. Edit `Ruleset.policies` for policy rates, `Ruleset.wonders` for wonder rates, and `Ruleset.unit_production_rules` for other declared unit rates. The evaluator reads policy and wonder production effects directly and reports the source key and effect index in the contribution. Policy definitions can also use the existing `PolicyEffect::Production` selector and integer percentage. Older rulesets with policy and wonder rate declarations in `Ruleset.unit_production_rules` need to move those declarations into the corresponding definitions. General city yield percentages apply upstream in `city_yields`. The item rate stage applies unit production rules and unit-class-specific bounded modifiers to the queued order.

Every matching percentage stacks additively, then the base is multiplied once and integer division truncates toward zero once. The final amount clamps to i32. Contributions retain declaration IDs and typed sources. Rule source scope is explicit: an empire source can affect any owned city; a city source must match the actual city's plot identity. Local source instances can have multiplicity, as for multiple industry tiles or products.

The world adapter collects actual sources and resolves these named bindings without computing unit eligibility or final rates:

- active timed civilization production grant and active recent-capture window;
- established Ibrahim and the golden To Arms dedication;
- counts of active production-targeted Mercenary Companies penalty/boost enactments;
- a qualifying military alliance and common war;
- recorded persistent military, naval-ranged and naval-raider production grants;
- at least one or at least two militaristic city-state suzerainties.

Declarations hold selectors and constant amounts for those bindings. Persistent Great Person grants are a deliberate bridge: the current authoritative state already stores aggregate percentages by owner and typed grant kind, so the adapter reads that actual value. The contribution identifies the typed persistent-grant source; the old aggregate does not retain individual granting-person provenance, which this slice does not invent. The adapter does not call the former family `production_percent` calculators. Industry/corporation/product amounts and target classes also live in declarations, with the adapter supplying their local resource identities and instance counts.

The focused `production_rules` tests cover additive stacking and single rounding, class, era and local scope, runtime facts, arbitrary policy identity, Ruleset JSON round trips and edits, invalid operations, and actual `EndTurn` accrual. The Agoge checks verify a single contribution for eligible units and check the rates of ineligible units, building construction, and displayed city Production.

The mixed-item family helpers now calculate non-unit rates only. Tests for religion, civilization, ordinary policy, dedication and alliance unit rates inspect the canonical breakdown and its source provenance. Stock ability authoring tables remain compiler inputs.

## Wonder production policies

Corvée, Gothic Architecture and Skyscrapers each declare `AddPercent(Production(15))` through `PolicyEffect::ItemProduction` and `ItemProductionSelector::Wonders`. Their selectors cover wonders from the Ancient Era through the Classical, Renaissance and Future eras respectively. The era comes from the installed wonder's technology prerequisite or, when that lookup yields no result, its civic prerequisite. The policy eligibility checks still account for research, available government slots and obsolescence.

The operation adds to other matching percentages in the queued order rate used for turn accrual. The rate calculation multiplies and rounds once. City Production yields are calculated upstream. Custom rulesets can install these operations under any policy key and can still use the older `PolicyEffect::Production(ProductionSelector::Wonders(..), percent)` form.

## Building and district production policies

`ItemProductionModifier` separates a typed non-unit item selector from the common `AddPercent(Production(..))` operation. Selectors cover named building families, defensive buildings, named district families, districts and their buildings, non-specialty districts, and inclusive wonder era ranges. District and named building selectors use the installed replacement relationships. Defensive buildings retain the simulator's positive-defense approximation. Invalid references, empty named selections, reversed era ranges and operations other than a Production percentage are rejected at Ruleset admission.

Limes declares a defensive-building operation; Veterancy declares one operation for Encampments, Harbors and their buildings. Existing unit production behavior remains in its separate evaluator. Culture Industry and Sky and Stars keep their existing district clauses in this representation; Heartbeat of Steam keeps its existing wonder clause. This representation does not expand their eligibility or optional-mode support.

Legacy `PolicyEffect::Production` selectors and the earlier `PolicyEffect::WonderProduction` declaration remain accepted. Both share item matching with the new declaration. Matching rates stack into the existing item-rate calculation, preserving other modifiers and one final rounding. They affect queued-item Production and turn accrual without changing upstream city yields or their cached values. Tests cover scope, installed replacements, arbitrary policy identity, JSON round trips, edited operations, legacy stacking, invalid declarations and turn accrual.
