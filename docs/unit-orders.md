# Ordinary unit orders

This independent simulator implements an approximate, public-documentation-inspired
profile. It does not claim native Civilization VI parity.

`Unit.standing_order` is `None`, `Sleep`, `Alert`, `Fortify`,
`MoveTo { destination }`, or `AutomateExploration`. It is serialized
with the unit and survives activation resets. `Unit::needs_orders()` derives
policy attention from that intent. Movement, attacks, charges, activity history,
and defensive fortification remain separate state. No readiness cache is stored.
The prior inert `asleep` field is removed; the enclosing snapshot schema changes
with this release and old snapshots are rejected rather than silently migrated.

The owned primitive action family advertises legal Sleep, Alert, Fortify,
Wake, Disband and Automate Exploration commands. Waiting does not disable other legal commands: an external
policy may explicitly move, attack, work, promote, upgrade, or issue a domain
command. Existing activity/attack callbacks clear the order. Explicit rest-preserving repairs and spy operational commands resume attention without marking activity or changing defense and allowances. Cosmetic naming and passive targets remain unchanged. Explicit escort
link/unlink and ownership transfer also clear attention intent. Carried aircraft
retain orders while their carrier moves: they have not flown. Wake clears intent
only; it does not restore movement, attacks, charges, rest, or fortification.
Skip explicitly resumes attention and exhausts movement without breaking rest.

Entering Sleep/Alert/Fortify exhausts remaining movement and requires positive
movement. The order itself does not mark activity or erase attack allowances.
That timing is a simulator profile choice, not a source-established native timing
claim. Fresh movement and attacks return normally at activation even while
waiting. Idle recovery and ordinary fortification settlement continue. Fortify
requires the installed permission and a non-embarked unit; Alert independently
requires `UnitDef.can_alert`, including naval combat and based fighters but not
support, civilian, religious, or bomber definitions in the stock profile. Alert
also requests defensive fortification when permitted. Waking preserves defense
until an actual activity breaks it. Sleep/Fortify remain until another explicit
order or activity; damage alone does not wake them in this profile. Public sources
conflict on Sleep-on-attack timing, so no current-game equivalence is asserted.

After command effects, reconciliation and visibility refresh, Alert examines only
hostile units inside that particular observer's installed sight and line of sight.
It respects that observer's concealment detection, including adjacency and naval
post-attack reveal. Another unit's detector, city vision, or shared empire vision
cannot substitute for local detection. War, peace and ownership changes are
rechecked at every published decision. Alert wakes even in the activation where
it is issued if a qualifying hostile is already present. Waking only resumes
attention.

An eligible based fighter on Alert checks ordinary surface line of sight from
its current home, including a moving Aircraft Carrier. Its owner must already
be able to see the hostile through normal visibility and concealment rules.
This keeps fogged enemies from being inferred through an order change. The local
check supplies neither shared vision nor concealment detection to other rules.
Onboard aircraft contribute to the carrier's separate sight rule. Deployed
fighters require explicit air-domain commands, and interception depends on patrol
status. Existing passive AA remains independent of standing orders. The specific
wake rule for based aircraft is a simulator choice informed by the published
purpose of Alert and the player report of the based fighter's Alert button.

NPC policy respects waiting for its existing ordinary/tactical unit-action
branches. It never chooses voluntary Disband or Wake as a fallback. Sleep is an
intentional low-priority rest choice; Alert/Fortify use defensive priority. Major
policy remains the existing random placeholder; every major action is explicit.

Disband requires full health, grants no refund, and needs no remaining movement
or attacks. It rejects levied units, active traders, pending captured-civilian
choices and pending religious/spy promotion choices. Spy missions and deployed
aircraft require their domain commands. A carrier may be disbanded while loaded:
all aircraft based on it, including deployed patrols, are removed with it in stable
unit-ID order. Cargo health, movement and orders do not prevent the carrier order.
No automatic evacuation, refund, combat reward or new policy decision occurs.
External policies can rebase cargo first to preserve it. The public carrier-loss
rule motivates this simulator profile; public sources do not establish the precise
native voluntary-delete or deployed-patrol result. Based aircraft remain directly
disbandable under the ordinary guards. The engine's usual global mandatory-decision
gates still apply.

Deletion uses the existing lifecycle: roster, escort, trader, air, religion,
Great Person, spy, NPC and civilization references are cleaned. An escort peer
survives with its allowance reconciled. Deletion is not combat defeat, religious
defeat, plunder, or Great Person activation and awards none of those effects.
A major with no cities and no units after deletion is eliminated in this profile.
Sequencing advances to the next living actor without settling dead-actor upkeep;
with no surviving major the game finishes before an NPC activation. This is a
simulator rule for an explicit terminal command, not an implicit player policy.

## Move To

`Command::MoveTo { unit, destination }` stores a destination chosen by the
acting policy for an owned ordinary land or sea unit. A spent unit can queue
the order for its next activation. The unit starts moving immediately if it
has movement and continues after the normal allowance reset in later
activations. The owning policy can see the order and replace or cancel it
through the existing activity and Wake commands. Arrival clears the order.
An Escort Formation follows the most recently issued Move To or Automate
Exploration order. The route accounts for every member’s terrain and embarkation.
No route path, allowance estimate, or RNG state is stored with the destination.

The action space suggests visible endpoints within two hexes without searching
for paths. Policies can submit longer remembered endpoints directly and use
`unit_orders::plan_move_to` to inspect a route from their observation. The
planner minimizes estimated movement cost, then step count, with stable
plot and surface tie breaks. It uses remembered terrain, rivers, cliffs and
roads, currently disclosed occupants and border information, and known
infrastructure connections. Ordinary embarkation, naval passage, bridge
decks, and tunnel exits are available within these knowledge limits.
[Occupied-tile passage](movement.md#passing-through-occupied-tiles) requires a
legal stopping tile and enough movement to reach it. Paths
through uncharted plots, air movement, spy travel, active trade routes, and
special movement orders require their own commands. Search is bounded to
4,096 expanded route states and 16,384 tunnel tile reads.

Before moving from each legal stop, the route uses the current owner observation
again. Movement uses ordinary resolution, including escort movement, zone of
control, entry and civilian capture effects, research triggers and refreshed
visibility. Move To never chooses a combat command. A mandatory city, civilian
or policy decision pauses the route until the policy resolves the gate.
An exhausted budget or an unaffordable step leaves the destination queued.
An unreachable or newly blocked route requests new orders. A hidden
obstruction takes the normal committed stop, exhausts the movement budgets,
and reveals the attempted tile. Finding no route in disclosed facts leaves
current budgets intact. The planner estimates movement price, while turn
costs, stale facts, zones of control, and the 64-segment activation work limit can
alter arrival timing. Route steps appear in the normal event trace. The direct
single-step report remains specific to individual movement commands.

The official manual describes shortest-route continuation, queueing at zero
movement, overrides and return to attention when obstacles make travel
impossible. This profile uses the simulator's own movement costs and
disclosure rules. [Official manual, Multiple-Turn Move Orders](https://steamcdn-a.akamaihd.net/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) · [Civilization Wiki, Unit](https://civilization.fandom.com/wiki/Unit_%28Civ6%29)

## Automate Exploration

`Command::AutomateExploration { unit }` delegates recurring movement toward
uncharted tiles for an owned ordinary land or sea unit. The order starts with
the current movement budget and continues at the next owner activation after
movement resets. At zero movement it queues until then. Wake and the usual
explicit activity and replacement orders cancel it. The unit never selects
combat, foreign diplomacy, or End Turn. A blocking city, civilian or policy
decision leaves the order queued until the policy resolves the decision.

A frontier is a reachable remembered plot beside an uncharted plot. The same
bounded route search as Move To selects the frontier with the least estimated
movement cost, then fewest steps, then stable plot and surface order. At the
frontier, any still-uncharted neighbor can be attempted as one ordinary step
in ascending plot-ID order, subject to known obstacles. Exploration replans
from each legal stop and stores only standing intent. Normal decision discovery can
offer the command from ownership and domain facts without looking for routes.
Aircraft, spies, active trade routes, and units with pending civilian disposition
require their own commands. The search makes no plans for airlifts, raids,
attacks or other special movement orders.

A disclosed hostile unit in the explorer's own sight ends the order without
spending movement. Other units' sight can inform route avoidance of disclosed
hostile occupants but cannot provide this local interruption. Exploration
also avoids remembered foreign city centers, including stale memories and
peacetime cities, because ordinary entry requires an owned city. Concealment
uses the same local sight and detection as Alert. A step encountering an
undisclosed blocker, or an enemy occupant the ordinary step would otherwise
enter, uses the normal committed stop and consumes movement without entering.
This avoids attacks, captures, destruction and Great Person retreat from
automated movement. A fully charted map or a search that finds no reachable
frontier returns the unit to attention. An unaffordable step can wait for the
next activation. Automatic steps use the same limits, settlement and trace as
Move To.

Land explorers stop when their movement brings an owner-disclosed Tribal
Village into their own sight or their next step would enter a visible
village. Any remaining movement stays available. A blind attempt that would
enter an undisclosed village spends the usual stopped-step budget, remembers
the attempted terrain and reports the village's plot. Village rewards remain
available through ordinary manual entry.

The official manual describes a recurring exploration order. The publisher's
preview identifies land and sea exploration and interruption for enemy sight
and Tribal Villages. The frontier heuristic and exact stop timing are
simulator choices.
[Official manual, Automate Explore](https://downloads.2kgames.com/civilization/vi/manuals/eu/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) · [Publisher preview, automation](https://store.steampowered.com/news/posts/?appids=289070&enddate=1467986409&feed=steam_community_announcements)

## Public sources and evidence limits

Accessed 2026-11-11. Sources establish broad behavior; exact UI availability,
movement timing, complete subtype eligibility and the voluntary loaded-carrier
loss rule remain explicit simulator profile choices above.

- [Official manual, unit orders and air combat](https://cdn.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf?t=1636653176): persistent Sleep/Fortify, manual Wake and separate based/deployed aircraft. Launch refund text is superseded.
- [Official Fall 2016 update](https://store.steampowered.com/news/posts/?appids=289070&enddate=1481022830): damaged units cannot be deleted; deletion no longer pays gold.
- [Official Winter 2016 update](https://store.steampowered.com/news/posts/?appids=289070&enddate=1484862490&feed=steam_community_announcements): Alert waits until the unit spots an enemy.
- [Aircraft Carrier documentation](https://civilization.fandom.com/wiki/Aircraft_Carrier_%28Civ6%29): aircraft on board are lost when the carrier is destroyed. Applying base loss to voluntary deletion and deployed patrols is an explicit profile choice, not a native-parity claim.
- [City-state documentation](https://civilization.fandom.com/wiki/City-state_%28Civ6%29): levied units cannot be deleted.
- [Support-unit Alert counterexample](https://gaming.stackexchange.com/questions/398601/in-civilization-6-how-to-keep-mobile-sam-on-a-stay-alert-mode): Mobile SAM Sleep/Skip distinction. Stock Alert capability is explicit and remains a bounded approximation for other subclasses.
- [Based versus deployed fighter UI report](https://steamcommunity.com/app/289070/discussions/0/2787117798303284618/): based fighters show Sleep/Alert; deployed fighters do not. A player report, not an authoritative complete air rule specification.
- [Active trader player checks](https://www.reddit.com/r/civ/comments/umm0cl/): current Gathering Storm active-route deletion restriction. Idle traders are handled separately.

`tests/unit_orders.rs` exercises persistence, rest and defense, budget-independent
Wake, local/concealed contact, direct override, NPC attention, zero-refund deletion,
terminal actor sequencing, escort cleanup, loaded-carrier cargo and patrol removal,
RNG preservation, snapshot replay and explicit invalid-branch atomicity.
Exploration checks include land and naval continuation, fogged obstructions,
local sight, decision gates and manual Tribal Village claims. Existing airlift/forced-retreat tests retain their semantic order-clear assertions.
No proprietary material, original-game execution or reverse-engineering evidence
was consulted or used.
