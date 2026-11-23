# World and eras

## Map generation

Map profiles set the shape of land and water on a generated hex board. Most wrap east–west. Inland Sea and Tilted Axis use hard edges. The same seed and settings reproduce layout and starts. The generator can reject a board that lacks enough legal, sufficiently separated starts for the roster. [Civilization VI setup manual](https://cdn.akamai.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf#page=15)

| Map profiles | Land and water layout |
| --- | --- |
| Continents, Continents and Islands, Small Continents | Several main landmasses, with layout and offshore islands varying by profile |
| Pangaea, Island Plates | One contiguous mainland or separated island chains |
| Fractal, Splintered Fractal | Seeded elevation patterns produce irregular land, with thinner ridges and coasts on Splintered Fractal |
| Terra | Major civilizations share the largest landmass, leaving one landmass for overseas expansion |
| Inland Sea, Lakes, Seven Seas | Central enclosed sea, dispersed lake basins, or several inland saltwater basins |
| Primordial, Tilted Axis | Irregular land with extra volcanoes and Coastal Lowlands, or land surrounding a polar sea |

World Age shifts hills and mountains, Temperature shifts terrain bands, Rainfall changes vegetation, Sea Level changes the land share, and Resources changes deposit density. Inland Sea requires Standard Sea Level. City-State and Natural Wonder pickers constrain the eligible pools. Continent labels, resource deposits, cliff edges and natural wonders persist on the board. See [new-game settings](getting-started.md#configure-a-new-game).

Land starts keep their generated shoreline and have at least two workable first-ring land tiles with at least 2 Food each. Start placement considers tiered preferences for Coast, rivers, nearby terrain, features and resources. Tier 1 has the highest priority. Starts can fall back to other viable sites when the preferred geography is scarce. Mountain preferences use the board's shared Mountain terrain. Standard, Balanced, and Legendary use the same starting sites. Balanced and Legendary add hills and eligible bonus resources to major first rings when the existing land falls short of their production and food targets. [Civilization VI start bias tiers](https://steamcommunity.com/sharedfiles/filedetails/?id=2544889936)

A connected body of water is a Lake when it contains at most nine plots. Both Coast and Ocean count, including plots covered by Ice. Placement uses visible and remembered terrain. If an unexplored connection could change whether the water is a Lake, a placement that otherwise meets its requirements is conditional.

## Exploration and NPCs

Visibility depends on units, cities, terrain, access and effects such as Military Alliance sight. Fogged tiles retain remembered information. Discovery can trigger contact, Historic Moments and certain rewards. Strategic resources become known as the observer gains the relevant technologies.

Barbarian scouts can report cities to outposts, which can launch infantry, mounted or naval raids. Outposts recruit available units and attempt to fill the remaining raid roster over subsequent turns. The outpost target scales with the share of land outside current major civilization and Free City sight. Placement uses current outposts, earlier outpost sites and nearby major cities to score hidden plots. Clearing an outpost can award Gold and complete quests. Captured civilians retain their recorded Barbarian tribe affiliation and can move away from visible threats.

Tribal Villages grant a one-time reward. Each receipt decreases that reward category's weight for the receiving player on later draws. City-States, Barbarians and Free Cities use explicit local policies for target selection and navigation. [Game Difficulty](getting-started.md#game-difficulty)

## Power and climate

Cities use renewable sources and eligible regional plants. Fuel burns at owner activation and generates emissions. Power queries reflect current demand, local supply, plant reach and generation already paid for. The breakdown shows partial supply, and powered effects require the city's full demand. Industrial Zone Logistics powers its own city while active. Registered reactors age every world round after the disaster draw. An unpillaged Nuclear Power Plant can enter that draw once its reactor reaches the minimum age for an accident. Recommission Nuclear Reactor resets the reactor's age. [Gathering Storm Power](https://www.civilopedia.net/en-US/gathering-storm/concepts/power/) · [Recommission Nuclear Reactor](https://www.civilopedia.net/en-US/gathering-storm/wonders/project_recommission_reactor/)

Global warming uses the signed cumulative CO₂ footprints of all major civilizations, including eliminated ones. Carbon Recapture can bring a civilization's net footprint below zero. Map Size sets how much CO₂ raises the temperature by one degree. Once carbon-producing fuel use is recorded, a deforestation modifier accumulates each round. It uses feature removals and recorded Woods placements for plot owners known to the first living Barbarian player, measured against the starting count of Woods, Rainforest and Marsh. Rising seas flood or submerge Coastal Lowlands, and eligible Flood Barriers protect their city's lowlands. Attained climate phases persist as the temperature changes. [Gathering Storm manual](https://cdn.2kgames.com/manuals/civilization-vi/gathering_storm/2KGMKT_CIV6_Gathering_Storm_PC_Online_Manual_V7_US.pdf)

## Natural disasters and ages

Disaster Intensity ranges from Minimal (0) to Hyperreal (4), with Moderate (2) as the default. Starting in the second round, the world draws from one pool of weather, river floods, eruptions and reactor accidents, with a chance of no event. A pending rise in sea level takes the draw by itself. Temperature changes the weights of floods and severe storm and drought variants. A scheduled drought requires seven eligible tiles, and Extreme Drought can destroy eligible improvements.

A River with a recorded name and at least one mapped Floodplains tile can enter the draw for each enabled flood severity. The first flood of each severity on that River receives a 30% base weight bonus. A scheduled flood starts at the first mapped Floodplains tile and counts in the River's history even if it causes no damage. River floods can pillage one building per affected eligible district. An operational Dam protects its river before the Great Bath is considered. The Great Bath grants each Floodplains tile in its city Faith for every recorded flood on the tile's mapped river.

Once a storm is drawn, its origin is chosen uniformly from eligible plots. Blizzards begin on Snow or Tundra, Dust Storms on Desert, Tornado Outbreaks on Grassland or Plains, and Hurricanes on Ocean. Hills and Ice-covered Ocean remain eligible. Crippling Blizzards and Category 5 Hurricanes also require six on-board neighboring hex positions after map wrapping, with at least one on eligible terrain. Tornado Family has no natural origin. When a selected storm has no eligible plot, it records a history entry ending three turns later and has no map effects.

A located storm applies its initial footprint at the origin. It moves before the world draw on each of the next two turns, with an eight-point movement budget each turn. Each step draws from the prevailing winds at the storm's current latitude, using on-board directions and their weights. Entering a plot on eligible terrain costs one point, and other plots cost two. A step the storm cannot afford still consumes its draw and ends movement for the turn. The storm applies effects as it moves, at reduced damage and fertility chances on the final turn. Its movement footprints apply once per plot across the two continuation turns. Saved tracks retain the endpoint and latest preview heading, with a history end date three turns after creation.

When a storm can draw a name, its pool comes from the major civilization that owns the origin, the nearest living major civilization's city, or the nearest living major civilization's start, in that order. Name selection favors the least-used citizen names in that player's pool. The simulator stores citizen-name ordinals for the supported base Gathering Storm civilizations. The simulator approximates damage and fertility with per-plot hashes. Storms currently account for all recorded citizen-name use.

Ordinary volcanoes start dormant and unnamed. A major civilization's unit can discover and name an ordinary volcano when its sight reaches the site. A named volcano can become active before the world draw and stays active until a later status update deactivates it. Eruption weights depend on Disaster Intensity and whether the site has already erupted at that grade. Mount Kilimanjaro and Mount Vesuvius have their own eruption grades and rates. Generated sites follow the simulator's map placement order. The stock name catalog uses numeric identities. Forest Fire and Meteor Shower remain available to authored scenarios.

Historic Moments contribute Era Score. World Era transitions determine Dark, Normal, Golden and Heroic Ages and open the relevant Dedication choices. Dedications change how a policy can earn Era Score or confer age-specific bonuses. Game Speed affects era pacing and some thresholds. The announced transition uses a ten-turn countdown at every speed. The simulator tracks ordinary ages and Dedications. [Gathering Storm environmental effects](https://www.civilopedia.net/en-US/gathering-storm/concepts/environmental_effects/)
