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

Land starts keep their generated shoreline and have at least two workable first-ring land tiles with at least 2 Food each. England, Japan, and Norway favor sites next to navigable Coast and can start inland. Standard, Balanced, and Legendary use the same starting sites. Balanced and Legendary add hills and eligible bonus resources to major first rings when the existing land falls short of their production and food targets. [England](https://civilization.fandom.com/wiki/English_(Civ6)), [Japan](https://store.steampowered.com/news/posts/?enddate=1619118862&feed=steam_community_announcements), [Norway](https://civilization.fandom.com/wiki/Norwegian_(Civ6)).

## Exploration and NPCs

Visibility depends on units, cities, terrain, access and effects such as Military Alliance sight. Fogged tiles retain remembered information. Discovery can trigger contact, Historic Moments and certain rewards. Strategic resources become known as the observer gains the relevant technologies.

Barbarian scouts can report cities to outposts, which can launch land or naval raids. Clearing an outpost can award Gold and complete quests. Tribal villages grant a one-time reward when collected by an eligible unit. City-states, barbarians and free cities use explicit local policies. The outpost target scales with the share of land outside current major civilization and Free City sight. Placement uses current outposts, earlier outpost sites and nearby major cities to score hidden plots. Captured civilians remain independent of their captors and can move away from visible threats. See [Game Difficulty](getting-started.md#game-difficulty) for changes to raid pacing and camp rewards.

## Power and climate

Cities use renewable sources and eligible regional plants. Fuel burns during owner settlement and generates emissions. Current Power queries consider live demand, local supply, plant reach and generation already paid for. Partial supply appears in the breakdown, and powered effects require the city's full demand. Industrial Zone Logistics powers its own city while active. Reactors age during operating settlements and can fail. Recommission Nuclear Reactor resets age. Dispatch order, accident probabilities and damage follow simulator rules. [Gathering Storm Power](https://www.civilopedia.net/en-US/gathering-storm/concepts/power/) · [Recommission Nuclear Reactor](https://www.civilopedia.net/en-US/gathering-storm/wonders/project_recommission_reactor/)

Fuel use and original vegetation loss affect climate progression. Replanting contributes new vegetation while preserving the record of original loss. Rising seas flood or submerge Coastal Lowlands, and eligible Flood Barriers protect their city's lowlands. Carbon Recapture reduces emissions totals, and attained climate phases persist. [Gathering Storm manual](https://cdn.2kgames.com/manuals/civilization-vi/gathering_storm/2KGMKT_CIV6_Gathering_Storm_PC_Online_Manual_V7_US.pdf)

## Natural disasters and ages

Disaster Intensity ranges from Minimal (0) to Hyperreal (4), with Moderate (2) as the default. The environment models floods, droughts, volcanic eruptions, storms, forest fires and other ordinary events. Disasters can damage infrastructure, units or population and can alter plot yields. Terrain, climate and immunity effects shape eligibility. Event rates and impact footprints follow simulator profiles.

Historic Moments contribute Era Score. World Era transitions determine Dark, Normal, Golden and Heroic Ages and open the relevant Dedication choices. Dedications change how a policy can earn Era Score or confer age-specific bonuses. Game Speed affects era pacing and some thresholds. The announced transition uses a ten-turn countdown at every speed. The simulator tracks ordinary ages and Dedications. [Gathering Storm environmental effects](https://www.civilopedia.net/en-US/gathering-storm/concepts/environmental_effects/)
