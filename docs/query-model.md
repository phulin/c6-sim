# Derived gameplay values

This is an approximate Civilization VI-inspired simulator. Queries establish simulator behavior, not native parity or complete Civilization VI rules.

`Game` stores authoritative ownership, improvements, selected production, religion, alliances, earned abilities and independent RNG streams. `Ruleset` holds immutable definitions. The functions in `query` derive current values from those inputs without mutation or RNG draws. There is no entity-component framework, effect event bus or query cache.

`tile_yields` computes terrain and plot effects. `worked_plot_yields` adds the consuming city's city-state and special-improvement context; citizen allocation and city totals use that same function. Nazca Lines cannot receive citizens. Amenities include current pillage, regional and manufactured-luxury state.

City housing combines typed contributions from city infrastructure, improvements, wonders, policies, civilization traits, city-states, governors, religion, and corporate growth bonuses. `query::housing::breakdown` reports applicable nonzero contributions from authoritative state. Display and growth use the same evaluation. The Mohenjo-Daro bonus compares with base water housing, and the whole view rounds the combined improvement housing while growth retains its fractional remainder. The legacy quotient and remainder also apply to signed custom improvement amounts. The total-only queries do not collect explanation rows.

`city_yields` assembles worked tiles, specialists, districts, buildings, wonders, live routes and domain effects. It applies typed yield percentages, governor and envoy effects, loyalty penalties and final civilization conversions. `production_yield` handles bonuses specific to the selected item, keeping military or district policies from multiplying unrelated yields. Unique replacements are compared against their base families for prerequisites and district duplication.

`unit_stats` combines the definition with wounds, earned Great Person abilities, nearby auras, promotions, civilization abilities and dedication effects. Opponent-dependent combat bonuses stay in the engine's explicit combat context. Movement entry and cost are separate queries: geography, embarkation, borders, stacking, roads, control zones and terrain are evaluated from current state.

Ordinary and theological combat share unit modifier sources and condition checks. Owned cities, operating buildings, completed wonders and beliefs of the owner's founded religion contribute alongside player, civilization, government and active policy modifiers. Each source contributes once per matching modifier. Conditions use the unit's current tile and class and its owner's research and war state. Theological combat uses `ReligiousStrength` modifiers. Ordinary combat uses `CombatStrength` modifiers.

Tagma declares its +4 Combat Strength or Religious Strength support in its unit definition using the same additive operations and ownership and range conditions as regional wonders. The simulator applies the bonus to a different same-owner land unit within one hex, including a unit sharing the source's hex. Combat Strength and Religious Strength each use their strongest applicable support value. The query uses current unit positions and owners and accepts legacy custom `support_aura` definitions through the same conditions and operations. [Byzantium & Gaul Pack release notes](https://steamcommunity.com/games/289070/announcements/detail/2810766522590540590)

`trade_route_yields` delegates to the canonical trade model, which derives output from current route, destination, policy, alliance, dedication, city-state and geographic state. Incoming yields belong to the destination city and are assembled by that same module. Trader movement and route completion remain authoritative trade transitions.

Purchase and production eligibility share one implementation with an explicit acquisition context. Unit definitions distinguish ordinary training, purchase-only acquisition and explicit grants. Purchase and route eligibility helpers expose domain restrictions. Actions additionally validate actor ownership, resources, capacity, range and observed information. These truth-state queries must not be used to disclose hidden information in external legal-command enumeration.

Coverage remains bounded by implemented definitions and domain helpers. Public rule approximations and unsupported commands remain documented by their owning domains; this query layer does not establish complete game coverage.

Installed government abilities add scoped current contributions. Project rate
bonuses apply only to selected projects, including continuous processes; city
production and specialty Culture use the existing district facts. Unit combat
uses an explicit class/key selector. Own-government Tourism joins the ordinary
global-source percentage for normal and adjacency sources. Power and strategic
income retain their respective source and settlement owners.

During government-return anarchy, the selected government remains visible as
identity while active-government contributions and policy slots are absent.
City and route yields apply the same four-yield suppression used by settlement;
Food and Production retain their ordinary calculations after benefit removal.
The actor's own serialized government phase gates government/card choices without
inventing an empty replacement loadout or a policy-repair obligation. Transfers
and non-yield grants are not inferred from these generated-income previews.
See [government switching](government-switching.md).

Construction choices use the same placement/acquisition predicates as execution, with an explicit map knowledge boundary. Current visible facts can rule out a target; stale or unknown required map facts retain a conditional order. Own recruitment restrictions, prices, specialty capacity and aircraft capacity are projected separately from spatial legality. The observer builder does not construct a partial `Game` or call its truth-state construction validators.

This visibility profile treats completed wonder claim keys as global public completion broadcasts. It exposes neither their builder identities nor locations through that fact. Historical claims continue preventing rebuilding after razing. Placement reads remembered/visible resource information and does not use unrevealed strategic resources to prune advertised choices.

Recurring Science has a separate empire calculation. City queries retain local
Science; a national current-state query sums city, founder and pre-founding
inputs and applies the additive empire rate once. Settlement reuses its frozen
city work rather than querying every city again. Government/policy `Target::Player`
Science modifiers and explicit empire contributions enter this stage; local
Taruga, Pingala and Kilwa contributions retain city scope. Instant research
credit and boosts remain separate. See [Babylon/Hammurabi](babylon-traits.md).

Freshwater source assessment covers river, natural-wonder, classified lake and
Oasis sources. Palgum's Food comes from an actual operational building effect;
replacement identity supplies no runtime bonus. Free-building effects use the
shared construction assessment and its installed-family checks without a
currency affordability test. No derived income or water-body ledger is stored.

## Legacy modifier admission

`Simulator::new` and snapshot loading check the target and effect of each legacy
`Modifier` in the supplied rules and in player and city state. The target names
the recipient, so a modifier stored on a city can still target units.

| Target | Supported legacy effects |
| --- | --- |
| `Player` | `TradeCapacity` and `YieldPercent` for recurring Science. Other yield components must be zero. |
| `City` | `FlatYields`, `YieldPercent`, `Amenities`, `Housing`, `ProductionPercent` and `DistrictAdjacencyPercent`. |
| `Unit` | `CombatStrength`, `Movement` and `ReligiousStrength`. |
| `Plot` | — |

Tile yields from wonders use a typed `Rule` with `RecipientKind::Plot` in
`WonderDef::modifier_rules`. Improvements have their own typed effects.

For City `ProductionPercent`, a `UnitClass` condition selects unit production and
a `District` condition selects construction of the district family. Other
conditions use the city context and affect general Production.
`DistrictAdjacencyPercent` applies to the district family named in the effect.
