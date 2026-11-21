# Political configuration profile

This independent approximate simulator supports paid government and policy changes
for major players. All loadout and government choices remain external. This is a
usable simulator economy, not an official Civ VI equation, native calibration, or
a claim of complete government/game coverage. NPC political behavior is unchanged.

`Player.free_configuration` is the one durable unused opportunity. Successful
civic completions open it, including outright grants, immediate overflow completion
and each repeatable cycle; idempotent ordinary grants do not. World Era changes
open it for living majors. A player's personal era advancement does not. Completing
a physical Government Plaza building opens it independently of any legacy reward;
the district, placement, repair, pillage and imported existing infrastructure do
not. Actual changes to derived slot counts at supported wonder completion,
city transfer/removal and Congress activation/expiry also open it. Trusted edits
to public containers are fixture construction, not checked transition APIs.

Multiple triggers coalesce into one opportunity. A successful `SetGovernment` or
`SetPolicies` consumes it once. Successful `EndTurn` expires the old opportunity
**before** settlement; any civic/building completion during that outgoing settlement
opens a new opportunity which survives to the following own activation. The engine
finishes authorized upkeep and callbacks and never chooses replacement cards or
ends a further major activation. These consumption/timing choices are explicit
simulator interpretations of public descriptions, not verified expansion timing.

Both configuration commands otherwise use the installed immutable
`Ruleset.political_configuration_pricing`. The provisional balance curve is
`ceil((base_gold + per_completed_civic_gold * distinct_completed_civics) * speed / 100)`
in hundredths of Gold. Stock coefficients are 10,000 (100 Gold) plus 500 (5 Gold)
per distinct completed civic identity. Repeat cycles do not add identities. Speed
zero uses the existing effective-100 convention. Coefficients must be nonnegative;
custom zero prices work. Widened evaluation rejects a price outside the supported
treasury range. No Gold/Faith purchase discount is applied.

This progression curve was deliberately chosen as temporary balance roughness.
Public manual/wiki descriptions establish that paid changes exist, but the
consulted sources did not establish their equation or scaling. Historical numerical
reports do not calibrate this curve. Editable coefficients and one pure evaluator
allow later refinement without a general pricing framework or historical ledger.

`SetPolicies` commits distinct eligible cards fitting current civilization-aware
slots, with the **maximum feasible number** of distinct eligible supported cards.
Typed slots fill from their category; remaining cards can fill wildcards. A limited
custom catalog can therefore be complete while leaving physical slots vacant.
Sparse/empty selections do not create repeatable free repairs. Empty is legal only
when maximum feasible fill is zero and it changes the current set. Same-set
permutations, duplicate/ineligible cards, incomplete targets, invalid governments,
unaffordable changes and no-ops reject atomically, preserving Game and all three
RNG streams.

An invalid, obsolete or underfull current loadout creates mandatory external
repair. Retained cards remain serialized; they are never silently purged. Repair
`SetPolicies` is free. `SetGovernment` is allowed through that blocker, subject to
its own prerequisites and quote, and clears the cards after its single debit. Its
accompanying complete loadout repair is free. Merely empty/invalid cards do **not**
make further government switches free. Higher capture/civilian blockers still take
precedence. Anarchy suppresses repair and configuration until existing recovery;
its full/zero interval and adoption history are unchanged. Maximum feasible zero
does not impose an impossible fill obligation.

Owned `PolicyLoadoutView` projects slots, actual current cards, per-card eligibility,
maximum cardinality, repair status and distinct government/policy quotes. Missing
quote context never means free. Government destinations all share that actor's
government quote, while target admission still validates each destination. Quotes
are pure: advertised amount equals validated prepared debit and is charged once.
The observation-only policy family represents all changed complete combinations
without Cartesian enumeration; shuffled greedy matching samples full loadouts,
and deterministic fallback finds a changed complete choice or returns none.

A structurally overcapacity loadout suspends all card benefits until external
repair; the engine does not choose which cards to retain. Underfull but fitting
loadouts retain benefits from individually eligible cards. `effects_enabled`
projects this suspension in the owned view.

Fresh Game-aware policy effects/modifiers filter only slotted card identities
through the existing eligibility owner. Thus an obsolete card retained pending
repair does not produce fresh foreign/global callback effects. Already captured
settlement inputs finish their authorized settlement; later consumers use current
eligibility. The pure production and upgrade kernels receive explicitly eligible
policy identities from their Game-aware or observation adapters. Player-only pure
helpers without world context are trusted evaluators over caller-validated cards,
not alternate gameplay eligibility authorities.

Nine stock policies require an open Great Person race.

| Policy | Required race | Public description |
| --- | --- | --- |
| Inspiration | Great Scientist | [Card](https://civilization.fandom.com/wiki/Inspiration_%28Civ6%29) |
| Invention | Great Engineer | [Card](https://civilization.fandom.com/wiki/Invention_%28Civ6%29) |
| Laissez-Faire | Great Merchant | [Card](https://civilization.fandom.com/wiki/Laissez-Faire_%28Civ6%29) |
| Literary Tradition | Great Writer | [Card](https://civilization.fandom.com/wiki/Literary_Tradition_%28Civ6%29) |
| Military Organization | Great General | [Card](https://www.civilopedia.net/en-US/gathering-storm/governments/policy_military_organization/), [player report](https://www.reddit.com/r/civ/comments/14xfgf2/nonobsolete_policy_card_disappeared/) |
| Navigation | Great Admiral | [Card](https://civilization.fandom.com/wiki/Navigation_%28Civ6%29) |
| Revelation | Great Prophet | [Card](https://civilization.fandom.com/wiki/Revelation_%28Civ6%29) |
| Symphonies | Great Musician | [Card](https://civilization.fandom.com/wiki/Symphonies_%28Civ6%29) |
| Traveling Merchants | Great Merchant | [Card](https://civilization.fandom.com/wiki/Traveling_Merchants_%28Civ6%29) |

Laissez-Faire's Great Admiral effects share the card's Great Merchant
requirement. Revelation also expires for a player who can no longer earn a
Great Prophet, including immediately after recruiting one. These checks use
the simulator's Great Person roster, era cutoff, and Prophet recruitment rules.
An expired card loses its effects immediately and follows the free policy repair
described above. Race-exhaustion behavior for Frescoes and Strategos remains
unverified.

Military Organization adds two movement points to a Great General's budget on
recruitment and at the start of each owner activation while the card is active.
Recruitment checks the race after the claim, so the final recruit starts with
the base allowance. Configuration and race changes during an activation leave
already granted movement budgets intact. [December 2020 Game Update](https://store.steampowered.com/oldnews/?appids=289070&enddate=1609488000&feed=steam_community_announcements)

Science Foundations stays eligible through Scientist and Engineer exhaustion.
The April 2021 update fixed its premature obsolescence when Great Scientists
ran out. [April 2021 patch notes](https://support.civilization.com/hc/en-us/articles/37658471845523-Patch-Notes-April-22-2021),
[player report](https://www.reddit.com/r/civ/comments/14xfgf2/nonobsolete_policy_card_disappeared/).

Public-description basis: the publisher's
[Civ VI manual](https://cdn.cloudflare.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf?t=1663263035),
[Government wiki](https://civilization.fandom.com/wiki/Government_%28Civ6%29),
[Government Plaza wiki](https://civilization.fandom.com/wiki/Government_Plaza_%28Civ6%29),
[Policy card wiki](https://civilization.fandom.com/wiki/Policy_card_%28Civ6%29) and
[Anarchy wiki](https://civilization.fandom.com/wiki/Anarchy_%28Civ6%29).
Expansion-era trigger additions are community-described. See also
[government switching](government-switching.md) and
[Plaza lifecycle](government-plaza-lifecycle.md) for their bounded profiles.
