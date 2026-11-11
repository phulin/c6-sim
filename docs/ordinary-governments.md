# Ordinary Tier 1–3 government effects

This is an independently authored, approximate Gathering Storm-inspired profile,
implemented from public descriptions. It has no original-engine dependency or
native parity claim. Government effects are installed definition data. Existing
city economy, housing, production, combat experience, trade, diplomacy and purchase
owners consume those facts through `active_government`, including the complete
anarchy interval. No derived government state or additional RNG stream is stored.

| Government | Active effects in this profile |
|---|---|
| Autocracy | +1 each yield per local Palace, operating Government Plaza building and Diplomatic Quarter building; +10% wonder production |
| Oligarchy | +4 strength for land melee, anti-cavalry and naval melee; +20% unit experience |
| Classical Republic | +1 Housing and Amenity in cities with a qualifying district; +15% Great Person points |
| Monarchy | +1 Housing per operating wall level; +50% influence; +2 Favor per operating Renaissance Walls |
| Merchant Republic | +10% Gold in cities with an established Governor; +15% district production |
| Theocracy | +5 theological strength; +0.5 Faith per citizen with an assigned Governor; 15% Faith purchase discount |
| Democracy | Ally/suzerain trade routes give +4 Food/+4 Production to both cities; +0.25 alliance points/turn; 15% Gold purchase discount |
| Fascism | +5 unit strength; -15% War Weariness; +50% unit production |
| Communism | +0.6 Production per citizen with an assigned Governor; +10% empire Science |

Tier 1/2/3 definitions also grant 1/2/3 Favor at the existing owner settlement,
exactly once, alongside policy Favor. The three supported Tier 4 definitions grant
4 Favor by the same owner; Chiefdom and governmentless factions grant none.
The prior unconditional +1 Favor placeholder in system upkeep is removed. Congress resolution rewards and pollution
penalties retain their existing separate owner. Government changes preserve
existing balances, production investment and RNG. Aliased or edited definitions
control these effects without stock-name execution fallbacks. The same installed government tier owns the existing influence-rate/threshold
model; renamed definitions do not fall back to stock-key classification.

The current military/economic/diplomatic/wildcard slots are Autocracy 1/1/1/1,
Oligarchy 2/1/0/1, Classical Republic 0/2/1/1, Monarchy 2/1/1/2,
Merchant Republic 1/2/2/1, Theocracy 2/2/1/1, Democracy 1/3/2/2,
Fascism 4/1/1/2 and Communism 3/3/1/1.

A qualifying Republican district is any completed, unpillaged placed district
except the City Center, including non-specialty districts. The same predicate
serves Republican Legacy. Wall and government-building clauses require operating
buildings; unique replacement families qualify. Palace means the existing current
capital Palace model. Assigned Governors qualify immediately for per-citizen
clauses; Merchant Republic requires establishment. These operationality and
pillage choices are explicit simulator rules; the public descriptions do not
establish every native edge or timing order.

Unit production goes through the existing contribution evaluator, including
supported formations, with one government contribution. Nonunit wonder/district
rates affect only the matching production order. Production bonuses do not change
currency prices. Generic modifiers remain only where their scope fits: Fascism
unit strength, Theocracy theological strength and Communism empire Science.

Purchase discounts cover supported production purchases: units, buildings and
Governor-enabled district purchases in the matching currency, plus supported
religious units, Naturalists and Rock Bands for Faith. They do not independently
grant Faith purchase permission. Plot purchases, unit upgrades, levies and Great
Person patronage are separate domains and are not included. General purchases
subtract the government percentage from the existing city/civilization and policy
purchase percentage, clamp at zero, then apply existing unit-cost adjustments.
Existing Congress/unit base-cost and formation pricing happens first. District
purchases apply the existing Governor percentage first, then city percentage minus
government discount. Religious units and Rock Bands apply government discount
before their existing wonder/Congress discounts; Naturalists apply it before the
existing land-unit cost adjustment. Each existing stage truncates integer
hundredths toward zero. These stacking/rounding choices are an approximate profile,
not a statement of native ordering. The same pricing owners serve advertisement,
affordability and action debit. Rock Band `purchase_cost` now takes `&Ruleset` so
custom government definitions also determine its price.

Legacy cards remain actual earned/slotted policies, separate from active
government abilities. Republican Legacy shares the district predicate; Monarchic
Legacy adds operating Renaissance Walls Favor. Existing inherent legacy effects
remain, while active secondary effects (for example Oligarchy XP, Communism
Science and Democracy/Theocracy discounts) are not granted by those cards.

Government Plaza completion now uses the latest adopted government at the building's
matching installed tier; see [Plaza lifecycle](government-plaza-lifecycle.md) for
award, transfer, rebuild and uncertainty rules. Government support remains bounded.
[Political configuration](policy-configuration.md) now supplies paid/free quotes,
maximum-feasible complete loadouts and external repair of retained invalid cards.
Its progression fee is an explicit simulator balance profile with no verified
official equation. No save/native parity or complete government claim is made.

Public evidence used:

- [Official February 25, 2021 patch](https://support.civilization.com/hc/en-us/articles/37660820843667-Patch-Notes-February-25-2021): current four changed slot layouts and Monarchy wall Favor.
- [Official April 2, 2019 patch](https://support.civilization.com/hc/en-us/articles/37662702532499-Patch-Notes-April-2-2019): Democracy's 15% Gold discount overrides the stale Civilopedia 25% description.
- [Digital Democracy Favor](https://civilization.fandom.com/wiki/Digital_Democracy_%28Civ6%29) and [World Congress](https://www.civilopedia.net/en-US/gathering-storm/concepts/world_congress/) support tier-based Favor, including Tier 4.
- [Gathering Storm government descriptions](https://www.civilopedia.net/en-US/gathering-storm/governments/government_democracy/) and the sibling government entries, reviewed in the feature proposal; direct Autocracy/Theocracy fetches returned HTTP 403 during implementation.
- [Classical Republic public description](https://civilization.fandom.com/wiki/Classical_Republic_%28Civ6%29) supports district-qualified Housing/Amenities; the precise operational predicate above is a simulator choice.
- [Gathering Storm public overview](https://www.well-of-souls.com/civ/civ6_gatheringstorm.html) corroborates the changed Communism clauses.

Government and policy configuration have a shared, provisional paid/free economy.
`SetPolicies` now requires maximum-feasible complete distinct eligible cards;
retained invalid cards yield to external repair. This deliberately changes the
old sparse-loadout contract. See [political configuration](policy-configuration.md).
