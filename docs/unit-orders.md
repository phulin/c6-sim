# Ordinary unit orders

This independent simulator implements an approximate, public-documentation-inspired
profile. It does not claim native Civilization VI parity.

`Unit.standing_order` is `None`, `Sleep`, `Alert`, or `Fortify`. It is serialized
with the unit and survives activation resets. `Unit::needs_orders()` derives
policy attention from that intent. Movement, attacks, charges, activity history,
and defensive fortification remain separate state. No readiness cache is stored.
The prior inert `asleep` field is removed; the enclosing snapshot schema changes
with this release and old snapshots are rejected rather than silently migrated.

The owned primitive action family advertises legal Sleep/Alert/Fortify/Wake and
Disband commands. Waiting does not disable other legal commands: an external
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
It respects that observer's concealment detection (including adjacency and naval
post-attack reveal). Another unit's detector, city vision, or shared empire vision
cannot wake it. War/peace and ownership changes are rechecked at every published
decision. Alert wakes even in the activation where it is issued if a visible
hostile is already present. It never chooses combat, retreats, or ends a turn.
Based aircraft use their installed unit sight and ordinary sight obstruction in
this approximate profile; their home base does not provide shared Alert vision.
Deployed aircraft require explicit air-domain commands, preserving patrol and
interception. Existing passive AA remains independent of standing orders.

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
Existing airlift/forced-retreat tests retain their semantic order-clear assertions.
No proprietary material, original-game execution or reverse-engineering evidence
was consulted or used.
