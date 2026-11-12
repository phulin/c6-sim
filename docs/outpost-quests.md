# Nearby outpost city-state quests

This independent, approximate simulator implements a city-state request to destroy
one particular Barbarian Outpost. It is not an original-game parity claim.

The [public Civilization Wiki quest description](https://civilization.fandom.com/wiki/City-state_%28Civ6%29#Quests)
lists an outpost within five tiles, failure when somebody else destroys it, and
replacement eligibility at the next World Era. The indexed public page was
consulted on 2026-11-11; direct fetching was blocked. Public wording does not
settle center-versus-border distance or target discovery. This simulator uses
hex distance at most five from any currently issuer-owned City Center. Territory
edges do not extend that radius.

The living city-state's external policy chooses `IssueQuest` with
`DestroyBarbarianOutpost(PlotId)` for a contacted, living major at peace, without
an outstanding or already resolved request in this era. Issuer action grants list
live eligible camps even when hidden from the recipient. This is an explicit
profile choice: the issuer may communicate the chosen target as a semantic quest
fact. Issuance does not reveal terrain, units, improvements, or other camps, and
does not mark map tiles discovered. Foreign eligibility views receive no camp
inventory. Only the issuer sees its available offers and issued requests; only
the recipient sees its own pending request in the city-state public view.

A real unit entry or coastal raid clears the camp through the shared clearing
boundary. The existing `OutpostCleared` event completes the clearer’s matching
quests through `grant_envoys`, retaining its policy/leader multipliers, religion,
war alignment and levy callbacks. Each successful request grants one base envoy;
it does not create an additional dispersal-gold or clearing event. Other
recipients fail. A wartime clearer cannot earn a quest reward.

Central camp removal invalidates target requests before a plot can be reused.
Neutral removal, annexation, invalid terrain, and climate submergence award no
quest envoy. The crate-private clearing producer performs the existing gold/activity,
religion and historical research callbacks before queuing `OutpostCleared` last.
It preserves its actor’s request only until that queued event resolves. No generation counter is needed: replacing a removed camp
cannot revive its old requests. Direct mutation of public state containers is
fixture construction, not a gameplay removal API; snapshot validation rejects a
pending request with no live target.

Success remains in `quest_completed_era`; failure is serialized separately in
`quest_failed_era`. Either blocks replacement in its resolution era, and external
policies can issue a new eligible request in a later World Era. War also suspends
issuance until a World Era transition while the pair is peaceful; peace alone does
not remove that barrier. See [ordinary quest lifecycle](citystate-quest-lifecycle.md). Failures never
appear as successful completion statistics. Pending requests and failed-era
history survive snapshots. Selection, observations, resolution and bookkeeping
add no RNG draws; adding an issuance choice may intentionally change NPC policy
selection among eligible actions. Existing map/gameplay/policy RNGs remain
independent.
