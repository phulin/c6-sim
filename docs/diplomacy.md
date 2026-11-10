# Diplomacy, governors, city-states and loyalty

This is a standalone public-documentation-based simulator. It uses approximate rules and its own deterministic RNG; it has no original-engine dependency or native-parity claim.

Use `diplomacy::Command` through `SystemCommand::Diplomacy`, or `diplomacy::apply_checked` when integrating directly. Validation precedes mutation. Responses, governor choices, quests and defection decisions belong to external policies. An NPC decision must use the same explicit command boundary. Immutable observations and legal-action queries do not select responses or consume RNG.

- [Treaties, wars and alliances](diplomacy-treaties.md): directional negotiated baskets, externally accepted missions and promises, eleven casus types, joint and ongoing wars, grievance histories, diplomatic visibility, gossip, war weariness, lease expiration and alliance benefits.
- [Governors, city-states and loyalty](governors-citystates.md): governor identities and promotions, assignments and replacement, city-state abilities, envoy influence, levies, population pressure and pending defection choices.
- [World Congress](congress.md): resolutions, votes and emergency decisions belong to the congress domain.
- [API contract](api-contract.md): command dispatch, typed snapshots and policy observations.

`diplomacy::observe` exposes the caller's negotiations and agreements, authorized gossip, owned governor details, own city loyalty calculations and known city-state information. It omits other players' private proposals, promises, assignments and quests. Pending IDs and gameplay identities survive serialization.

Representative legal actions do not enumerate every possible multi-item offer. Callers can construct custom baskets and validate them. Domain documents identify reduced formulas and remaining scope; a typed command or a passing synthetic test does not establish exact Civilization VI behavior or completion of the whole game.
