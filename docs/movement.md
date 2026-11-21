# Movement budget

Unit definitions and movement modifiers use whole movement points. Unit state,
movement queries, owned views, and movement reports use `MovementPoints`, which
stores integer quarters. JSON exposes points such as `2`, `1.25`, and `0.5`.
Whole-valued numbers remain valid movement values, while snapshot loading
requires the current schema and rules identity. A unit's activation records its
granted budget for the expensive first-step exception. Separate activation
activity records whether the unit acted or attacked for recovery and combat.

| Land route | Movement per connected edge | River bridge |
| --- | ---: | --- |
| Ancient | 1 | No |
| Classical | 1 | Yes |
| Industrial | 0.75 | Yes |
| Modern | 0.5 | Yes |
| Railroad | 0.25 | Yes |

The cost and bridge traits are published in the Gathering Storm Civilopedia.
Roads discount edges with usable routes at both ends. This simulator uses the
slower tier for mixed edges and requires both endpoints to support a bridge.
An Ancient route edge across an unbridged river costs three points and
ignores the destination's other terrain surcharges. Off-route river crossings
retain the simulator's additive hills and feature costs. Route discounts apply
where the unit can legally enter, including enemy roads. The public entries
describe like-tier roads and leave these mixed, pillaged, and hostile cases
incompletely specified. [Ancient Road](https://www.civilopedia.net/en-US/gathering-storm/improvements/route_ancient_road/) · [Classical Road](https://www.civilopedia.net/en-US/gathering-storm/improvements/route_medieval_road/) · [Industrial Road](https://www.civilopedia.net/en-US/gathering-storm/improvements/route_industrial_road/) · [Modern Road](https://www.civilopedia.net/en-US/gathering-storm/improvements/route_modern_road/) · [Railroad](https://www.civilopedia.net/en-US/gathering-storm/improvements/route_railroad/)

A player's personal research era upgrades already laid roads in their territory
when research completes. Traders upgrade each traversed land segment using the
trader owner's tier, including neutral land, and preserve a higher tier or rail.
Engineers place the owner's tier or build rail through the existing Steam Power
and resource rules. Road IDs in JSON retain `0` for no route, `1–3` for Ancient
through Industrial, and `4` for railroad. Modern uses `5`. The Civilopedia identifies
road era requirements and trader construction on passage. [Trade routes](https://www.civilopedia.net/en-US/gathering-storm/concepts/trade_1/)

A legal land or water step normally requires its price. A unit at its full
activation allowance can take an expensive step and finish at zero. An escort
pair tests each member's budget against the larger step price and charges both.
Zone of control can end a legal step after its cost check. Known facts govern
admission, and a rejection leaves the game and all RNG streams unchanged. An
admitted order prepares either a step with its movement costs or a stopped
attempt. Hidden terrain, occupants, or a rival's Music Censorship can stop an
order. A stopped attempt spends the remaining budgets and reveals the
attempted tile. Validation reports whether the order is admitted in both
cases. Move reports expose the initiating unit's outcome and remaining
movement after the transition settles.

Water steps cost one point. Embarkation and disembarkation spend up to three
points in this profile, or one with an eligible facility or modeled unit bonus.
The remaining points carry across the transition. The Civilopedia documents
embark eligibility, the Harbor discount, and civilization bonuses. The ordinary
three-point transition and how much it may consume are simulator assumptions
consistent with public descriptions. [Embarkation](https://www.civilopedia.net/en-US/gathering-storm/concepts/movement_5/) · [Harbor](https://www.civilopedia.net/en-US/gathering-storm/districts/district_harbor/)

Improvement and district pillage spends up to the normal three-point price, or
the existing discounted price, when any movement remains. Other tactical
actions retain their modeled readiness and exhaustion behavior. Linking an
escort and changing movement stats preserve the current remainder. Upgrade,
formation, and ownership transfer retain their existing exhaustion effects.
Entering a fresh activation resets the budget. Restoring a snapshot preserves
the current remainder and its recorded allowance. [Pillaging](https://www.civilopedia.net/en-US/gathering-storm/concepts/combat_13/)

Redcoat's definition owns `free_disembark`. Movement profiles carry separate
embark and disembark prices, so installing that capability on another unit
changes its landing price without granting free embarkation. The public
[Civilopedia Redcoat entry](https://www.civilopedia.net/en-US/rise-and-fall/units/unit_english_redcoat/)
says “No disembark cost.” This simulator interprets that as a zero-price whole
water-to-land step, including hills, features and river surcharges. Roads and
facilities do not increase that price. That terrain interaction is an explicit
approximate profile choice; public text does not establish every interaction.
Existing civilization and Amphibious discounts remain symmetric unless the
unit definition grants free landing. A positive remaining budget is still
required; zone of control may exhaust it, occupancy still blocks entry, and a
hidden obstruction still stops and exhausts the attempt. Escorts use the larger
member price and both budgets, so an ordinary companion can consume the pair's
movement even when the Redcoat's own landing price is zero.


[Canal and Panama connections](canals.md) permit naval passage through retained
two-port layouts over unchanged land terrain. Admission, observed movement,
maritime routes, naval movement cost, ZOC and relevant support/flanking checks
consume those connections. Pillaged ordinary Canals block new naval entry; a
ship already inside can leave through a retained usable connection. Normal land
traversal remains available. [Golden Gate crossing](golden-gate.md) adds a
directional land deck over unchanged water; its endpoints and road costs, unit
surfaces and itinerary modes use the retained bridge layout.


[Ordinary shoreline cliffs](cliffs.md) block land/embarked surface changes in
both directions unless the unit has personal scaling or the selected owned
Harbor exception applies. Each escort member must qualify independently.
Golden Gate deck travel remains land; ships and embarked passengers below it
remain maritime. Cliff memory retains both presence and absence without exposing
unseen changes. [Gitarja religious shore transitions](gitarja-shore.md) cost
zero in either direction, while preserving the existing positive-budget gate
and ordinary technology, cliff, ocean and occupancy restrictions.


[Conditional readiness](start-movement.md) grants Maryannu +2 on qualifying
open land and Berserker +2 in qualifying enemy territory when assigning a fresh
allowance. These installed definition capabilities do not modify continuous
`unit_stats` or grant extra movement after entering a qualifying tile mid-turn.
The recorded budget survives leaving it. Ordinary movement, escorts and policy
grants consume the same assigned allowance.


Heavy Chariot and War-Cart each install an open-terrain +1 starting grant through
the same [chariot readiness](chariot-readiness.md) capability. Viking Longship
installs sea-only [Coast readiness](longship-mobility.md) +1. Their base movement
remains distinct from the assigned budget, and subsequent entry/exit grants
nothing. The sea timing is an explicit public-rule inference.

## Passing through occupied tiles

Move To and Automate Exploration can cross a visible, nonhostile unit's tile
even when the stacking rules prevent stopping there. This includes passing
through a friendly garrison at a City Center. Borders, terrain, domain, and deck
access still apply. Move Unit needs a legal endpoint for its single step.

A passage spans the entire run of occupied tiles and ends at the next legal
stop. Every Escort Formation member must be able to reach it during the current
activation. The simulator charges each edge at the formation's highest
applicable cost. If an occupied tile exhausts any member's movement through its
price, a shore transition, or a zone of control, the route cannot use it for
passage. A route that fits after a budget reset can wait at the current legal
stop. A hidden obstruction stops every member at that stop and reveals the
attempted tile.

The formation occupies only the legal destination. Recognized waypoint sight
can chart terrain and trigger discoveries, and passage can grant natural wonder
and Pilgrim benefits. Ongoing visibility is based on the final position.
Hostile entry effects, Tribal Village rewards, Barbarian Outpost clearing, and
Bermuda Triangle displacement require a legal stop for their normal callbacks.
These settlement details are simulator rules. [Civilization VI manual, Stacking and Zones of Control](https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf?t=1740607040#page=71)
