# Geography

This module implements the 34 ordinary natural wonders available with Gathering Storm and the New Frontier Pass, continent identities, player discoveries, derived appeal, and elevation/vegetation line of sight. It is an independent simulation based on public descriptions. It does not reconstruct native map scripts, native LOS internals, or binary saves. Kakadu, Pinnacles and Vinland belong to scenarios and are excluded from this ordinary-game catalog.

`Game.systems.geography` stores stable `ContinentId` and `WonderId` identities, per-plot continent membership, multi-hex wonder instances, first discoverers, per-player knowledge, semantic discovery events, permanent unit gifts and Lysefjord visits. `natural_wonder_defs()` returns immutable typed definitions. Natural wonders are distinct from constructed `Plot.wonder` objects. Passable wonder tiles can be worked but cannot be improved or settled. A footprint has a specific rotation of its declared shape; invalid, occupied, overlapping and wrong-habitat placements reject before mutation.

The map script uses connected land components and splits large landmasses into two seeded Voronoi regions. This approximates map geography; continent identities and same/different-continent queries are authoritative gameplay state. A smaller island receives its own identity. Placement uses only the map RNG, performs a bounded deterministic search for legal footprints, and can place fewer wonders when the selected habitats have no legal positions. The general land/desert/tundra/coastal/ocean/lake habitat restrictions are implemented; the official map generator's detailed latitude, surrounding-terrain, cliff-edge and exclusion-distance rules are not reproduced. Setup reserves every land starting center and its first ring from generated wonder footprints, including the original land fallback for ocean-start civilizations. This keeps lake wonders from turning nearby starting land into Coast. The reservations are transient setup inputs; explicit `place_wonder` calls keep their ordinary placement rules. No arbitrary tile or unit is destroyed to force placement.

## Map generation profiles

Select a new-game profile with `--map-profile` or the `map_profile` field on `GameConfig`. The settings use familiar map names with independent, seeded approximations. [Civilization VI manual, page 15](https://cdn.akamai.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf#page=15)

| Profile | Land generation |
|---|---|
| `continents` | The original simulator generator and default. It smooths a seeded land mask. |
| `continents-and-islands` | Continents and Islands grows two to four large landmasses in horizontally shifted sectors, with the count based on board width. The mainlands alternate between north and south, with smaller seeded islands off their opposite shores. Water gaps separate both the mainlands and the offshore islands. [September 2019 update notes](https://support.civilization.com/hc/en-us/articles/39409989034643-Patch-Notes-September-2019-Update) |
| `pangaea` | One main landmass grows outward along hex edges from a seeded core. The top and bottom rows remain water. |
| `island-plates` | Seeded chains grow separate islands of varying sizes. Each chain can shift horizontally around the wrapping map, and at least one water tile separates adjoining islands. |
| `fractal` | Layers of seeded height variation at different scales create broad landmasses and irregular shores. The dominant scale varies by seed, so some maps have a large connected mainland while others have several smaller landmasses. [Civilization VI manual, page 15](https://cdn.akamai.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf#page=15) |
| `splintered-fractal` | The same layers emphasize winding ridges, with broad and fine variation breaking them into thinner continents and islands. Both Fractal profiles blend heights across the horizontal wrap seam. [September 2019 update notes](https://support.civilization.com/hc/en-us/articles/39409989034643-Patch-Notes-September-2019-Update) |
| `terra` | Two seeded landmasses grow in unequal sectors, with water channels on both sides. Major civilizations share the largest connected landmass, leaving the smaller one open for overseas settlement. [September 2019 update notes](https://support.civilization.com/hc/en-us/articles/39409989034643-Patch-Notes-September-2019-Update) |
| `inland-sea` | One large central sea is enclosed by land, with hard edges on all four sides. The simulator uses a seeded, roughly elliptical basin with variable shorelines. [Civilization Wiki, Map](https://civilization.fandom.com/wiki/Map_(Civ6)) |
| `lakes` | All water lies in dispersed freshwater lakes and larger inland seas within a predominantly contiguous landmass. The simulator grows separate seeded basins, wraps east–west, and keeps the northern and southern edges dry. [September 2019 update notes](https://support.civilization.com/hc/en-us/articles/39409989034643-Patch-Notes-September-2019-Update) · [Civilization Wiki, Map](https://civilization.fandom.com/wiki/Map_(Civ6)) |
| `seven-seas` | Several irregular saltwater basins lie inland within a mostly connected landmass. The map wraps east–west and keeps the northern and southern edges dry. [September 2019 update notes](https://support.civilization.com/hc/en-us/articles/39409989034643-Patch-Notes-September-2019-Update) · [Gameplay map examples](https://comradekaine.com/civilization6/settings/map-types/) |
| `small-continents` | Several medium-sized continents grow in staggered regions with open ocean between them and smaller islands off their shores. The map wraps east–west. Narrow custom boards may have room only for the main landmasses. [September 2019 update notes](https://support.civilization.com/hc/en-us/articles/39409989034643-Patch-Notes-September-2019-Update) · [Gameplay map examples](https://comradekaine.com/civilization6/settings/map-types/) |
| `primordial` | Seeded height fields build irregular continents, and smaller peaks can rise to form islands off their shores. The size and number of landmasses vary by seed, and the map wraps east–west. Setup places more Coastal Lowlands and volcanoes on eligible tiles. [September 2019 update notes](https://support.civilization.com/hc/en-us/articles/39409989034643-Patch-Notes-September-2019-Update) |
| `tilted-axis` | Seeded continents and smaller islands surround a central polar sea, with Ice over the center and scattered colder waters. The board has hard edges on all four sides. [September 2019 update notes](https://support.civilization.com/hc/en-us/articles/39409989034643-Patch-Notes-September-2019-Update) · [Gameplay map examples](https://discourse.playyourdamnturn.com/t/civ-6-map-generation-examples/3695) |

All profiles share latitude-based terrain, resources, starting-area generation, cliffs, wonders and NPC placement. Every profile besides the default Continents requires all-land first rings so the starting-area terrain patch preserves coastlines. If a map and seed cannot fit the requested starts four hexes apart, setup returns an error. The map profile selects the generator, width and height set the board dimensions, and `--map-size` selects the rules category. Snapshots store the generated board, its wrapping setting and RNG states for resuming play.

On Terra, City-States use the simulator's ordinary worldwide placement and can start overseas. Kupe starts at sea when his roster can deploy on eligible Ocean tiles with a sailing route to the largest landmass. His fallback land start is on that landmass. Setup returns an error if it cannot find enough separated major starts there. [Kupe's Voyage](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_kupe/)

On Inland Sea, water along the basin shore is Coast and the deeper interior is Ocean. Setup reserves the outermost tiles during natural wonder placement to preserve the dry perimeter. Natural lake wonders can form separate bodies of water farther inland.

On Lakes, all basin tiles use Coast, so early naval units can navigate the interiors. Connected water bodies of up to nine tiles supply freshwater. Larger inland seas use Coast housing rules. The profile uses the ordinary cliff, resource, reef and coastal lowland rules for these shores and waters. Setup reserves the two dry map edges during natural wonder placement. [Civilization Wiki, Lake](https://civilization.fandom.com/wiki/Lake_(Civ6))

On Seven Seas, the main basins exceed the freshwater lake limit. Their shores use Coast and their deeper interiors use Ocean. Sea Level changes how far the basins spread. On Small Continents, Sea Level changes the extent of both the mainland shores and the smaller offshore islands.

### Polar sea ice

Continents, Continents and Islands, Pangaea, Island Plates, Fractal, Splintered Fractal, Terra, Small Continents and Primordial can generate Ice on Coast and Ocean near the northern and southern edges. The simulator approximates the ice bands using latitude from the equator (0) to either edge (100). Cold, Standard and Hot consider rows poleward of 77, 88 and 95 respectively. The Map Random Seed controls placement, with a higher chance closer to each edge. Inland Sea, Lakes and Seven Seas use their enclosed basin geography without this pass. [Civilization Wiki, Ice](https://civilization.fandom.com/wiki/Ice_(Civ6)) · [Civilization Wiki, Map](https://civilization.fandom.com/wiki/Map_(Civ6))

Placement runs after resources, natural wonders and ordinary starting units. It preserves those placements, leaves freshwater lakes open and consumes no additional RNG draws. Kupe's ocean start is chosen afterward, when open Ocean with a route to land is available. Each new Ice tile leaves a nearby route around it for ships that could already pass through, including ships limited to Coast. Existing cliff-free landing access is also preserved. The amount of Ice varies with the available water, and it can thaw as the climate changes. [Sea ice and climate](environment.md)

On Tilted Axis, latitude starts at the cold center, warms through an equatorial ring, and cools again in the far corners. Land and coastal features use the same radial projection. Temperature shifts Snow, Tundra and scattered Ice, while the center of the polar sea starts frozen at every temperature. The central Ice remains water and follows the ordinary climate thaw rules. [Sea ice and climate](environment.md)

## Random seeds

Game Random Seed (`--seed` or `GameConfig.seed`) initializes the gameplay and policy streams. By default it also determines the generated map. Set Map Random Seed (`--map-seed` or `GameConfig.map_seed`) to reproduce the generated map and starting locations across different Game Random Seeds with the same ruleset, roster and setup options. This includes coastal lowlands, volcano locations and the `random` choices for World Age, Temperature, Rainfall, Sea Level and Resources. Both seeds accept unsigned 64-bit integers. [Civilization VI March 2021 update notes](https://store.steampowered.com/news/posts/?appids=289070&enddate=1637776854&feed=steam_community_announcements)

With `--games`, the Game Random Seed advances by one per game. An explicitly supplied Map Random Seed stays fixed across the batch. Snapshots record the explicit value as `game.map_seed`. `--load` resumes from the saved board and live RNG states, so `--map-seed` applies only to new games.

## Sea Level

Use `--sea-level low|standard|high|random` or the `sea_level` field on `GameConfig` to set how much land the map starts with. Low adds land and High adds water. Standard is the default and preserves the existing seed-to-map and RNG sequence. Random makes a uniform choice among Low, Standard and High from the map seed. [Civilization VI manual, Advanced Settings](https://cdn.akamai.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf#page=16) · [Civilization Wiki, Advanced Setup](https://civilization.fandom.com/wiki/Starting_a_new_game_(Civ6)#Advanced_Setup)

On Continents, Low, Standard and High start with land sampling chances of 61%, 57% and 53% before smoothing. Continents and Islands, Pangaea, Island Plates and Terra add or subtract 10 percentage points from their Standard land-growth targets, within their existing cores and water boundaries. Fractal and Splintered Fractal start with 54% and 55% land at Standard, respectively, and Primordial uses a seeded 51–59% target. Tilted Axis uses a seeded 47–53% target and reserves the central polar sea at every Sea Level. In these height-based profiles, Low and High move the waterline on the same landscape to add or subtract 10 percentage points of land. These are generator settings, so final land coverage can also reflect smoothing, start balancing and wonders. Runtime climate and sea-level rise continue to use their emissions-driven rules.

Inland Sea uses Standard Sea Level. Low, High and Random return a setup error for this profile. [Civilization Wiki, Advanced Setup](https://civilization.fandom.com/wiki/Starting_a_new_game_(Civ6)#Advanced_Setup)

Lakes supports all four settings. Low shrinks the seeded basins and High enlarges them. Each basin keeps its center and remains separated from the others by land. Natural lake wonders can add separate water bodies after generation. [Civilization Wiki, Advanced Setup](https://civilization.fandom.com/wiki/Starting_a_new_game_(Civ6)#Advanced_Setup)

## World Age, Temperature and Rainfall

All three new-game settings default to Standard and work with each map profile. The public Advanced Setup descriptions supply the labels and general effects. The generation probabilities below are simulator approximations. [Civilization Wiki, Advanced Setup](https://civilization.fandom.com/wiki/Starting_a_new_game_(Civ6)#Advanced_Setup)

| Setting | Values and effects |
|---|---|
| `--world-age` / `world_age` | New uses 34% hill and 10% mountain chances. Standard uses 23% and 6%. Old uses 14% and 3%. Mountain placement takes precedence over hills. |
| `--temperature` / `temperature` | Cold expands the polar terrain bands and uses an 8% Desert chance outside those bands. Standard uses 18%. Hot shrinks the polar bands and uses 30%. The Tundra and Snow boundaries on the 0–100 latitude scale are 56 and 77 for Cold, 68 and 88 for Standard, and 80 and 95 for Hot. |
| `--rainfall` / `rainfall` | Arid uses a 9% Woods or Rainforest chance on eligible tiles, Standard uses 22%, and Wet uses 40%. Wet also gives flat Grassland a separate 10% Marsh chance. |

For any setting, `random` makes a uniform choice among its three named profiles. The choice depends on the seed and map profile. Land terrain and features are assigned after the land mask and before resources and start balancing. The selected Temperature also determines the ordinary polar Ice bands during final placement. Downstream placement can respond to changed terrain or features.

## Resources

Use `--resources sparse|standard|abundant|random` or the `resources` field on `GameConfig` to set the density of ordinary bonus, luxury and strategic map deposits. Standard is the default and preserves the existing seeded map and RNG sequence. Random makes a uniform choice among Sparse, Standard and Abundant from the map RNG. [Civilization VI manual, Advanced Settings](https://cdn.akamai.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf#page=16) · [Civilization Wiki, Advanced Setup](https://civilization.fandom.com/wiki/Starting_a_new_game_(Civ6)#Advanced_Setup)

Sparse, Standard and Abundant use approximate placement chances of 10%, 19% and 28% per non-mountain plot with at least one eligible resource. Each placement chooses uniformly among map resources eligible for the plot's terrain, features and hills. During ordinary deposit generation, Sparse keeps a subset of Standard deposits and Abundant adds to them for the same seed and terrain settings. The Start Position setting can add bonus deposits directly around major civilization starts. Natural wonders and NPC sites can respond to ordinary deposit locations. Continent-specific luxury pools and guaranteed strategic deposits near starts are outside this generator's scope. Granted resources such as Cinnamon, Cloves and Toys follow their usual sources. [Civilization Wiki, Resource spawning](https://civilization.fandom.com/wiki/Resource_(Civ6)#Resource_spawning)

## Start Position

Use `--start-position standard|balanced|legendary` or the `start_position` field on `GameConfig`. Standard is the default and preserves the existing seeded map. The public settings describe variable starts, roughly equalized starts and strong starts. [Civilization VI manual, Advanced Settings](https://downloads.2kgames.com/civilization/vi/manuals/eu/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf#page=16) · [Civilization Wiki, Advanced Setup](https://civilization.fandom.com/wiki/Starting_a_new_game_(Civ6)#Advanced_Setup)

All three settings use the same starting plots, at least four hexes apart, and the same freshwater Grassland patch. Balanced targets two neighboring plots yielding at least 1 Production and one yielding at least 3 Food. Legendary first applies Balanced, then targets four such Production plots and two such Food plots. These floors are simulator approximations. Setup raises hills where existing deposits remain eligible, and adds eligible Food bonus resources to vacant plots. Deposits with a reveal technology do not count toward these targets.

Balanced adds deposits up to a first-ring total of one on Sparse, two on Standard and three on Abundant. Legendary allows one more. Random Resources uses its resolved density. Existing deposits are kept even if they already exceed the limit. Terrain or resource eligibility can leave a ring below its targets. The changes apply to major civilizations' land starts, including the land fallback for ocean starters. City-state starts, coastlines and cliff edges follow the usual generation, as do civilization placement and later-era rosters. This setting adds no civilization-specific start biases.

## City-State Picker

Use `--city-state-picker geneva,valletta,zanzibar` or set `GameConfig.city_state_pool` to a list of keys from `diplomacy::CITY_STATE_ROSTER`. Setup draws eligible identities without replacement, so a larger pool can yield different rosters across Map Random Seeds. Input order has no effect. [Civilization VI December 2020 update notes](https://support.civilization.com/hc/en-us/articles/37661096258323-Patch-Notes-December-17-2020)

With a picker, the simulator treats `--city-states` (default 3) or `GameConfig.city_states` as a maximum. An undersized pool supplies every available identity, and `--city-state-picker none` or an empty list creates zero city-states. Unknown and repeated keys are setup errors. The picker uses a map-derived random stream for identities. City-states follow ordinary start placement, and their identities determine their names, categories and existing suzerain abilities. Omitting the picker preserves the previous catalog order. Snapshots retain each placed identity, so both city-state flags apply only to new games.

## Natural Wonder Picker

Use `--natural-wonder-picker matterhorn,uluru,ha_long_bay` or set `GameConfig.natural_wonder_pool` to a list of keys from `geography::natural_wonder_defs()`. These keys select Matterhorn, Uluru and Hạ Long Bay. The selected identities enter the eligible placement pool for a new game. [Natural wonder catalog](../src/geography/catalog.rs) · [Civilization VI August 2020 update notes](https://support.civilization.com/hc/en-us/articles/37661296703507-Patch-Notes-August-27-2020)

Omitting the picker uses the full catalog and preserves the existing seed sequence. The simulator treats `--natural-wonder-picker none` or an empty list as an explicit request for zero generated natural wonders. Unknown and repeated keys are setup errors. Placement uses the Map Random Seed independently of the order of the keys. The existing map-area target still applies, and the generator may place fewer wonders when the pool is small or habitats and spacing limit placement. Snapshots retain the placed wonders, and the picker applies only to new games.

## Natural wonders

All tile yields use hundredths internally. Adjacent grants stack for each adjacent tile of the instance. Torres del Paine doubles the underlying terrain/hill contribution once, excluding feature/resource/improvement contributions. The atomic-era Eye of the Sahara upgrade is checked against the world era.

| Wonder | Tiles | Worked yields or adjacent effect |
|---|---:|---|
| Bermuda Triangle | 3 | Adjacent +5 science; entry teleports to distant ocean, naval unit permanently +1 movement |
| Chocolate Hills | 4 | +1 food, +2 production, +1 science |
| Cliffs of Dover | 2 | +2 food, +3 gold, +3 culture; adjacent +4 appeal |
| Crater Lake | 1 | +1 science, +5 faith; freshwater |
| Dead Sea | 2 | +2 faith, +2 culture; adjacent healing fully restores HP; saltwater |
| Delicate Arch | 1 | Adjacent +1 gold, +2 faith |
| Eye of the Sahara | 3 | +2 production, +1 science; Atomic adds +1 production, +3 science |
| Eyjafjallajökull | 2 | Adjacent +1 food, +1 culture; volcanic profile |
| Fountain of Youth | 1 | +4 science, +4 faith; freshwater; entering land combat units permanently +10 healing |
| Galápagos Islands | 2 | Adjacent +2 science |
| Giant's Causeway | 2 | Adjacent +1 culture; land combat units permanently +5 strength |
| Gobustan | 3 | +1 production, +3 culture |
| Great Barrier Reef | 2 | +3 food, +2 science; major Campus adjacency |
| Hạ Long Bay | 2 | +1 food, +1 production, +2 culture; +10 defense |
| Ik-Kil | 1 | +50% production for districts/wonders built adjacent; freshwater |
| Lake Retba | 2 | +1 production, +2 gold, +2 culture; saltwater |
| Lysefjord | 3 | Adjacent +1 production; naval combat units become eligible for their next external promotion |
| Mato Tipila | 1 | Adjacent +1 production, +1 faith |
| Matterhorn | 1 | Adjacent +1 culture; land combat units permanently ignore hills and +3 strength in hills |
| Mount Everest | 3 | Adjacent +1 faith; religious units permanently ignore hills |
| Mount Kilimanjaro | 1 | Adjacent +2 food; volcanic profile |
| Mount Roraima | 4 | Adjacent +1 science, +1 faith |
| Mount Vesuvius | 1 | Adjacent +1 production; volcanic profile |
| Païtiti | 3 | Adjacent +3 gold, +2 culture; +4 gold on international routes from a city owning a tile |
| Pamukkale | 2 | Freshwater, permanent city entitlement upon ownership; owning city +1 amenity (+1 with adjacent Entertainment Complex); major Campus/Theater/Commercial adjacency, extra standard Holy Site adjacency (+3 total) |
| Pantanal | 4 | +2 food, +2 culture |
| Piopiotahi | 3 | Adjacent +1 gold, +1 culture |
| Sahara el Beyda | 4 | +4 gold, +1 science, +1 culture |
| Torres del Paine | 2 | Doubles adjacent terrain yields |
| Tsingy de Bemaraha | 1 | Adjacent +1 science, +1 culture |
| Ubsunur Hollow | 4 | +1 food, +1 production, +2 faith |
| Uluru | 1 | Adjacent +2 culture, +2 faith and +4 appeal |
| Yosemite | 2 | Adjacent +1 gold, +1 science |
| Zhangye Danxia | 3 | Owning any tile grants +2 General and +2 Merchant points per turn |

Natural-wonder adjacency supplies Holy Sites +2 faith per adjacent wonder tile, with Pamukkale adding its extra standard +1 for +3 total. Every wonder supplies adjacent appeal +2, except Dover/Uluru +4. Permanent unit abilities are typed metadata, not selected promotions. Lysefjord grants enough XP for the next promotion under this simulator's XP system, without choosing the promotion; upgrades permit another visit. Bermuda's destination is sampled from the furthest quarter of currently unoccupied ocean tiles, consuming the gameplay RNG once per entry. That destination distribution and naval upgrade/formation interactions are independent simulator choices. Each definition exposes its Civilopedia `source_url()` for the full catalog. Volcano profiles translate the public qualitative differences into explicit independent fertility/damage weights; the environment system performs eruptions.

## Discoveries and knowledge

Visibility refresh records each continent and whole wonder instance once per player. Seeing multiple wonder tiles does not repeat discovery rewards. The first discoverer gains 3 era score and later discoverers 1; a recon unit with sight of the newly discovered wonder gains 10 XP. The typed research history records NaturalWonderDiscovered and foreign ContinentDiscovered, enabling Astrology and Foreign Trade. Ocean starts record their first seen continent before recognizing a second. Actual Aerodrome/Airstrip construction events on another continent persist a Rapid Deployment construction record; captured infrastructure alone does not qualify. The player's home continent comes from their capital or first starting unit. Discovery does not consume RNG. A geography observation contains only discovered plot identities, known wonder tiles, own gifts and own events. Undiscovered footprint coordinates and other players' knowledge remain hidden. Kandy's discovery callback uses the diplomacy/culture relic mechanism and available relic slots.

## Exploration Historic Moments

Met New Civilization earns 1 Era Score for each newly confirmed sight contact with a living major civilization, using the same directional contact rules as diplomacy. On a new major contact, Met All Civilizations checks that every living rival major is now known and gives 3 Era Score, or 5 for the world first. A solo civilization cannot earn the latter moment. The simulator allows these moments in any era. [Rise and Fall Historic Moments guide](https://www.avclub.com/civilization-vi-rise-and-fall-guidehistoric-eras-a) · [Civilopedia, Met All Civilizations](https://www.civilopedia.net/en-US/gathering-storm/moments/moment_player_met_all_majors/) · [Civilopedia, World's First to Meet All Civilizations](https://www.civilopedia.net/en-US/rise-and-fall/moments/moment_player_met_all_majors_first_in_world/)

World Circumnavigated earns 3 Era Score, or 5 for the world first, when exploration expands remembered map coverage to at least one tile in every map column. Both wrapping and hard-edge maps use the board's horizontal offset coordinates for this rule. The simulator settles the moment when sight, including shared and passage sight, or an attempted movement reveals a previously unknown column. After Launch Earth Satellite charts the entire board, the simulator closes eligibility for this moment. Each civilization can earn it once. [Civilopedia, World Circumnavigated](https://www.civilopedia.net/en-US/gathering-storm/moments/moment_world_circumnavigated/) · [Civilopedia, World's First Circumnavigation](https://www.civilopedia.net/en-US/gathering-storm/moments/moment_world_circumnavigated_first_in_world/) · [Satellite launch gameplay report](https://www.reddit.com/r/civ/comments/q0vbfv/)

## Appeal and sight

Mountains have fixed base appeal 4 and natural-wonder tiles 5; empire/city/engineer modifiers still apply. Appeal elsewhere is derived from adjacent woods/oasis/mountains, rainforest/marsh/floodplains, mines/quarries/oil/airstrips, parks and unique improvements, districts, constructed/natural wonders, rivers/coasts, Conservation, Reyna, Brazil rainforest reversal, Ptolemaic Cleopatra floodplains and Teddy's park city bonus. Eiffel Tower and Golden Gate Bridge use their empire/city scopes. `Plot.appeal` remains an explicit local modifier for fixtures; callers should not write the derived total into it. Removing/pillaging improvements changes the next query immediately.

LOS evaluates two tie-breaking straight hex rays using the board's wrapping setting, with hills raising the observer and woods/rainforest/mountains obstructing intervening rays. Adjacent obstacles themselves remain visible. Sentry can ignore vegetation. This deterministic elevation interpolation is a declared geometric approximation, not a claim about hidden native thresholds. Unit/city ranges and hidden-unit policies belong to visibility integration. Queries consume no RNG and return no hidden resources.

## Public references

The [Civilopedia feature index](https://www.civilopedia.net/en-US/gathering-storm/features/intro/) identifies all 34 ordinary wonders and links each description. Representative descriptions directly consulted include [Gobustan](https://www.civilopedia.net/en-US/gathering-storm/features/feature_gobustan/), [Dover](https://www.civilopedia.net/en-US/gathering-storm/features/feature_cliffs_dover/), [Eye](https://www.civilopedia.net/en-US/gathering-storm/features/feature_eye_of_the_sahara/), [Bermuda](https://www.civilopedia.net/en-US/gathering-storm/features/feature_bermuda_triangle/), [Pamukkale](https://www.civilopedia.net/en-US/gathering-storm/features/feature_pamukkale/), [Matterhorn](https://www.civilopedia.net/en-US/gathering-storm/features/feature_matterhorn/), [Everest](https://www.civilopedia.net/en-US/gathering-storm/features/feature_everest/), [Fountain](https://www.civilopedia.net/en-US/gathering-storm/features/feature_fountain_of_youth/), [Causeway](https://www.civilopedia.net/en-US/gathering-storm/features/feature_giants_causeway/), [Dead Sea](https://www.civilopedia.net/en-US/gathering-storm/features/feature_dead_sea/), [Sahara](https://www.civilopedia.net/en-US/gathering-storm/features/feature_whitedesert/), [Ubsunur](https://www.civilopedia.net/en-US/gathering-storm/features/feature_ubsunur_hollow/), [Delicate Arch](https://www.civilopedia.net/en-US/gathering-storm/features/feature_delicate_arch/), [Retba](https://www.civilopedia.net/en-US/gathering-storm/features/feature_lake_retba/), [Chocolate Hills](https://www.civilopedia.net/en-US/gathering-storm/features/feature_chocolatehills/), [Eyjafjallajökull](https://www.civilopedia.net/en-US/gathering-storm/features/feature_eyjafjallajokull/), [Galápagos](https://www.civilopedia.net/en-US/gathering-storm/features/feature_galapagos/) and [Barrier Reef](https://www.civilopedia.net/en-US/gathering-storm/features/feature_barrier_reef/). The [Gathering Storm manual](https://cdn.2kgames.com/manuals/civilization-vi/gathering_storm/2KGMKT_CIV6_Gathering_Storm_PC_Online_Manual_V7_US.pdf) describes the seven expansion wonders. [Lysefjord](https://civilization.fandom.com/wiki/Lysefjord_(Civ6)) documents the per-upgrade promotion behavior; [Païtiti](https://civilization.fandom.com/wiki/Pa%C3%AFtiti_(Civ6)) documents its trade bonus. [Discovery](https://www.civilopedia.net/en-US/gathering-storm/moments/moment_find_natural_wonder/) and [first discovery](https://www.civilopedia.net/en-US/gathering-storm/moments/moment_find_natural_wonder_first_in_world/) describe the era-score rewards.

[Neighborhoods and Appeal](https://www.civilopedia.net/en-US/standard-rules/concepts/cities_11/) and the [Eiffel Tower](https://civilization.fandom.com/wiki/Eiffel_Tower_(Civ6)) explain fixed terrain appeal and global bonuses.

Public references consulted 2026-11-10. Tests establish catalog closure, footprint/state consistency, implemented effects, deterministic streams, discovery deduplication, hidden-knowledge filtering and snapshot round trips; they do not establish native equivalence.
