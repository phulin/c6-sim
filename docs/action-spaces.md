# Structured policy action spaces

This is an independent, approximate Civilization-inspired simulator. These APIs do not describe exact native Civilization VI rules or the separate c6 project.

`action_space::from_observation(&Ruleset, &Observation)` constructs typed choices without access to `Game`. `ActionSpace.families` is the structured policy contract. A family carries `Availability` and the explicit `Obligation`s it resolves. `unavailable_domains` reports missing observation contexts or adapters. `Known` means the supplied view establishes the choice. `Conditional` means the external policy can issue an order whose result depends on undiscovered or stale facts. Execution still preflights the complete command.

District and wonder orders require the actor to confirm their placement prerequisites. `Availability::Unconfirmed` exposes an unresolved prerequisite through `availability`, while membership, sampling and compatibility representatives cover selectable orders. Confirmed failures are omitted. Validation checks the same disclosed placement facts before preparing the action. Discovering a qualifying adjacent tile can confirm a placement while other adjacent tiles remain hidden.

Navigation uses public geometry and owned movement capabilities. Hidden occupants must not remove a navigation destination. The engine must resolve a navigation order that encounters hidden blocking information by revealing/stopping through ordinary resolution; an atomic invalid-command response would itself become a hidden-state oracle. Observation equivalence is a contract: identical rules and observations produce identical action spaces, regardless of hidden state or gameplay RNG.

District pillage and coastal raids share the district target assessment with execution. A ready pillager can inspect intact buildings on its visible hostile district plot. A ready coastal raider can inspect them on adjacent visible hostile land plots. This local disclosure supplies the inventory needed to offer an exposed building or the district itself. Distant and fogged foreign building inventories stay undisclosed.

Finite choices retain ordinary typed commands in their domain (`Trade`, `Espionage`, `Air`, `Culture`, `Diplomacy`, and so on). `extend_finite` accepts choices from owner-safe adapters. Passing a list filtered against hidden truth violates its contract; wrapping a truth-filtered list in a family does not make it safe.

Compound choices use domain types rather than a generic form schema:

- `PolicyLoadoutOptions` stores available cards and military/economic/diplomatic/wildcard slot counts, including civilization changes. `contains` accepts every distinct fitting subset except the unchanged loadout. Sampling does not materialize combinations.
- `DealOptions` contains typed `TermsOptions` for both sides, a target, and an inclusive duration range. Gold, per-turn gold, favor, luxury copies, strategic quantities, cities, work transfers, prisoners, joint-war casus, missions, borders, friendship, alliances and peace remain explicit fields. Unknown counterpart bounds use `Knowledge::Unknown`; they are never replaced with zero. A typed `TermsBudget` binds immediate gold, mission fees, projected income and existing installments to the chosen duration. Mutual friendship, peace, alliance and joint-war terms are checked together. `WorkOptions` independently represents source identity knowledge and recipient slot knowledge. Incompletely established counterpart constraints remain conditional; sampling never fabricates hidden IDs or slots.
- `BallotOptions` stores every target, both sides, all affordable positive vote counts and an explicit abstention option. Vote cost uses the Congress implementation's shared function.
- Founding families expose arbitrary bounded city/religion names, including public excluded religion names. Rock Band naming and purchases accept arbitrary nonblank, control-free names up to 80 Unicode characters. Suggested names are compatibility samples and do not constrain policy-selected names.
- Congress emergency families expose the entire aid amount interval and all affordable invitation vote counts, including approval and rejection.

`ActionFamily::contains` checks view-level parameter membership. It does not replace authoritative command validation. `ActionSpace::sample` selects a family and then its parameters, prioritizing families that resolve a pending obligation. It consumes only the `Rng` explicitly supplied by the caller; policies must supply their private stream. Sampling is intentionally not uniform over all possible complete commands. All supported loadout subsets and numeric amounts have nonzero sampling support. Unknown identity collections remain explicit; random sampling uses disclosed identities only.

Pending city dispositions take priority over pending civilian dispositions for the acting player. The engine and action space admit choices for the highest pending priority, and the policy can resolve any owned pending entity at that priority. This also exposes pending civilian dispositions to NPC policies. Other obligations must be resolved before ending the turn and are preferred by sampling. Ordinary orders remain available when only those obligations are pending.

`representative_commands` returns every bounded finite choice and one deterministic sample per compound family for compatibility. Neither it nor `Decision.legal_commands` is an exhaustive enumeration. Policies requiring arbitrary quantities, names, ballots or policy sets should use the structured family constraints.

The observation constructor and each domain adapter must be reviewed separately from the representational coverage of `ActionFamily`. Having a typed variant for a domain does not establish complete discovery of its available commands. Native parity and complete Civilization VI coverage are not claimed.

Ordinary attack families include a required `mode` alongside attacker and targets. Hybrid units yield separate melee and ranged families, so sampling, membership and representative commands preserve the external policy's exact choice. `Command::Attack` also requires `mode`; a defensive melee stat alone does not permit a melee attack. Unsupported modes reject without gameplay or RNG mutation.

Policy loadout families now contain changed maximum-feasible complete selections,
with actor-owned quotes and maximum-fill facts. Sampling/fallback never manufactures
sparse repairs. Government quotes are distinct from policy-repair quotes. See
[political configuration](policy-configuration.md).
