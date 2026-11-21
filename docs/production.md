# City production

Each city has one active order and can schedule future orders in its Production
Queue. The simulator counts the active order toward the eight-item limit.
`EditProductionQueue` appends an order, moves or removes waiting orders by
zero-based position, swaps one with the active order, removes the active order,
or retries an idle queue head. `SetProduction` directly selects work and keeps
the waiting orders, consuming a matching waiting entry for a unique commitment.
The queue and its edit choices are private to the city owner. [Gathering Storm FAQ](https://support.civilization.com/hc/en-us/articles/37663317924883-Civilization-VI-Gathering-Storm-FAQ).

The city bank keeps separate investments for finite targets, including the
plot and typed layout for a district or wonder and the target identity for a
repair. Switching or removing orders preserves work and any strategic resources
already paid. A queued district or wonder reserves its confirmed site and locks
its cost under the ordinary placement rules when appended. Other waiting orders
begin or resume an investment at activation. Buildings and ordinary projects can
follow their planned district, and later buildings can follow their planned
building prerequisites. Timed, unique, and other special prerequisites still
use their ordinary restrictions. Continuous processes require direct selection
and leave existing overflow available.

After a completion, the city attempts its first waiting order and carries excess
Production into the next finite investment. Ordinary upkeep resolves one
completion per city. Repair Outer Defenses can use overflow immediately when
it becomes active under its existing recovery rules. If the next order fails
its start checks, it stays at the head with no payment or overflow applied.
An idle city with a waiting order can End Turn and retry after upkeep settles
income and environment. It earns regular Production only after it starts work.
The owner can also retry immediately, edit the queue, or choose a different
active order. An idle city with an empty queue still needs a production choice.

Starting a strategic unit or project charges the quoted stock once. Resuming or
completing that copy uses the same payment record. Repeated queued units or
projects acquire a new investment and pay again after the prior copy completes.
Buying a separate unit has its own quote and preserves all copies scheduled for
production. Purchasing or granting a queued unique structure removes its
matching entry. If unit deployment is blocked, the active order retains its
work and payment until a slot opens.

Training or buying a Military Engineer requires Military Engineering and an
operating Armory in that city. An Armory replacement qualifies. Adding a
Military Engineer to the queue checks the same prerequisite. If the Armory
stops operating, a waiting order stays in the queue and an active order keeps
receiving Production. Starting and completing work wait for the building to
be restored. The owner can switch to repair and then reselect the order with
its original investment.
[Military Engineer](https://www.civilopedia.net/en-US/gathering-storm/units/unit_military_engineer/).

Land combat units trained or bought with Gold or Faith deploy on the city's
operating Encampment, including the Ikanda and Thành. If the district cannot
accept the unit, the simulator tries the City Center and then its neighboring
tiles in the usual order. Civilian and support units use City Center
deployment. [Encampment](https://civilization.fandom.com/wiki/Encampment_%28Civ6%29),
[City Production](https://civilization.fandom.com/wiki/City_%28Civ6%29#City_Production).

Game Speed scales the Production required to train units (including formations)
and construct ordinary buildings, districts, wonders, and finite city projects.
The simulator applies the speed percentage after the ordinary cost modifiers,
rounds down to a hundredth of Production, and keeps positive costs at a minimum
of one hundredth. Banked work and per-turn output use the same Production units
at every speed. Fixed-cost projects such as Launch Earth Satellite use their
configured costs, completion rewards, and any strategic resource payments.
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
clears the active selection and queue and preserves city investments and their
historical payments. Razing removes the city and its investments. [Civilopedia
pillage and repair](https://www.civilopedia.net/en-US/gathering-storm/concepts/combat_13/).

When another city completes a wonder, losing sites and queue entries are removed
and half of their invested work becomes overflow. During turn upkeep, the simulator may migrate a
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

These are public-rule approximations. Queue editing, site reservation timing,
blocked-order behavior, district discount formulas, temporary hazards on
unfinished construction, capture inheritance, and obsolete unit payment details
remain simplified. Overflow preserves effective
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


[Wonder sites](wonder-sites.md) reserve physical plots when first selected or queued.
The site retains admitted placement facts and the complete layout, while the
bank owns all invested work. Initial clearing yields no harvest. Switching and
resuming preserve both authorities, and race/destruction cleanup removes matching
records. [Canals and Panama](canals.md) use typed ports and side-district
footprints instead of changing land terrain into water.

## Repeatable district projects

| Project | During production | Completion award |
| --- | --- | --- |
| Campus Research Grants | 15% of Production as Science | 10 Scientist |
| Holy Site Prayers | 15% of Production as Faith and double passive pressure from the city's majority religion | 10 Prophet |
| Theater Square Festival | 15% of Production as Culture | 5 each for Writer, Artist, and Musician |
| Commercial Hub Investment | 30% of Production as Gold | 10 Merchant |
| Encampment Training | 15% of Production as Gold | 10 General |
| Harbor Shipping | 15% of Production as Gold | 10 Admiral |
| Industrial Zone Logistics | Full city Power | 10 Engineer |
| Bread and Circuses | +0.5 Loyalty pressure per citizen | +20 local Loyalty |
| Bread and Circuses (Coastal) | +1 Loyalty pressure per citizen | +20 local Loyalty |

A project that converts Production uses the city's positive rate for that turn,
including project bonuses. The city gains the extra yield alongside full work
on the project. A queued or interrupted project keeps any invested work. Chops,
Production grants, and carried overflow contribute to completion without another
recurring yield payment. [City project list](https://civilization.fandom.com/wiki/List_of_projects_in_Civ6),
[Industrial Zone Logistics](https://civilization.fandom.com/wiki/Industrial_Zone_Logistics_%28Civ6%29).

The simulator samples Holy Site Prayers during simultaneous religious pressure
settlement at the round boundary, after players finish Production. A project
still selected in a city with an operational Holy Site and a majority religion
doubles that city's passive pressure. A completed order stops contributing at
that boundary. A queued copy begins contributing once it becomes the selected
order. Trade routes and religious units use their own pressure calculations.
[Gathering Storm Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/wonders/project_enhance_district_holy_site/),
[religious pressure](https://civilization.fandom.com/wiki/Religion_%28Civ6%29#Conversion_by_Religious_Pressure).

Bread and Circuses requires an operational Entertainment Complex, and Bread
and Circuses (Coastal) requires an operational Water Park. District replacements
qualify. The active order adds pressure in the city and within nine tiles,
losing 10% of its local contribution per tile. The simulator adds this pressure
to the source city's age, capital, and emergency weights before applying
distance and cultural dominance. Round settlement uses the selected order
after Production, including an eligible queued copy that just became active.
Completion grants Loyalty immediately, up to 100. The land rate follows its
Gathering Storm project text. The Coastal rate uses its Rise and Fall project
text as the simulator's Gathering Storm approximation. General Loyalty guides
also describe a profile that doubles population for both projects.
[Land project](https://www.civilopedia.net/en-US/gathering-storm/wonders/project_bread_and_circuses/),
[Coastal project](https://www.civilopedia.net/en-US/rise-and-fall/wonders/project_water_bread_and_circuses/),
[Loyalty reference](https://civilization.fandom.com/wiki/Loyalty_%28Civ6%29).

Development is the greater of the player's completed fractions of the
Technology and Civics trees. Each known research node counts once. The base
cost is 25 Production. The simulator approximates progression as
`25 × (1 + 14 × development)` before applying Game Speed, matching the reported
25 to 375 range on Standard speed. The live price updates as the player
completes research, including during active work. Great Person awards use
`base points × (1 + 7 × development)`, rounded down to whole points at every
Game Speed. Patronage applies by class before earned points enter the race or
convert to Faith through the ordinary Great Person rules.
[Project progression and awards](https://civilization.fandom.com/wiki/Project_%28Civ6%29),
[Player observations of project costs](https://www.reddit.com/r/civ/comments/svxi3i).
