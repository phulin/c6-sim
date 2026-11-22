# Ordinary trade

This independent simulator implements deterministic trade rules from public references. It is not native Civ VI parity.

A route retains its original Trader `UnitId`. The unit store owns its position and the route stores its itinerary, direction and elapsed turns. `Trade::Establish` selects an idle Trader in an owned City Center and a discovered destination. The legacy establishment command delegates to the same transition. Routes cannot duplicate the same ordered city pair and require capacity and civilization/Congress eligibility. Capacity loss leaves existing routes running. [Ordinary capacity](ordinary-trade-capacity.md) follows completed Foreign Trade and operational Market/Lighthouse capabilities, with one ordinary contribution per city. Trader acquisition counts all owned trade-capable units while route starts count active routes.

Traders deploy at the City Center and share tiles with other units. **Transfer to Another City** (`ChangeOrigin`) moves an idle Trader to another owned City Center and consumes its movement. This also recovers idle Traders left outside an owned City Center by city loss or older placement behavior. Idle Traders can be disbanded. The simulator restricts Trader travel to trade orders and automatic route progress. [Gathering Storm Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/concepts/trade_1/)

Automatic travel advances one itinerary tile each owner turn, creates or upgrades land roads, and returns to the origin. It never chooses a new destination. The Standard-speed minimum is 21 turns in Ancient/Classical, 31 in Medieval/Renaissance, 41 in Industrial/Modern/Atomic, and 51 in Information/Future. The current world era can extend a running route. Configured game speed scales the minimum before rounding to complete journeys; travel remains one tile each turn. Completion waits for the next arrival home; only successful completion creates origin and destination posts. Rome and Mongolia receive their documented special posts through civilization hooks. Posts reset subsequent route range and contribute gold. Kublai Khan's first foreign civilization post callback is shared by ordinary completion and civilization-specific creation.

Paths use discovered terrain with a deterministic weighted search. Land and sea legs have 15 and 30 tile ranges, with Portugal's 45-tile sea range. Celestial Navigation or Shipbuilding enables Trader embarkation; Cartography enables ocean travel. Domain changes use cities, Harbors or Canals. Trading posts refuel range. Terrain, existing roads, sea travel, railroads and tunnels affect route selection and international transport gold. The exact game path tie-breaking and gold-maximizing algorithm are not reproduced: the simulator uses explicit positive travel costs and stable plot ordering. A newly impassable next segment, including a pillaged tunnel or lost port, interrupts the route and returns control of its Trader. Hostile transit territory remains traversable and vulnerable to plunder; war with an endpoint cancels the route and recalls the original unit.

Yields are recomputed from the destination's current unpillaged districts, rather than cached at creation. The City Center contributes domestic food/production or international gold. Campus/Holy Site/Theater Square, production districts, entertainment districts, Government Plaza and Diplomatic Quarter add their public domestic/international contributions. Unique districts use their replacement families. Route terrain multiplies base international district gold, capped at +100%; posts and civilization, great-person, alliance, city-state, dedication, Congress, governor, wonder and typed policy effects then contribute. Incoming alliance, reciprocal policy and foreign transit city gold have a single shared query hook. Religion owns route pressure and belief effects; trade does not duplicate them.

Plunder targets the Trader's current visible position, requires war and an unembarked land or naval military unit, consumes remaining movement, destroys that Trader, removes its route and awards Gold. Naval Raiders and civilization-specific coastal raiders may reach adjacent land travellers. A friendly Mandekalu Cavalry protects a Trader within four tiles on a land leg, and a friendly Bireme provides the same protection on a sea leg. Checked orders use the retained route leg, including on bridges and Canals. The policy menu shows reachable plunder targets conditionally, since the opposing Trader may have protection the actor has not discovered. Reform the Coinage protects routes, and Mogadishu protects Traders on water. [Trade Route](https://civilization.fandom.com/wiki/Trade_Route_(Civ6)) · [Mandekalu Cavalry](https://www.civilopedia.net/en-US/gathering-storm/units/unit_mali_mandekalu_cavalry/) · [Bireme](https://www.civilopedia.net/en-US/gathering-storm/units/unit_phoenicia_bireme/)

The simulator uses a base reward of 100 Gold at each Game Speed. The public trade descriptions confirm a Gold reward and document modifiers, while the base amount and any Game Speed scaling remain unverified. Retired Great Admirals' sea-plunder bonuses apply to route plunder on water. Total War and Letters of Marque increase trade plunder, and Elizabeth I earns extra Gold when her naval units plunder a route. [Elizabeth I](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_elizabeth/) · [Total War](https://civilization.fandom.com/wiki/Total_War_(Civ6)) · [Letters of Marque](https://civilization.fandom.com/wiki/Letters_of_Marque_(Civ6))

Hunza uses actual itinerary distance and Bandar Brunei counts foreign trading posts actually visited. Cancellation, capture and city removal preserve a surviving Trader and return it to a surviving owned city. There is no automatic route renewal or hidden major-player policy.

`trade::visible_routes` reveals full route information only to its owner. A foreign viewer gets only a visible travelling unit and its current plot; hidden endpoints and paths are omitted. Validation checks stable unique Trader references, adjacent paths, direction/progress, trading-post references and canonical unit positions. `trade::preview` exposes legal destination paths, duration and yields without mutation. Path and yield queries consume no RNG. JSON snapshots retain travel and trading-post state; these are simulator snapshots, not game saves.

Public references consulted 2026-11-10: [Civilopedia introduction](https://www.civilopedia.net/en-US/gathering-storm/concepts/trade_1/), [range](https://www.civilopedia.net/en-US/gathering-storm/concepts/trade_3/), [posts](https://www.civilopedia.net/en-US/gathering-storm/concepts/trade_4/), and [Civilization Wiki trade routes](https://civilization.fandom.com/wiki/Trade_Route_(Civ6)). Those sources establish the relationships and values; tests check simulator behavior and consistency.

The actor's trade observation carries a bounded current selection menu for owned idle Traders. It uses remembered destination IDs and owned cities. The same admission rules check origin transfers and establishment for the menu and command execution, including live endpoint existence and control, diplomacy, Congress, civilization restrictions, route capacity and reachability. Direct establishment checks actor-owned or remembered endpoint identity before consulting live city state, so guessed unknown existing and nonexistent IDs receive the same rejection. The menu exposes order permissions while withholding hidden city records, itineraries and yields. Remembered cities remain in fog knowledge after an unseen removal and disappear from the selection menu. Missing imported permission context omits selectable trade orders. [Gathering Storm Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/concepts/trade_1/)


[Leader endpoint contributions](bilateral-trade.md) calculate Cleopatra, Poundmaker
and Wilhelmina recipient benefits independently of sender multipliers. Established
route owners see actual income aggregates. Unchosen-route previews mark
`yields_complete = false` when relevant foreign Camp/Pasture facts were omitted.
This flag concerns those traits; it does not certify every older preview rule.


New route plans retain per-tile `RouteDomain::{Land,Sea}` alongside the path.
[Canal/Panama](canals.md) tiles permit both domains. A maritime leg uses selected
ports without a free range reset inside the channel; a land leg crosses the
banks normally. Progression, boat state, plunder and transport income use the
retained itinerary. Losing maritime access interrupts that route through the
existing recall lifecycle; land crossings do not depend on a working channel.


[Golden Gate](golden-gate.md) also offers both itinerary domains: a Land leg
follows the retained deck axis and a Sea leg passes below it. The deck is not an
extra embarkation port or free maritime range reset.
