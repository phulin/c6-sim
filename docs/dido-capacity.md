# Dido Government Plaza capacity

This independent simulator uses public descriptions, not original-engine code or native parity evidence. The [Gathering Storm Civilopedia Dido entry](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_dido/) specifies +1 trade-route capacity for the Government Plaza district and each Government Plaza building. The public [Trade Route wiki](https://civilization.fandom.com/wiki/Trade_Route_(Civ6)) describes the bonus as occurring after building the district or its buildings. Sources consulted November 11, 2026; the Civilopedia search index supplied its ability text while direct page fetching returned HTTP 403.

The implemented capacity query adds one for each currently owned, completed Government Plaza-family district and one for each installed building whose Ruleset definition names that district family. Placement and production investment grant nothing before completion. Building names and tiers are not hardcoded; compatible custom buildings and district replacements use the same rule. Unknown building definitions and buildings defined for other district families grant nothing. The authoritative district store, its owning city, and its building inventory determine the result; no permanent player capacity ledger is added.

## Explicit simulator lifecycle profile

The public ability prose does not settle Dido-specific pillage persistence. The wiki's general discussion of capacity losses from pillaged commercial infrastructure does not establish the Government Plaza behavior. This implementation therefore declares the following simulator profile rather than claiming an exact Civ VI lifecycle:

- Capacity survives district and building pillage while the completed district and installed buildings remain. Repair restores operation but grants no extra capacity.
- Capacity follows the current city owner, provided that owner currently has Founder of Carthage. Historical builders do not keep the bonus after ownership loss. Removing the trait removes its derived capacity.
- Removing a building removes its contribution. Removing the district or its city removes all of its contributions. An incomplete district grants nothing, even if an imported malformed snapshot contains installed buildings.
- Lower capacity does not retroactively cancel active routes. The existing trade validator and command discovery use the shared capacity query to govern new routes. Existing cancellation and route contracts retain their behavior.

This change does not alter the simulator's baseline trade-capacity sources, route pathing, capital relocation, or district production bonus. It adds no serialized fields and performs no RNG draws. Synthetic tests complete actual district/building production and establish extra routes, verify menus agree with validation, and exercise ownership, custom definitions, pillage/repair, removal, serialization and other trade constraints. Public descriptions support the core +1-per-completed-item rule; persistence and ownership details above are explicit approximation choices, not native acceptance claims.
