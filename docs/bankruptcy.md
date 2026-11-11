# Bankruptcy profile

This independent approximate simulator implements the public Standard Rules bankruptcy consequence. It does not claim native parity or complete official rules coverage.

The [Civilopedia bankruptcy page](https://www.civilopedia.net/en-US/standard-rules/concepts/gold_4/) describes an empty treasury with a negative budget, one amenity penalty per ten Gold, and automatic unit losses at ten-Gold increments. The [official Civilization VI manual](https://downloads.2kgames.com/civilization/vi/manuals/eu/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf), pp.138–139, gives those thresholds, identifies military units, and applies negative amenities to every city. The [public Amenities reference](https://civilization.fandom.com/wiki/Amenities_(Civ6)#Bankruptcy) describes negative Gold flow. The Gathering Storm Civilopedia concept URL was unavailable during implementation; these numeric thresholds are not separately verified against a current Gathering Storm primary source.

## Settlement

One bankruptcy settlement runs at the end of the outgoing owner's activation, after core city yields, unit/building Gold maintenance, strategic resource upkeep, power settlement, all downstream system upkeep (including founder-belief Gold), and the resulting semantic callbacks. It runs before sequencing to the next actor. Existing production, resource payment, power and callback order is preserved.

Gold uses hundredths, so ten Gold is 1,000 units. Let opening and closing treasury surround that activation's whole upkeep, and let installments be the net actual treasury transfers already paid at round boundaries since this owner's previous settlement. The current budget is `closing - opening + installments`. The unfunded shortfall is the smaller of the negative closing treasury and the negative current budget, each floored at zero. Remaining savings therefore absorb expenses. Positive cashflow does not cause attrition merely because historical debt remains negative. Contractual payments are recorded when actually applied, included once in the next owner settlement, and never charged twice. Debt is preserved, including after disbandment.

The last shortfall and intervening installments are serialized economic history in `SystemsState.bankruptcy`. They are needed because losses change the roster and the prior paid budget cannot be reconstructed from survivors. Queries derive the amenity consequence from that fact with a per-player lookup and no army or city scan, mutation or RNG. Every owned city loses `shortfall / 1000` amenities until the owner's next settlement. A currently positive treasury suspends that penalty immediately. A recovering budget clears the recorded consequence at the next settlement. Consequences do not feed back into the already frozen city yields in the same activation; they affect subsequent yield/growth queries and settlements.

## Automatic losses

Each settlement automatically removes `shortfall / 1000` eligible military units, or all eligible units if fewer remain. Civilian, Religious and Support classes are excluded. The remaining classes are the simulator's military classification, including Recon, aircraft and carriers; zero Gold maintenance does not make a military unit immune. Damaged, promotion-pending and levied military units remain eligible. Bankruptcy never invokes a voluntary action validator or external policy.

The simulator chooses ascending stable UnitId, consumes no RNG and uses structural deletion. Carrier cargo is lost with its carrier; cargo does not satisfy another required selected-unit loss. Lifecycle cleanup removes the owner roster entry, levy membership, escorts, trade references, aircraft registrations and other per-unit registries. There are no combat, religious-defeat, reward or evacuation callbacks. Paid strategic upkeep facts remain historical; the following settlement charges only surviving units. A major with neither cities nor units is eliminated before turn sequencing.

## Explicit approximations

Public clauses do not specify every timing, recurrence, selection priority or partial-savings edge. This profile interprets negative budget as the current unfunded cashflow rather than accumulated debt, charges only the uncovered part after savings, selects units deterministically, applies the same penalty in every city, and repeats losses on each activation that has a new qualifying shortfall. It does not claim those choices are the original game's selector or internal timing. Old snapshots do not carry these economic facts; the mechanics/schema revision must be advanced when integrating this change.

`tests/bankruptcy.rs` exercises real EndTurn thresholds (including hundredths), savings, recurring and contractual income/expense ordering, old-debt recovery, snapshot continuation, pure queries, no eligible military, damaged/levied carrier cargo and escort cleanup, and elimination of a cityless major's last unit.


## Financial roles

`PlayerKind::uses_gold_budget()` is the central simulator role classification: Major and City-State owners use ordinary Gold budgets; Barbarian and Free City owners do not. Nonbudgeted roles pay neither ordinary unit nor building Gold maintenance and receive no bankruptcy losses, amenity penalty, or bankruptcy budget history. Actual Gold income, pillage rewards, strategic-resource upkeep, and power processing keep their existing behavior. Levy Gold upkeep follows the current controller's financial role. This profile is always active, not an optional bankruptcy bypass.

This is a **simulator modeling choice**, not a verified original-game maintenance exemption. Public [Barbarian](https://www.civilopedia.net/en-US/gathering-storm/concepts/world_6/) and [Free City](https://www.civilopedia.net/en-US/gathering-storm/concepts/free_cities_1/) descriptions establish camps, spawning and defensive behavior but do not specify their treasury accounting. The ordinary sovereign-budget model is unsupported for these roles; full official NPC financial behavior remains unresolved and remains part of the broader coverage goal. City-States are treated separately and retain their modeled treasury, maintenance and insolvency consequences; this does not claim verified official City-State bankruptcy thresholds or timing.

Player kinds are immutable in supported gameplay. Snapshot validation rejects bankruptcy history keyed to a nonbudgeted role, while retaining legitimate historical facts for Major and City-State owners, including defeated owners. Tests run real NPC EndTurns for a maintained camp, Free City buildings/defenders, and funded/unfunded City-State budgets, verify strategic upkeep still pays, and check snapshots, history admission and RNG.
