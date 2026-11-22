# Game Speed

Select a speed for new games with `--game-speed online|quick|standard|epic|marathon` or the library's `GameConfig.game_speed` field. The presets use these cost and duration percentages. [Official game setup manual](https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) · [Civilization Wiki speed overview](https://civilization.fandom.com/wiki/Speed_(Civ6))

| Game Speed | Percentage of Standard | Turn limit By Game Speed | Ancient Golden Age adjustment | Other Era Score threshold adjustments |
| --- | ---: | ---: | ---: | ---: |
| Online | 50% | 250 | −6 | −2 |
| Quick | 67% | 330 | −3 | −1 |
| Standard (default) | 100% | 500 | 0 | 0 |
| Epic | 150% | 750 | +1 | +1 |
| Marathon | 300% | 1500 | +3 | +3 |

The snapshot stores the resolved percentage in `game.systems.environment.speed_percent`. Standard keeps the historic zero encoding, which resolves to 100%. Valid hand-authored percentages still work. Loading uses the saved value and rejects an explicit `--game-speed` option.

New games default to By Game Speed (`--turns speed`). Custom (`--turns N`) sets a positive limit in turns at any speed. No Turn Limit (`--turns none`) disables Score Victory. Library callers can select these modes with `GameConfig::set_turn_limit_mode` and `setup::TurnLimitMode`, or set a positive `GameConfig.turn_limit` for a Custom limit. [Civilization Wiki advanced setup](https://civilization.fandom.com/wiki/Starting_a_new_game_(Civ6)#Advanced_Setup)

Snapshots store the resolved limit in `game.world.turn_limit` as a positive number of turns or zero for No Turn Limit. Loading uses the saved limit and rejects an explicit `--turns` option. `World::finite_turn_limit()` and policy observations expose the limit as optional.

Technology and civic prices combine the speed and world-era percentages, round down once, and have a minimum of one. This applies to seeded Future-era layouts and repeatable research. Eurekas and Inspirations calculate their credit from that price, and previously invested work and ordinary income keep their original amounts. See [research investment](research-progress.md) for completion, overflow, and scripted grants.

The setting also drives Trade Route minimums, spy clocks, World Congress timing, world era pacing and drought duration, government anarchy, Great Person thresholds, tourism conversion, and supported lump-sum rewards such as harvesting, pillaging, Tribal Villages and Barbarian Outposts. These systems keep their individual rounding and timing rules.

The saved percentage also scales three one-time religion rewards. On Standard, Initiation Rites grants 50 Faith per cleared Barbarian Outpost, God of War grants Faith equal to half the defeated unit’s base melee strength on an eligible kill, and Fez grants 20 Science per point of city population to the suzerain on their first qualifying conversion of that city. Initiation Rites fully heals the clearing unit at every speed. The simulator approximates reward rounding by applying the percentage to the full payout and rounding down to hundredths. [Firaxis October 2020 update](https://store.steampowered.com/news/posts/?appids=289070&enddate=1604937618&feed=steam_community_announcements#:~:text=Game%20Speed%20Scaling) · [Conversion rules](shared-conversion-rules.md)

The Naval Raider promotions Loot and Boarding also scale with Game Speed. Loot adds 50 Gold on Standard after a qualifying coastal raid. The simulator approximates Boarding's Standard reward as Gold equal to the defeated naval unit's base melee strength. It applies the saved percentage to each full reward in hundredths as an approximation of rounding at other speeds. Ordinary infrastructure plunder applies its own research and policy multipliers. An eligible Enkidu recipient shares the same scaled Loot award from an infrastructure raid. [Firaxis October 2020 update](https://store.steampowered.com/news/posts/?appids=289070&enddate=1604937618&feed=steam_community_announcements#:~:text=Game%20Speed%20Scaling) · [Civilopedia Loot](https://www.civilopedia.net/en-US/gathering-storm/unitpromotions/promotion_loot/) · [Civilopedia Boarding](https://www.civilopedia.net/en-US/gathering-storm/unitpromotions/promotion_boarding/)

Government Influence uses the saved speed percentage to scale the threshold for passive Envoy awards in hundredths. The current government sets the base gain and the number of Envoys per award. See [government Influence](governors-citystates.md).

Research Alliance Eureka intervals scale with the saved speed percentage, rounding down to whole rounds with a minimum of one. Every preset uses the same Alliance Point thresholds and per-round gains. See [alliance progression](diplomacy-treaties.md).

Negotiated agreements use the saved speed percentage to scale both ends of the Standard 10–30 round range, rounding down to whole rounds with a minimum of one. Online allows 5–15 rounds, Quick 6–20, Epic 15–45, and Marathon 30–90. Representative legal commands and mission offers use the upper bound. See [negotiated agreements](diplomacy-treaties.md).

The Era Score columns show the simulator's approximation of light Game Speed scaling. Thresholds move by one point per full 25 percentage points below Standard or per full 50 above it, bounded to −2 through +3. In the Ancient Era, the Golden Age target takes three times that reduction on faster speeds, giving 19 on Online and 25 on Standard as reported in public matches. Historic Moments and Dedications award their usual points. [Firaxis June 2019 patch notes](https://support.civilization.com/hc/en-us/articles/37662399287443-Patch-Notes-June-18-2019) · [Online and Standard gameplay report](https://forums.civfanatics.com/threads/victoria-delay-rndy-or-prior-rndy.650982/page-2) · [Era Score thresholds](environment.md)

Game Speed scales the Production cost of units, ordinary buildings, districts, wonders, and fixed-cost projects. Continuous processes, Flood Barriers, and repairs use their own rules. See [city Production](production.md).

Game Speed also scales strategic stockpile capacity and the upfront resource costs of training, purchasing, and upgrading units. See [unit economy](unit-economy.md) for rounding and committed payments.

The simulator scales one-time strategic resource costs of projects by Game Speed, rounding down to whole resources with a minimum of one for a positive base cost. The Lagrange Laser Station pays Aluminum when construction starts. Build Nuclear Device and Build Thermonuclear Device check the Uranium cost when selected and pay when completed. [Space Race](space-race.md) [Air and nuclear operations](air.md) [Firaxis October 2020 update](https://store.steampowered.com/news/posts/?appids=289070&enddate=1604937618&feed=steam_community_announcements#:~:text=Aluminum%20cost%20for%20the%20Lagrange%20Laser%20Station)

Food required for the next city population scales by the saved speed percentage. The Standard formula is evaluated in hundredths, then scaled and rounded down to hundredths. Food consumption, surplus modifiers, banked Food and starvation retain their existing amounts and rules; overflow carries into the next population threshold. See [city economy](city-economy.md).

Ordinary city Gold and Faith purchases of units and buildings scale the existing currency quote by the saved speed percentage, rounding down to hundredths after discounts, World Congress effects, policy modifiers and formation pricing. District purchases unlocked by established Governor Reyna or Moksha scale the currency quote after the Governor and city purchase rates. District placement and history retain their unscaled cost basis. Observation and checked execution use the same terms. Imported district purchase facts without a speed field use Standard pricing.

Religious units, Rock Bands, and Naturalists account for speed in their respective Faith purchase formulas. For Naturalists, Game Speed scales the base price and the increase per previous purchase before applying the government discount and land-unit cost modifier.

Pantheon founding scales 25 Faith by the saved percentage and rounds down to whole Faith, with a minimum of one. [Religion](religion.md)

The next cultural border claim and Gold tile purchase use the same saved cost percentage as an approximation. Game Speed scales the Standard Culture threshold after its initial rounding to hundredths and scales the Standard Gold quote after its price rounding and discount. Both results round down to hundredths. Culture income and the Culture bank keep their original amounts. See [city economy](city-economy.md).

Per-turn yields, unit movement, and calendar progression are outside this speed model.
