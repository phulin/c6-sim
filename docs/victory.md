# Victory conditions

New games enable all six victory conditions by default. Select specific conditions with `--victories` or `GameConfig::victory_conditions`. A finished match records the winning player, condition and turn. Only living major civilizations can win. Conditions are evaluated at their gameplay checkpoints in deterministic order. [Gathering Storm victory conditions](https://www.civilopedia.net/en-US/gathering-storm/concepts/victory_1/)

## Domination

In Gathering Storm, Domination Victory goes to the team that controls every surviving original capital of a major civilization, including the capitals of defeated civilizations. Teammates pool their capitals. A living major that has never owned a city blocks this route. If every living player, including NPC factions, belongs to the same team, that team also meets the condition. The simulator records the winning team's lowest living major player ID.

The game initializes the requirement silently. During play, city founding, transfers, destruction and removal of a player from another team can trigger a new check. Domination Victory requires the requirement to become satisfied at one of these checks. The trusted-host `systems::victories` query reports current eligibility. World Rankings count original capitals and living majors that have never owned a city among civilizations known to the observer. A team's progress includes capital holdings only from known teammates.

The claim and current seat of government can diverge. After loss of the seat, the largest remaining city receives the Palace, with stable city ID breaking a population tie. Dido's Move Capital can reassign a claim she currently holds through the eligible project. The relocated claim counts at the next Domination check. [Civilization VI manual](https://downloads.2kgames.com/civilization/vi/manuals/eu/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) · [Dido Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_dido/)

## Science

Build the Earth Satellite, Moon Landing, Mars Colony and Exoplanet Expedition in order with an operating Spaceport and the required technologies. Milestones track the player's progression, so each first completion supersedes redundant investments in that milestone. Earth Satellite charts terrain. Moon Landing grants Culture from the current recurring Science rate.

The expedition travels at the start of its owner's activation using the speed in effect before city production and fuel dispatch. The launch and each active laser station add one light-year per activation. Lagrange Laser Stations consume Aluminum. Terrestrial Laser Stations each add 5 Power demand and contribute when their city had full Power at its last Power recalculation. Losing a city removes the speed grants from its launch and stations. Distance already traveled remains with the civilization. Reaching or passing the Game Speed-scaled destination, 50 light-years on Standard, wins if Science Victory is enabled. Travel and laser construction continue after the destination when Science Victory is disabled. [Gathering Storm Science Victory](https://www.civilopedia.net/en-US/gathering-storm/concepts/victory_3/) · [Exoplanet Expedition](https://www.civilopedia.net/en-US/gathering-storm/wonders/project_launch_exoplanet_expedition/)

## Culture

At least one living rival is required. Accumulate more visiting tourists than the remaining domestic tourists of every living rival. See [Tourism](culture.md#tourism) for how sources and modifiers contribute.

## Religious

In Gathering Storm, a team needs a religion founded by one of its major civilizations to hold a strict majority of cities in each living opposing major civilization. Each opponent can follow a different teammate's religion. A teammate's religion still counts after that teammate is defeated. Count every held city toward the majority, including cities without a religion and cities with only a Pantheon. An opponent with zero cities blocks victory. At least two living major teams are required when the game receives a victory notification.

The requirement starts silently. A change to a city's majority religion or its majority follower count refreshes the check for that city's current owner. A new or transferred city initially counts as secular during placement. A later religious change can refresh the new owner's check again. A Conquistador next to a transferring city can also trigger a check for the former owner before the transfer. Defeat removes the civilization from its opponents' requirements. Revival adds the civilization back and initializes a fresh check for the revived teammate. Victory requires a transition to a satisfied requirement at a check. When fewer than two living major teams remain, the game removes these requirements. If multiple teams qualify at the same check, the first registered team wins, represented by its lowest living major player ID. World Rankings show each founder's own religion against disclosed living majors. See [religion](culture.md#religion) for pressure and conversions.

## Diplomatic

Reach at least 20 Diplomatic Victory Points at the start of your own activation. World Congress votes, competitions, emergencies and some wonders award points. Congress can also remove points before the finish check. See [World Congress](diplomacy.md#world-congress). [May 2020 update notes](https://store.steampowered.com/news/posts/?appids=289070&enddate=1597676404&feed=steam_community_announcements)

## Score

At the turn limit, the game finishes global round upkeep and checks victory before the first player's activation upkeep. If no other enabled condition wins at that point, Score Victory goes to the team with the highest total Score across its living major civilizations. Ties go to the lowest team number. Players without an explicit team get distinct unused team numbers in roster order. The simulator records the winning team's lowest living player ID as its representative. With Score Victory disabled, the limit can end the match without a winner. No Turn Limit automatically disables Score Victory. [Score Victory Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/concepts/victory_6/)

Score includes cities, population, completed specialty districts, installed buildings, world wonders, Great People recruited, beliefs of a founded religion, foreign cities following that religion, completed technologies and civics, and Era Score. A specialty district replacement can score for both its own definition and the definition it replaces for its current owner. The Palace and world wonders count as buildings. World wonders also earn wonder points. Pillaged districts and buildings still count, and every repeatable technology or civic completion earns its usual points. The trusted-host query `systems::score_breakdown` exposes the points by category. [Score implementation](../src/systems/score.rs)
