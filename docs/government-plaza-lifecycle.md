# Government Plaza and legacy lifecycle

This independent simulator implements a bounded, approximate Gathering Storm-inspired
profile from public descriptions. It has no original-engine dependency or native
parity claim. Complete official gameplay is not claimed. Paid/free political
configuration has its own [documented profile](policy-configuration.md).

Government definitions own tiers 0–4. Chiefdom is tier 0, the ordinary governments
are tiers 1–3, and future governments are tier 4. Renamed/custom definitions use
their installed tier. Each player records the latest successfully adopted identity
at each nonzero tier. Adoption counts still own return-anarchy duration and cannot
reconstruct order. Invalid commands, anarchy expiry, imports and queries do not
invent adoption history. Governmentless factions have no history. Snapshots require
the new explicit facts; no migration guesses order from old counts.

Actual completion of a known tier 1–3 Plaza building chooses the most recently
adopted identity at that matching tier, provided the selected government's tier is
at least that high. The selected anarchy destination supplies that gate and is
already in the tier map. A skipped tier gives no card; no nearest-tier fallback is
used. Chiefdom gives none and there is no tier 4 Plaza/card award. Future governments
can permit late lower-tier awards from recorded histories. All installed legacy
policies bound to the chosen identity are earned together. Policy ownership lives
only in `legacy_cards`; slotting remains an external action, disallowed during
anarchy and while using that card's own source government.

The following rebuild rules are explicit approximate profile choices, because
public rebuild reports are weak and conflicting:

- Earned cards are permanent, with at most one earned government identity per tier.
- A player receives one lifetime Governor Title for the Plaza district and one for
  each building tier 1–3. Changing city, building choice or replacement alias does
  not reset eligibility. Title eligibility is independent of card eligibility: a
  no-card completion can award a title, and a later rebuild can earn a missing card.
- Intelligence Agency grants a spy on each actual new physical completion,
  including rebuilds, through existing deployment/pending-grant handling. Title or
  legacy ineligibility does not suppress that callback.

Repair, pillage, transfer, inventory import and snapshot restore grant no completion
rewards. Explicit acquisition grants use the same real completion callback; granting
an installed building is a no-op. Historical queued completion actors remain the
recorded actors even if ownership changes before dispatch. Standard checked
commands/turns settle callbacks before publishing another decision. Trusted free
grant/production helpers can leave queued events for the next checked execution;
if a caller interleaves a government change before that dispatch, the award uses
the government/tier history at dispatch, not a separately captured earlier identity.

A player can have one physical Plaza-family district, including placed and pillaged
sites. Resuming the same placed site remains legal. Menus and command admission use
the player's own projected districts; foreign hidden districts are irrelevant.
Malformed imported multiple-Plaza states reject validation. Known tier/reward infrastructure
profiles resolve multistep replacement families; Queen's Bibliotheque explicitly
uses tier 2. Unrelated custom Plaza buildings have no guessed tier/reward profile.

Every actual city ownership change destroys that city's Plaza family and buildings,
including conquest before the external Keep/Raze/Liberate decision, gift/trade,
loyalty conversion and liberation. Ordinary districts retain their existing rules.
The former owner's earned cards and lifetime titles remain; the recipient gains no
Plaza, titles, cards or Dido capacity. Recapture does not resurrect the infrastructure.
Rebuilding creates a fresh physical identity. Removal clears board/city/store
references, affected building/site/repair investments and district auxiliary state.
People on the plot remain ordinary map entities. The existing espionage owner
recalls missions with a removed district or changed city host and drops stale
reconnaissance district references. Air bases require Aerodromes, so a Plaza
removal creates no dangling air-base reference.

Culture retains each Work's stable ID, full record and origin. Works in removed
Plaza-building slots (including Queen's Bibliotheque and National History Museum)
are marked lost through the existing `destroyed_works` tombstones. Other city works
are unchanged by district teardown. Lost works do not regain slots/tourism on
recapture or rebuild. This work-loss choice is an explicit approximation: public
sources establish slots and Plaza destruction, but do not reliably resolve whether
native capture relocates or destroys those works. No opaque inventory is invented.

Public references reviewed on 2026-11-11:

- [Government Plaza, Civilopedia mirror](https://www.civilopedia.net/en-US/gathering-storm/districts/district_government/): empire uniqueness and district title.
- [Policy Types, Civilopedia mirror](https://www.civilopedia.net/en-US/standard-rules/concepts/govt_4/): Republican Legacy completion example.
- [Government Plaza wiki](https://civilization.fandom.com/wiki/Government_Plaza_%28Civ6%29): matching-tier/latest-adoption and destruction on ownership change.
- [Queen's Bibliotheque mirror](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_queens_bibliotheque/) and [wiki](https://civilization.fandom.com/wiki/Queen%27s_Bibliotheque_%28Civ6%29): slots, title and espionage immunity; no reliable work-loss resolution.
- [2023 rebuild observation](https://www.reddit.com/r/civ/comments/12iky1u/) and [2021 rebuild bug report](https://forums.civfanatics.com/threads/1-0-11-16-cant-rebuild-govplaza-on-same-location-and-t1-building-it-had-before-it-got-auto-razed.668977/post-16066557): weak, conflicting rebuild observations, not official proof for the selected lifetime rules.

## Adjacency

Each adjacent operational Government Plaza adds one unit of the receiving
district's defined adjacency yield. The bonus stacks with the ordinary district
contribution and enters city income through the ordinary adjacency modifiers and
conversions. The Seowon applies its district penalty and the Plaza bonus in the
same calculation. The Observatory combines the Plaza bonus with its own district,
Farm and Plantation calculations. The Hansa and Oppidum also apply the bonus to
their own Production adjacency. [Government Plaza](https://www.civilopedia.net/en-US/gathering-storm/districts/district_government/),
[Campus](https://www.civilopedia.net/en-US/gathering-storm/districts/district_campus/),
[Seowon](https://www.civilopedia.net/en-US/gathering-storm/districts/district_seowon/),
[Observatory](https://www.civilopedia.net/en-US/rise-and-fall/districts/district_observatory/),
[Hansa](https://www.civilopedia.net/en-US/gathering-storm/districts/district_hansa/),
[Oppidum](https://civ6pedia.x0.com/GS/?l=en_US&p=DISTRICT_OPPIDUM),
[Government Plaza wiki](https://civilization.fandom.com/wiki/Government_Plaza_%28Civ6%29).

For the extra +1, this profile uses neighboring district tiles across city and
empire borders and requires a completed, unpillaged source. Completion and repair
activate it, while pillage and removal suppress it. Those edge rules are inferred
from the general descriptions. In the [ordinary adjacency profile](district-adjacency.md),
the Government Plaza also counts as one source toward a full district pair while
operational. The Gathering Storm launch update describes suppressing minor
placement adjacency from pillaged districts.
[Adjacency bonus wiki](https://civilization.fandom.com/wiki/Adjacency_bonus_%28Civ6%29),
[Gathering Storm launch update](https://steamcommunity.com/games/289070/announcements/detail/1742234241889076456).
