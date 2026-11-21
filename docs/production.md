# City production

Each city has one selected order. The city bank keeps separate investments for
finite targets, including the plot and typed layout for a district or wonder and the target
identity for a repair. Switching orders preserves work and any strategic
resources already paid. Completing an item removes its investment, leaving
excess production for the next finite order. Policies choose the next order,
including another copy of a completed project. A continuous process uses the
selected order directly and leaves existing overflow available.

Starting a strategic unit charges the quoted stock once. Resuming or completing
that copy uses the same payment record. Buying a separate copy has its own
quote and preserves the copy being trained. If deployment is blocked, the
selected order retains its work and payment until a slot opens.

Game Speed scales the Production required to train units (including formations)
and construct ordinary buildings, districts, wonders, and fixed-cost city
projects such as Campus Research Grants and Launch Earth Satellite. The
simulator applies the speed percentage after the ordinary cost modifiers,
rounds down to a hundredth of Production, and keeps positive costs at a minimum
of one hundredth. Banked work and per-turn output are measured in the same
Production units at every speed. Projects use their configured amounts for
completion rewards and any required strategic resource payments.
Continuous processes such as Lijia convert per-turn output without a completion
target. Flood Barriers, repairs including Repair Outer Defenses, and Gold and
Faith purchases use their own cost rules.
[Civilization VI manual, Game Speed](https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf#page=13).

Starting a district places it immediately, reserves the plot, removes eligible
terrain features, improvements and bonus resources without a harvest, and
records the pre-speed cost on the district. The placed site contributes to
adjacency and occupies a district slot. It gains its own operational benefits
and building eligibility after completion. The district keeps its historical
cost when research advances, when an order is resumed, and after completion.
Production uses that cost with the game's speed percentage. Governor purchases
of placed sites and district repairs use the historical cost directly.
[Civilopedia district
placement](https://www.civilopedia.net/en-US/rise-and-fall/concepts/cities_10/).
[District cost and placement rules](https://civilization.fandom.com/wiki/District_%28Civ6%29).

The simulator keeps placed sites through temporary hazards and excludes them
from pillage and repair until completion. Permanent sea rise destroys the
district and removes its construction and repair orders. Ownership transfer
clears the selection and preserves city investments and their historical
payments. Razing removes the city and its investments. [Civilopedia
pillage and repair](https://www.civilopedia.net/en-US/gathering-storm/concepts/combat_13/).

When another city completes a wonder, losing investments are canceled and half
their work becomes overflow. During turn upkeep, the simulator may migrate a
selected unit to its eligible direct successor if it can pay the additional
strategic cost, checking the successor's own shared availability. An independently
invested successor or insufficient stock leaves an available existing order in
place. If the old kind is unavailable, failure to migrate clears only selection
and retains its exact work and historical payment for external reselection.
Research callbacks and round reconciliation also handle unavailable selections;
replayed callbacks cannot migrate an available result again. This timing and the
existing additional-payment accounting are simulator approximations; see
[unit availability](unit-availability.md). [Wonder race
rules](https://civilization.fandom.com/wiki/Wonder_%28Civ6%29). [Unit
obsolescence](https://civilization.fandom.com/wiki/Unit_%28Civ6%29).

These are public-rule approximations. District discount formulas, the effects
of temporary hazards on unfinished construction, capture inheritance, and
obsolete unit payment details remain simplified. Overflow preserves effective
production as a single integer, including production modifiers. [Gathering
Storm overflow](https://civilization.fandom.com/wiki/Production_%28Civ6%29).

A unit order carries its kind and `Single`, `CorpsOrFleet`, or `ArmyOrArmada`
formation. The formation is part of bank identity and serialized commands;
schema 14 replaces the old bare unit-kind payload. Land formations require an
operating Military Academy, naval formations an operating Seaport, plus the
owner's formation civic (including Shaka's earlier land civics). An operating
Ikanda permits land formation orders without the Academy, adds 25 percentage
points to their production rate, and gives each operating building +2 Gold and
+1 Science. Single units receive no formation rate bonus. [Military Academy](https://civilization.fandom.com/wiki/Military_Academy_%28Civ6%29),
[Seaport](https://civilization.fandom.com/wiki/Seaport_%28Civ6%29),
[Ikanda](https://civilization.fandom.com/wiki/Ikanda_%28Civ6%29).

The approximate numeric profile uses 150%/225% base production for direct
Corps/Fleets and Armies/Armadas, incorporating the ordinary facility's training
saving. The Ikanda's additional rate stacks with other production percentages;
an Academy does not apply that facility saving a second time. Currency purchases
use 200%/300% of the single-unit price before the existing discounts. Public wiki
wording differs between its City and Combat pages on purchase ratios; this
explicit profile follows the City's purchase description and is not a parity
claim. Completion and purchase deploy one stable unit carrying the selected
formation, with ordinary training and creation effects. [City purchase rules](https://civilization.fandom.com/wiki/City_%28Civ6%29),
[formation rules](https://civilization.fandom.com/wiki/Unit_%28Civ6%29).


[Wonder sites](wonder-sites.md) now reserve physical plots at first selection.
The site retains admitted placement facts and the complete layout, while the
bank owns all invested work. Initial clearing yields no harvest; switch/resume
preserves both authorities, and race/destruction cleanup removes only matching
records. [Canals and Panama](canals.md) use typed ports and side-district
footprints instead of changing land terrain into water.
