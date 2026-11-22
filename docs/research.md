# Research and government

## Technology and Civics Trees

Each player has a Science track for technologies and a Culture track for civics. An active selection receives new work. Switching selections keeps the work invested by item. Ordinary overflow from a completion or an unselected track remains available to the next selection. A scripted grant can discover an item directly and discards work in that item.

Choose an immediate item or use `ChooseResearchDestination` to set a destination in its tree. A destination schedules its unfinished prerequisites and picks the lowest stable key when several steps are ready. Completion, boosts and direct grants can advance the plan. Canceling the destination keeps the current item. Choosing a different immediate item clears the plan. An available observation carries visible prerequisites, remaining prices and banked overflow. [Gathering Storm Technology Tree](https://www.civilopedia.net/en-US/gathering-storm/concepts/science_4/) · [Gathering Storm Civics Tree](https://www.civilopedia.net/en-US/gathering-storm/concepts/culture_4/)

The current price combines the base cost, Game Speed and world-era multiplier. Earlier-era items use 80%, current-era items 100% and later-era items 120%. The simulator rounds down after scaling. Major civilizations use this price regardless of contact. A price change leaves prior work at its recorded value. Culture allocated to civic work and Inspiration credit also contribute to domestic Tourism. [June 2019 update](https://support.civilization.com/hc/en-us/articles/37662399287443-Patch-Notes-June-18-2019)

When a major civilization completes a technology or civic, City-States and Free Cities missing it can catch up. Once at least half of living major civilizations know the item, rounded up to a minimum of one, eligible players' progress is set to one Science or Culture short of its current price. Each living major counts individually regardless of contact or team membership. Defeated City-States and inactive Free Cities can still receive this progress. Any increase in civic progress adds to lifetime Culture for domestic Tourism. Ordinary income can pay the remaining point when the item is available.

First completion awards the Envoys and Governor Titles listed in the stock completion catalog. Envoys enter the unassigned pool. Seasteads and Global Warming Mitigation each award one Diplomatic Victory Point. Later-era start profiles supply preset reward balances. A saved game preserves its current balances. The Envoy catalog follows the reward icons in the Gathering Storm Civics Tree. Published references disagree on Capitalism and Nuclear Program, whose nodes show no Envoy reward in the source screenshot. [Gathering Storm Civics Tree screenshot](https://comradekaine.com/wp-content/uploads/2024/10/Civ6_GS_Civics.jpg) · [Gathering Storm manual](https://cdn.2kgames.com/manuals/civilization-vi/gathering_storm/2KGMKT_CIV6_Gathering_Storm_PC_Online_Manual_V7_US.pdf)

## Eurekas and Inspirations

One-time boosts apply to their named item even when it is paused. The ordinary amount is 40% of the current full price before civilization and dedication bonuses. A boost can finish an eligible item, and some explicit abilities can grant the full discovery. No excess boost credit becomes banked income. Conditions use current map and ownership facts or persistent events such as building, killing, meeting, founding and trading. Installed triggers include ordinary alliance, Casus Belli and Rock Band requirements. Use the [boost catalog](../src/research_boosts/catalog.rs) for the executable conditions. [Boost reference](https://civilization.fandom.com/wiki/Boost_(Civ6))

Completing an item shares its one-time boost with each other living major civilization on the same explicit team. Team sharing works before contact and can finish even an unselected item whose prerequisites are still missing. The shared credit uses whole Science or Culture points, with the base grant converted to a fraction in increments of 1/256 before recipient modifiers are applied. On Standard speed, an ordinary teammate receives 19 Science for the 50-Science Archery Eureka. If an item lacks a stock boost entry, team sharing records its trigger and awards zero progress. When a shared boost finishes research, that teammate's completion is published before the original completion.

State Workforce requires a completed specialty district. Eligible districts include the Campus and unique specialty districts such as the Lavra. [State Workforce Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_state_workforce/)

## Future Era

At setup, ordinary Future Era technologies draw between 2200 and 2300 Science. Ordinary Future Era civics draw between 3200 and 3300 Culture. Each eligible cost group has equal weight and can be empty. Offworld Mission, Future Tech and Future Civic keep their fixed costs. Each generated node draws prerequisites from the nearest occupied cheaper group. Picks reduce that candidate’s weight from 100 to 1 for the rest of the group, and repeat picks produce one edge. Future Tech always follows Offworld Mission. [Gathering Storm manual](https://cdn.2kgames.com/manuals/civilization-vi/gathering_storm/2KGMKT_CIV6_Gathering_Storm_PC_Online_Manual_V7_US.pdf) · [Future technology layouts](https://civilization.fandom.com/wiki/List_of_technologies_in_Civ6#Future_Era) · [Future civic costs](https://civilization.fandom.com/wiki/List_of_civics_in_Civ6#Future_Era)

Nodes reveal when their prerequisites are known or when a boost or grant reveals the item. A boosted node can still redact unknown predecessors. An observation exposes eligible immediate choices and destinations with disclosed unfinished steps. The layout itself is saved with the game. Future Tech and Future Civic repeat through new policy selections. Each Future Tech completion grants project Production and each Future Civic grants a Governor Title and Diplomatic Favor. Official Tech and Civic Shuffle is outside the profile. [Future Tech Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_future_tech/) · [Future Civic Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_future_civic/)

## Governments and policy cards

Government adoption and policy configuration are separate choices. Governments determine Military, Economic, Diplomatic and Wildcard slots, Influence and active abilities. The stock catalog includes Chiefdom and all four ordinary tiers. Eligible cards depend on research, obsolescence, government, era, age and legacy unlocks. Live effects can change slot capacity. The acting policy chooses a complete maximum-feasible loadout from the current eligible cards and slots. The decision frame exposes separate government and policy quotes, including free changes and paid reconfiguration. A loadout invalidated by slot changes needs explicit repair.

On the activation when a civic unlocks new governments, the player can confirm policy cards, adopt one of the newly unlocked governments for free, and fill its slots for free. The government waiver expires at the end of that activation. The decision frame lists the destinations that qualify alongside the general government quote. [Gathering Storm player report](https://forums.civfanatics.com/threads/fastest-cv-guides-gathering-storm.643946/page-2) · [Government unlock and policy timing](https://forums.civfanatics.com/threads/korea-tiles-and-money-not-what-i-expected.645426/)

Paid policy unlocks use the following base amounts in Gold.

| Game Speed | Maximum | Decrease per turn | Minimum |
| --- | ---: | ---: | ---: |
| Online | 50 | 5 | 10 |
| Quick | 75 | 10 | 15 |
| Standard | 100 | 10 | 20 |
| Epic | 150 | 15 | 30 |
| Marathon | 300 | 30 | 60 |

Let `P` be the higher of the two whole completion percentages for the Technology and Civics Trees. Multiply each base amount by `(100 + 9 × P) / 100` and truncate it to whole Gold. The first turn after the last confirmed loadout starts at the maximum. Each additional turn subtracts the scaled per-turn decrease down to the scaled minimum, and the resulting fee rounds down to a multiple of 5 Gold. At 20% completion on Standard, the scaled values are 280, 28 and 56 Gold. After three decay turns the price is 196 Gold before rounding and 195 Gold after rounding. A saved game without a recorded confirmation uses the scaled maximum until a loadout is confirmed. Paid government adoption uses a separate provisional simulator price. [Gathering Storm policy rules](https://www.civilopedia.net/en-US/gathering-storm/concepts/govt_3/) · [Player measurements of fee timing](https://game.3loumao.org/2535)

Returning to a previously adopted government enters Anarchy. The destination's identity remains selected, its benefits and slots are suppressed, and new Gold, Science, Culture and Faith generation pauses. Food, Production, ordinary costs and transfers continue under their own rules. Anarchy lasts for two owner settlements plus one for each prior adoption of the selected government. Government benefits and card choices return at the next owner activation after the last affected settlement. [Gathering Storm Anarchy](https://www.civilopedia.net/en-US/gathering-storm/concepts/govt_5/)

Government Plaza buildings follow tier-specific requirements and the player's adoption history for legacy cards. The Plaza and its buildings are removed on city transfer. See [governors and city-states](diplomacy.md#city-states-and-governors) for appointments, Influence spending and Loyalty.
