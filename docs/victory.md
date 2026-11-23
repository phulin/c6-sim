# Victory conditions

New games enable all six victory conditions by default. Select specific conditions with `--victories` or `GameConfig::victory_conditions`. A finished match records the winning player, condition and turn. Only living major civilizations can win. Conditions are evaluated at their gameplay checkpoints in deterministic order. [Gathering Storm victory conditions](https://www.civilopedia.net/en-US/gathering-storm/concepts/victory_1/)

## Domination

Control every major civilization's capital claim, including your own and claims from eliminated empires. First settlement establishes the claim. A surviving major that has yet to settle blocks Domination. The match must have started with at least two majors.

The claim and current seat of government can diverge. After loss of the seat, the largest remaining city receives the Palace, with stable city ID breaking a population tie. Dido's Move Capital can reassign a claim she currently holds through the eligible project. [Civilization VI manual](https://downloads.2kgames.com/civilization/vi/manuals/eu/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) · [Dido Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_dido/)

## Science

Build the Earth Satellite, Moon Landing, Mars Colony and Exoplanet Expedition in order with an operating Spaceport and the required technologies. Milestones track the player's progression, so each first completion supersedes redundant investments in that milestone. Earth Satellite charts terrain. Moon Landing grants Culture from the current recurring Science rate.

The expedition travels at the start of its owner's activation using the speed in effect before city production and fuel dispatch. The launch and each active laser station add one light-year per activation. Lagrange Laser Stations consume Aluminum. Terrestrial Laser Stations each add 5 Power demand and contribute when their city had full Power at its last Power recalculation. Losing a city removes the speed grants from its launch and stations. Distance already traveled remains with the civilization. Reaching or passing the Game Speed-scaled destination, 50 light-years on Standard, wins if Science Victory is enabled. Travel and laser construction continue after the destination when Science Victory is disabled. [Gathering Storm Science Victory](https://www.civilopedia.net/en-US/gathering-storm/concepts/victory_3/) · [Exoplanet Expedition](https://www.civilopedia.net/en-US/gathering-storm/wonders/project_launch_exoplanet_expedition/)

## Culture

At least one living rival is required. Accumulate more visiting tourists than the remaining domestic tourists of every living rival. See [Tourism](culture.md#tourism) for how sources and modifiers contribute.

## Religious

Found the religion that holds a strict majority in more than half of the cities of every living major civilization. Each living major needs at least one city before the condition can pass, and the match needs at least two major civilizations. See [religion](culture.md#religion) for pressure and conversions.

## Diplomatic

Reach at least 20 Diplomatic Victory Points at the start of your own activation. World Congress votes, competitions, emergencies and some wonders award points. Congress can also remove points before the finish check. See [World Congress](diplomacy.md#world-congress). [May 2020 update notes](https://store.steampowered.com/news/posts/?appids=289070&enddate=1597676404&feed=steam_community_announcements)

## Score

At the turn limit, the game finishes global round upkeep and checks victory before the first player's activation upkeep. If no other enabled condition wins at that point, Score Victory goes to the team with the highest total Score across its living major civilizations. Ties go to the lowest team number. Players without an explicit team get distinct unused team numbers in roster order. The simulator records the winning team's lowest living player ID as its representative. With Score Victory disabled, the limit can end the match without a winner. No Turn Limit automatically disables Score Victory. [Score Victory Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/concepts/victory_6/)

Score includes cities, population, completed specialty districts, installed buildings, world wonders, Great People recruited, beliefs of a founded religion, foreign cities following that religion, completed technologies and civics, and Era Score. A specialty district replacement can score for both its own definition and the definition it replaces for its current owner. The Palace and world wonders count as buildings. World wonders also earn wonder points. Pillaged districts and buildings still count, and every repeatable technology or civic completion earns its usual points. The trusted-host query `systems::score_breakdown` exposes the points by category. [Score implementation](../src/systems/score.rs)
