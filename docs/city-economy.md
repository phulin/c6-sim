# Cities and construction

## Founding and city yields

Found a city with a Settler on an eligible plot. The City Center works automatically and supplies at least 2 Food and 1 Production. The first settlement establishes the capital and its [Domination claim](victory.md#domination). Each city owns its territory and a local Culture bank for border growth. Cultural expansion ranks eligible tiles by distance, revealed resources, water, improvements, Barbarian Outposts, Natural Wonders, yields and nearby unclaimed resources and wonders. The gameplay RNG resolves exact ties. Tile purchases require current permission, even when an unseen ownership change has made a remembered plot ineligible. The base price is 25 Gold per hex of distance and rises with the larger share of completed technologies or civics. Game Speed applies before the price rounds down to a multiple of 5 Gold. City policy discounts and Laurier’s Snow and Tundra discount apply to the rounded price.

When a player becomes active, Science funds technology, then the treasury receives Gold and pays upkeep. Culture funds civics, then the player receives Faith. A completed technology or civic can change the yields credited later in the same activation.

Each city then resolves Production, growth, border expansion, Loyalty and citizen assignments. A Granary completed that activation contributes Food and Housing before growth. Growth uses the opening citizen jobs with any newly available Food sources. Loyalty applies starvation from that same Food balance. A new Monument contributes Culture toward border expansion immediately. Its recurring Culture for civics begins next activation, as do a new Shrine’s Faith and Gold upkeep.

Citizens consume 2 Food each and supply base Science and Culture. The remaining Food contributes to growth after Housing and Amenities adjustments. Growth consumes a population-based threshold scaled by Game Speed, carries excess Food and adds at most one citizen per ordinary settlement. Coastal and freshwater access, improvements, buildings and active abilities contribute Housing. Intact improvements on tiles belonging to the city provide their base Housing within three hexes of the City Center, including unworked tiles. Half-point Housing from compatible improvements counts toward growth even when the displayed whole value rounds down.

Policies can set a city focus, lock worked tiles, or set an exact specialist count for a district with operating slots. A count of zero keeps that district's slots empty. Losing workers or slots reduces the exact count, which can be changed with another policy command after growth or repairs. Clearing a specialist assignment returns the district to automatic allocation, even when it is pillaged. Each remaining citizen works an eligible tile or an operating specialist slot in a district without an explicit count. The simulator ranks jobs by the current focus, breaking ties by tile ID or district ID and giving tiles priority at the same score. Balanced focus maximizes the job score among assignments that meet Food consumption, taking current city Food sources and explicit assignments into account. If every assignment leaves a deficit, Balanced focus picks the highest Food yield and uses the job score to break ties. Worked tiles must belong to the city and be within three hexes. Each unemployed citizen provides 1 Gold and still consumes 2 Food. [Civilopedia Specialists](https://www.civilopedia.net/en-US/standard-rules/concepts/cities_9/) · [Civilization VI manual, p. 102](https://steamcdn-a.akamaihd.net/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf#page=102)

## Amenities and bankruptcy

Cities require one Amenity per two citizens, rounded up. The Palace, luxuries, infrastructure, policies and other installed effects contribute. War Weariness and some conditions reduce the balance. A connected luxury usually supplies one Amenity to each of up to four cities. Perfume, Cinnamon and Cloves each cover up to six. Buenos Aires grants one Amenity to one city for each owned bonus resource type. Larger grants go first, with equal grants following resource definition order. Each grant starts with the cities that have the lowest balance from non-luxury sources and earlier grants. Tied cities keep their current order. Luxury Policy can activate extra copies, extending the grant and starting another pass through the same city list when needed. Duplicate copies are available for negotiation. [Gathering Storm Amenity Sources](https://www.civilopedia.net/en-US/gathering-storm/concepts/cities_17/)

| Happiness | Net Amenities | Non-Food yields | Growth | Loyalty per owner activation |
| --- | ---: | ---: | ---: | ---: |
| Ecstatic | +5 or more | +20% | +20% | +6 |
| Happy | +3 to +4 | +10% | +10% | +3 |
| Content | 0 to +2 | 0% | 0% | 0 |
| Displeased | −2 to −1 | −10% | −15% | −3 |
| Unhappy | −4 to −3 | −20% | −30% | −6 |
| Unrest | −6 to −5 | −30% | Stops | −6 |
| Revolt | −7 or fewer | −40% | Stops | −6 |

The growth modifier applies to Food surplus after consumption. In Gathering Storm, spawning partisans requires a successful Recruit Partisans spy mission. [December 2020 update](https://support.civilization.com/hc/en-us/articles/37661096258323-Patch-Notes-December-17-2020)

Major civilizations and city-states settle an ordinary budget from treasury, current income, installments and maintenance. When the balance cannot fund the budget, the simulator applies an Amenity penalty and can disband military units. The common unit lifecycle handles cargo, escorts, levies and other dependent references. Loss order and settlement timing follow the simulator's [bankruptcy rules](../src/bankruptcy.rs).

## Production and purchases

Choose one active order per city and schedule waiting work in the Production Queue, which holds up to eight entries including the active order. The city preserves invested work and recorded upfront strategic payments when selecting another order. Queuing a district or wonder reserves its confirmed plot and locks its construction cost. Other waiting orders start their investments when they become active. A queued building can follow its planned district or prerequisite building.

On completion, excess Production can fund the next eligible order. A waiting unit that fails training checks at the front is dropped. Other blocked orders wait for a retry or reorder. An idle city with an empty queue requires a production choice before ending its turn. Continuous processes use direct selection and convert ongoing work without a completion milestone. [Gathering Storm FAQ](https://support.civilization.com/hc/en-us/articles/37663317924883-Civilization-VI-Gathering-Storm-FAQ)

Game Speed scales most finite build costs. Item-specific rates affect only work on selected items, so a military or wonder production bonus leaves other build rates and displayed base city Production alone. Unit training and purchases share research, replacement and resource requirements. When new work arrives for an obsolete active unit, the city checks its deepest researched successor and can carry the work over to that unit. Purchases use a separate Gold or Faith quote and require a legal deployment plot. Trading capacity can block acquisition. Aircraft training and purchases require the city's operational Aerodrome to have a free slot and be clear of fallout and occupying enemy combat units. The city checks this condition when accepting an order, when it reaches the front, and when active training receives new work. In a direct completion with no safe aircraft placement, the simulator finishes the order without creating an aircraft. Other completed unit orders without legal deployment stay selected for retry.

Repeatable district projects generate recurring yields, religious pressure, Power or Loyalty while selected, and award class-specific Great Person points or local Loyalty on completion. The simulator scales project cost and Great Person awards with research progress. One-time Production credits can fund completion. Rate-based extra yields come from ordinary settlement. [City project reference](https://civilization.fandom.com/wiki/List_of_projects_in_Civ6)

## Districts and wonders

Districts require the right research, capacity and plot facts. Adjacency uses current neighboring terrain, resources, features and infrastructure. The city retains a placed district's identity and construction price through progress, suspension and completion. District prices usually scale with research, with a discount for eligible underrepresented families. The discount uses historical completion counts at the implementation's research and city lifecycle checkpoints. Starts in Modern, Atomic and Information use a 1 Production basis for new district sites. Established Reyna or Moksha promotions allow the corresponding district currency purchases.

A wonder occupies a persistent site governed by its own placement requirements. Confirmed completed claims are public, independent of whether the builder or location is visible. The historical claim prevents construction of a second copy after the original is lost. Canals and canal wonders provide navigable connections. Bridge wonders can provide directional crossings.

Pillage disables operational effects. A pillaged district suspends its buildings, and an individual pillaged building can remain installed while its effects are offline. Repairs restore operation through the relevant order. City transfer reconciles infrastructure with the new owner's district and building definitions, preserves supported surviving sites and resets commitments that belonged to the former owner. Defensive districts also have combat and recovery rules. See [siege and capture](tactics.md#siege-and-capture).

## Workers, features and resources

Builders and Military Engineers can perform the charged operations available to their definitions. Construction or removal checks the target's current terrain, ownership and research. Harvesting a bonus resource uses its installed permission and award. Clearing a feature can generate Food or Production, and destructive placement has feature-specific requirements. A Production award can complete the selected item. Clearable features, their yields and rounding follow the simulator's profile. [Gathering Storm terrain improvement concepts](https://www.civilopedia.net/en-US/gathering-storm/concepts/tiles_1/)

Plant Woods retains a distinction between original and planted Woods, which matters for effects such as Appeal and environmental accounting. Repairing improvements restores their permitted effects. Removing an ordinary improvement is a separate operation from harvesting its resource. Roads, railroads, mountain tunnels, forts, airstrips and tourist or marine improvements have their own placement and traversal effects.

Resource deposits have reveal and connection requirements. A revealed deposit with its required operating improvement can provide a connected luxury or strategic income. City coverage and explicit grants can also connect resources through the installed rules. Trade and upkeep derive their balances from current sources. See [negotiated agreements](diplomacy.md#negotiated-agreements).
