# Derived gameplay values

This is an approximate Civilization VI-inspired simulator. Queries establish simulator behavior, not native parity or complete Civilization VI rules.

`Game` stores authoritative ownership, improvements, selected production, religion, alliances, earned abilities and independent RNG streams. `Ruleset` holds immutable definitions. The functions in `query` derive current values from those inputs without mutation or RNG draws. There is no entity-component framework, effect event bus or query cache.

`tile_yields` computes terrain and plot effects. `worked_plot_yields` adds the consuming city's city-state and special-improvement context; citizen allocation and city totals use that same function. Nazca Lines cannot receive citizens. Housing keeps fractional improvements in hundredths until the growth comparison. Amenities include current pillage, regional and manufactured-luxury state.

`city_yields` assembles worked tiles, specialists, districts, buildings, wonders, live routes and domain effects. It applies typed yield percentages, governor and envoy effects, loyalty penalties and final civilization conversions. `production_yield` handles bonuses specific to the selected item, keeping military or district policies from multiplying unrelated yields. Unique replacements are compared against their base families for prerequisites and district duplication.

`unit_stats` combines the definition with wounds, earned Great Person abilities, nearby auras, promotions, civilization abilities and dedication effects. Opponent-dependent combat bonuses stay in the engine's explicit combat context. Movement entry and cost are separate queries: geography, embarkation, borders, stacking, roads, control zones and terrain are evaluated from current state.

`trade_route_yields` adds current alliance, destination, dedication, city-state and geographic effects to the stored creation-time base. Incoming alliance yields belong to the destination city. Expiry and ownership changes therefore affect subsequent queries immediately. The stored base retains generic civilization bonuses from route creation; replacing that representation requires an explicit state migration.

Purchase and route eligibility helpers expose domain restrictions. Actions additionally validate actor ownership, resources, capacity, range and observed information. These truth-state queries must not be used to disclose hidden information in external legal-command enumeration.

Coverage remains bounded by implemented definitions and domain helpers. Public rule approximations and unsupported commands remain documented by their owning domains; this query layer does not establish complete game coverage.
