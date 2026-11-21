# Unit economy

The approximate Gathering Storm rules use whole strategic resources at Standard speed. Gold and production are stored in hundredths. `UnitDef.resource_cost` holds the strategic resource and quantity. The stock catalog moves the older unit resource requirements into this field, and registry validation rejects legacy requirements and unknown strategic resources.

A training order pays when its production investment is created. The investment keeps the receipt through switches and snapshots. Resuming or completing that order can proceed with an empty stockpile. A purchase creates a separate unit and pays its own resource and currency charges. An explicit grant waives initial acquisition costs. [Strategic resource rules](https://civilization.fandom.com/wiki/Resource_%28Civ6%29).

Standard material costs are generally 20 for ordinary units and 10 for resource-dependent unique units. The catalog uses one resource upfront for fuel-dependent units and explicitly gives the Rough Rider no resource cost. The governor resource percentage uses the city's established Black Marketeer fact. [Swordsman](https://www.civilopedia.net/en-US/gathering-storm/units/unit_swordsman/), [Berserker](https://www.civilopedia.net/en-US/gathering-storm/units/unit_norwegian_berserker/), [Fighter](https://www.civilopedia.net/en-US/gathering-storm/units/unit_fighter/), [Rough Rider](https://civilization.fandom.com/wiki/Rough_Rider_%28Civ6%29), [Black Marketeer](https://civilization.fandom.com/wiki/Black_Marketeer_%28Civ6%29).

The Standard-speed upgrade formula approximates gold as 10 plus twice the increase in base production cost. It reproduces published Warrior upgrades to Swordsman at 110 gold, Hypaspist at 130 and Legion at 150. Corps and fleets pay twice the individual upgrade cost, and armies and armadas pay triple. Both multipliers apply to resource charges. A same-resource upgrade waives the resource charge. [Gathering Storm worked examples](https://steamcommunity.com/sharedfiles/filedetails/?id=2544889936), [formation and upgrade rules](https://civilization.fandom.com/wiki/Unit_%28Civ6%29).

Professional Army, Retinues and Force Modernization contribute their declared discounts through the immutable policy definitions. Raven King discounts both gold and resources for levied units. Resource-exempt units retain their exemption. The simulator applies the ordinary card discount first, then the levy discount, rounding each retained cost up to the next stored unit. That stacking and rounding convention is an approximation. Field upgrades follow actual owner replacements through consecutively researched successors, then quote the original and final definitions once. Final funding failure rejects the whole command without choosing an earlier destination. See [field progression](unit-progression.md) for the bounded policy and remaining uncertainty. [Retinues](https://www.civilopedia.net/en-US/gathering-storm/governments/policy_retinues/), [Raven King](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_matthias_corvinus/).

Authoritative commands and the owned policy view evaluate the same cost and affordability rules. Upgrade execution checks both funds before debiting either. Production selection and purchase use the prepared quote after their remaining checks pass.

## Turn settlement

Strategic extraction reads the owner's city territories. A revealed deposit connects through the appropriate operating improvement or when a city, district or wonder already occupies the tile. Offshore oil rigs connect water deposits. Fuel deposits produce three units of Coal, Oil or Uranium and other strategic deposits produce two at Standard speed. Unowned, unrevealed and pillaged deposits supply nothing. [Strategic resources](https://civilization.fandom.com/wiki/Resource_%28Civ6%29), [Oil](https://civilization.fandom.com/wiki/Oil_%28Civ6%29), [Coal](https://civilization.fandom.com/wiki/Coal_%28Civ6%29), [Uranium](https://civilization.fandom.com/wiki/Uranium_%28Civ6%29).

Recurring income combines deposit bonuses from policies, established Victor, civilization abilities and dedications with the grants from wonders, Spaceports, Great People, city-state access and Automaton Warfare. Hattusa supplies two of each revealed strategic resource without a connected domestic deposit. City-state resource income now arrives at its beneficiary's own settlement, once per activation, before fuel spending. The stockpile receives recurring gains up to 50 of each resource plus ten per active Barracks, Stable, Armory or Military Academy. A stockpile already above its current cap can be spent normally and receives no recurring additions until it falls below the cap. [Hattusa](https://www.civilopedia.net/en-US/gathering-storm/citystates/civilization_hattusa/), [Stockpile rules](https://civilization.fandom.com/wiki/Resource_%28Civ6%29).

The simulator collects strategic income, settles unit fuel, and uses the remaining stock to generate power. These stages run once during owner settlement. All city yield and production-rate quotes use the resulting power network before any growth or completion changes that network. A later redistribution affects future queries and settlements. This order is the simulator's deterministic convention.

One formation pays the same recurring strategic upkeep as one individual. Gold maintenance uses 150% of individual cost for corps and fleets and 200% for armies and armadas. Conscription, Levée en Masse and the Varangian Guard reduce each unit's gold bill, and Elite Forces adds a combat-unit surcharge. Costs floor at zero per unit. The gold charge is applied after city production as part of the treasury settlement. Existing treasury debt remains supported. [Unit maintenance](https://civilization.fandom.com/wiki/Unit_%28Civ6%29), [Conscription](https://www.civilopedia.net/en-US/gathering-storm/governments/policy_conscription/).

Snapshots preserve each owner's most recent paid fuel facts, including demand, actual payment, unfunded unit count and the participating unit IDs. Each participating unit loses one Combat Strength per unfunded unit using that fuel, up to 20. Defensive Anti-Air strength is unaffected. A new unit or a unit whose fuel type changed joins the next settlement and has no prior shortage penalty. With mixed upkeep rates, the simulator funds the cheapest consumers first, breaking ties by stable unit ID. Any fractional funding of the next consumer is spent and that consumer still counts as unfunded. Resource-exempt grants bypass fuel spending and the associated shortage effects. [Strategic resource shortage](https://civilization.fandom.com/wiki/Combat_%28Civ6%29).

Ordinary recovery requires at least one of the unit's strategic resource in stock. A fully funded fuel unit keeps full Combat Strength with an empty stockpile and still needs a remaining resource to recover. A fuel unit from an unfunded group waits for its next funded settlement. Resource-exempt units follow the ordinary recovery rules without the stock test. These choices apply to activation recovery. Explicit healing rewards keep their own rules. [Gathering Storm strategic resources](https://www.well-of-souls.com/civ/civ6_gatheringstorm.html), [Zero-surplus Giant Death Robot example](https://steamcommunity.com/app/289070/discussions/0/1744521521326646443/).

Unit emissions follow actual paid Coal, Oil and Uranium upkeep at half the corresponding power fuel rate. Advanced Power Cells halves this contribution again. The simulator records both personal and global emissions. [Climate mechanics](https://civilization.fandom.com/wiki/Climate_%28Civ6%29), [April 2019 balance update](https://civilization.fandom.com/wiki/Civilization_VI_April_2019_Update).

Direct formation orders keep distinct single/corps/army investments and payment
receipts. Material acquisition is twice the single-unit quote for a Corps/Fleet
and three times for an Army/Armada, including the profile's initial fuel
acquisition. Existing recurring fuel settlement charges one unit's
upkeep for either formation, and gold maintenance uses 150%/200%, shared with
merged formations. Purchases pay independently while preserving the trained
copy's progress. Free duplicate-production rewards carry the completed order's
formation and remain pending with it if no deployment slot exists. [Formation
resource and maintenance rules](https://civilization.fandom.com/wiki/Unit_%28Civ6%29).

[Unit availability](unit-availability.md) applies editable technology/civic hard
stops to new training and purchases independently of funds and strategic stock.
New military orders give way to recruitable successors when strategic stock can
pay the successor's acquisition cost for that formation rank. Existing field
units use separate upgrade rules. Banked production retains its investment and
historical payment, and active production uses the one-edge migration profile.
