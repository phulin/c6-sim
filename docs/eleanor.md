# Eleanor: Court of Love

This is a public-description implementation in the independent approximate
simulator. It makes no original-engine or exact Civilization VI parity claim.
The typed `CourtLove` leader trait applies with either England or France.

Each surviving Great Work in a city currently owned by an alive Eleanor major
player contributes -1 loyalty per round to each foreign city within nine hexes
of that city's center. The `great_works` loyalty-breakdown component is the term
used for settlement. Works are counted from their authoritative current locations
and the culture subsystem's destroyed-work set. Creation, movement, trade, theft,
city ownership changes and removal therefore need no duplicated work counters.
Pillaging a building does not destroy a surviving hosted work or suppress this
term. Round settlement builds work counts once and freezes loyalty deltas,
citizen pressure and prospective recipients before processing any rebellion.

When a major or city-state city reaches zero loyalty, a unique positive strongest
ordinary citizen-pressure source with Court of Love creates a `CourtOfLove`
`DefectionIntent`. This ability does not require a nearby Great Work to trigger.
The city remains owned by its previous player at zero loyalty until the recipient
responds externally through `RespondDefection`. It never temporarily becomes a
Free City. The recipient's decision includes the typed offer; a valid offer is a
mandatory decision before that recipient can end their turn. Loyalty settlement
holds a pending city's loyalty at zero. Ownership and living recipient/previous
owner eligibility are checked again at response, while the pressure facts that
created the offer remain frozen. Capture or destruction clears ownership-bound
decisions; a stale invitation is rejected. On the next loyalty settlement, an invalid Court
offer for a still-zero, still-original-owned city completes ordinary Free City
rebellion at 100 loyalty. Changed ownership or removal only discards the stale
offer; reconciliation never transfers a new owner's city.

Acceptance uses the existing city transfer lifecycle, clears occupation, sets
loyalty to 100 and removes accumulated Free City pressure. The normal simulator
entity reconciliation checkpoint handles aircraft and religious references.
This peaceful transfer creates no conquest disposition, plunder or declaration/
conquest grievance reward. Refusal creates an ordinary Free City with 100 loyalty
and records the recipient's rejection. Ordinary rebellion reactivates and reuses
an existing inactive Free Cities faction rather than failing transfer into a
dead recipient. This is robust handling for restored or synthetic state; the
simulator's current capture elimination path only eliminates major players.
This preserves the existing ordinary
Free City invitation/rejection system, now represented by the same typed intent
and the same required external response.

## Declared profile choices

Public descriptions do not settle every branch. These choices are simulator
rules, not inferred native facts:

- A tie for strongest ordinary citizen pressure creates an ordinary Free City.
  The old owner's pressure participates in that comparison. The existing
  cumulative ordinary Free City recipient ranking still breaks ties by PlayerId.
- The Great Work penalty is separate from ordinary citizen pressure. Cultural
  alliances suppress citizen pressure through the existing alliance rule; this
  profile leaves the Great Work term active. Eleanor cannot qualify for direct
  accession through Great Works alone when her citizen pressure is suppressed.
- City-state cities can qualify for direct accession, while retaining their
  existing +20 loyalty protection. Free Cities use the ordinary pending-defection
  path; they do not create a second Court of Love queue.
- Declining a direct offer creates a Free City and excludes that recipient from
  subsequent pressure/defection candidacy under the existing rejection-history
  contract. Ownership changes clear that history; the immediate decline-to-Free
  City transition preserves the new rejection explicitly.
- An offer is eligibility at the rebellion boundary, not immediate acquisition.
  Other actors may act until the recipient's turn; pending acquisition grants
  no ownership, capture rewards or immunity to capture. Recipient elimination
  invalidates the offer. At the next round's loyalty boundary, a still-original-
  owned zero-loyalty city becomes a Free City; it cannot recover and silently
  cancel the committed rebellion. That fallback city receives no second loyalty
  tick in the same settlement.

## Public references and checks

The [GS Civilopedia Eleanor description](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_eleanor_france/)
states the per-work nine-tile penalty and the skip-Free-City outcome.
The [GS manual](https://cdn.2kgames.com/manuals/civilization-vi/gathering_storm/2KGMKT_CIV6_Gathering_Storm_PC_Online_Manual_V7_US.pdf)
also describes Court of Love (page 23).
[Zigzagzigal's public GS England guide](https://steamcommunity.com/sharedfiles/filedetails/?id=1905994186),
Court of Love parts 2/5 and 3/5, explains citizen pressure, cultural alliances,
refusal producing a Free City and the possibility of flipping city-states. Its
alliance wording does not separately resolve Great Work penalty suppression;
the distinction above is explicit.

`tests/eleanor.rs` exercises normal Great Writer creation, nine/ten-tile movement,
actual trading and spy theft, surviving works in pillaged buildings, city
transfer/removal hooks, explained settlement, both civilization selections,
strongest/rival/tied pressure, city-states, simultaneous rebellion, external
acceptance/refusal, Foment Unrest, recipient-only offer views, mandatory response,
stale ownership/dead-recipient rejection, pending Game serialization and RNG
stability. These are synthetic public-rule regressions, not native comparisons.
