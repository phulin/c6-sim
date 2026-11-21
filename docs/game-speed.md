# Game Speed

Select a speed for new games with `--game-speed online|quick|standard|epic|marathon` or the library's `GameConfig.game_speed` field. The presets use these cost and duration percentages. [Official game setup manual](https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) · [Civilization Wiki speed overview](https://civilization.fandom.com/wiki/Speed_(Civ6))

| Game Speed | Percentage of Standard | Turn limit By Game Speed |
| --- | ---: | ---: |
| Online | 50% | 250 |
| Quick | 67% | 330 |
| Standard (default) | 100% | 500 |
| Epic | 150% | 750 |
| Marathon | 300% | 1500 |

The snapshot stores the resolved percentage in `game.systems.environment.speed_percent`. Standard keeps the historic zero encoding, which resolves to 100%. Valid hand-authored percentages still work. Loading uses the saved value and rejects an explicit `--game-speed` option.

New games default to By Game Speed (`--turns speed`). Custom (`--turns N`) sets a positive limit in turns at any speed. No Turn Limit (`--turns none`) disables Score Victory. Library callers can select these modes with `GameConfig::set_turn_limit_mode` and `setup::TurnLimitMode`, or set a positive `GameConfig.turn_limit` for a Custom limit. [Civilization Wiki advanced setup](https://civilization.fandom.com/wiki/Starting_a_new_game_(Civ6)#Advanced_Setup)

Snapshots store the resolved limit in `game.world.turn_limit` as a positive number of turns or zero for No Turn Limit. Loading uses the saved limit and rejects an explicit `--turns` option. `World::finite_turn_limit()` and policy observations expose the limit as optional.

Technology and civic prices combine the speed and world-era percentages, round down once, and have a minimum of one. This applies to seeded Future-era layouts and repeatable research. Eurekas and Inspirations calculate their credit from that price, and previously invested work and ordinary income keep their original amounts. See [research investment](research-progress.md) for completion, overflow, and scripted grants.

The setting also drives Trade Route minimums, spy clocks, World Congress timing, world era pacing and drought duration, government anarchy, Great Person thresholds, tourism conversion, and supported lump-sum rewards such as harvesting, pillaging, Tribal Villages and Barbarian Outposts. These systems keep their individual rounding and timing rules.

Game Speed scales the Production cost of units, ordinary buildings, districts, wonders, and fixed-cost projects. Continuous processes, Flood Barriers, and repairs use their own rules. Banked Production, project rewards, and strategic payments keep their original amounts. See [city Production](production.md).

Food required for the next city population scales by the saved speed percentage. The Standard formula is evaluated in hundredths, then scaled and rounded down to hundredths. Food consumption, surplus modifiers, banked Food and starvation retain their existing amounts and rules; overflow carries into the next population threshold. See [city economy](city-economy.md).

Ordinary city Gold and Faith purchases of units and buildings scale the existing currency quote by the saved speed percentage, rounding down to hundredths after discounts, World Congress effects, policy modifiers and formation pricing. District purchases unlocked by established Governor Reyna or Moksha scale the currency quote after the Governor and city purchase rates. District placement and history retain their unscaled cost basis. Observation and checked execution use the same terms. Imported district purchase facts without a speed field use Standard pricing.

Religious units, Rock Bands, and Naturalists account for speed in their respective Faith purchase formulas. For Naturalists, Game Speed scales the base price and the increase per previous purchase before applying the government discount and land-unit cost modifier. Tile purchases use their existing Gold pricing.

Border growth, per-turn yields, unit movement, and calendar progression are outside this speed model.
