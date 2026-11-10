# Unit production rate domain

The unit branch of `query::production_yield`, including the production accrued by `EndTurn`, evaluates `Ruleset.unit_production_rules` through one pure calculator. This is an architectural slice of the independent approximate simulator, not a claim of official Civ VI completeness or native parity. Non-unit rate rules, item costs, purchase prices, upkeep, production banks and completion lifecycles remain their existing separate domains.

`production_rules::evaluate` receives borrowed Ruleset, Player, City and target UnitDef values, activated owned sources, neutral runtime facts and borrowed bounded Modifiers. It imports no Game, observation, command, engine or policy-selection types. Policy, government, civilization, leader, pantheon, district, building, wonder, industry, corporation and product origins share the same source/selector/percentage declaration and arithmetic. A custom policy key needs no entry in a global stock table to contribute a declared rate.

The stock builder compiles its existing policy, wonder and ability authoring data once. The resulting serialized declarations are canonical for this unit-rate path. Restoring Ruleset JSON does not recompile or consult global content definitions. Editing an existing Ruleset's unit-rate behavior means editing its declarations; editing the former stock authoring definition after compilation does not implicitly update those declarations. Existing `Modifier` arrays remain canonical for their effects: the compiler does not duplicate their unit-class percentages. General city yield percentages are applied upstream by `city_yields`; the kernel includes only the later unit-class-specific Modifier branch.

Every matching percentage stacks additively, then the base is multiplied once and integer division truncates toward zero once. The final amount clamps to i32. Contributions retain declaration IDs and typed sources. Rule source scope is explicit: an empire source can affect any owned city; a city source must match the actual city's plot identity. Local source instances can have multiplicity, as for multiple industry tiles or products.

The world adapter collects actual sources and resolves these named bindings without computing unit eligibility or final rates:

- active timed civilization production grant and active recent-capture window;
- established Ibrahim and the golden To Arms dedication;
- counts of active production-targeted Mercenary Companies penalty/boost enactments;
- a qualifying military alliance and common war;
- recorded persistent military, naval-ranged and naval-raider production grants;
- at least one or at least two militaristic city-state suzerainties.

Declarations hold selectors and constant amounts for those bindings. Persistent Great Person grants are a deliberate bridge: the current authoritative state already stores aggregate percentages by owner and typed grant kind, so the adapter reads that actual value. The contribution identifies the typed persistent-grant source; the old aggregate does not retain individual granting-person provenance, which this slice does not invent. The adapter does not call the former family `production_percent` calculators. Industry/corporation/product amounts and target classes also live in declarations, with the adapter supplying their local resource identities and instance counts.

The five focused `production_rules` tests cover common semantics across origins, additive stacking and single rounding, class/era/local scope, arbitrary policy identity, Ruleset JSON edits changing real queries, stock Agoge without double counting, and actual `EndTurn` accrual through the new calculator. These are simulator consistency tests, not original-engine comparisons.

Migration note: the former mixed-item family helper APIs still retain unit branches for legacy direct helper tests. They are outside the live unit-rate path and must not be used as an alternative unit calculator. Their remaining unit branches and those helper-level tests are follow-up cleanup; non-unit helpers continue to serve non-unit production. Stock policy/wonder/ability authoring tables remain intentional compiler inputs, not runtime unit calculators.
