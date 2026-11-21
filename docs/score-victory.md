# Score victory

New games enable Domination, Science, Culture, Religious, Diplomatic, and Score
Victory by default. Set `GameConfig::victory_conditions` with
`model::VictoryConditions::from_enabled` or pass `--victories` with a comma-separated
list of conditions, such as `--victories science,diplomatic,score`. The CLI
accepts `all`, `none`, or any selection of `domination`, `science`, `culture`,
`religious`, `diplomatic`, and `score`. Snapshots preserve the selected
conditions, and policy observations include them and any finite turn limit. [Gathering Storm Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/concepts/victory_1/)

At the configured turn limit, the simulator awards Score Victory to the highest
scoring living major civilization if Score Victory is enabled and no other
enabled victory condition is satisfied. When Score Victory is disabled and no
enabled victory condition is satisfied, the match ends without a winner at
the limit. With No Turn Limit, the simulator disables Score Victory at setup
and continues checking the other enabled victory conditions as play progresses.
See [Game Speed](game-speed.md) for the Turn Limit setup modes.

The CLI's optional `--action-budget N` caps the actions in each self-play run.
A run that stops while decisions remain reports `finished: false` and can save
a resumable snapshot with `--save`. Zero actions saves the starting or loaded
position. The budget leaves the saved turn limit and victory conditions intact.
Resuming mid-activation recreates the self-play policy for that activation.
Unlimited matches without an action budget can continue indefinitely. Finite
matches also retain a self-play safety guard that reports an error if exceeded.

A major civilization that is alive with a starting settler can qualify before
founding a city. Scoring applies to individual major civilizations.
City-states, Free Cities, barbarians, and eliminated civilizations are
ineligible. [Gathering Storm Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/concepts/victory_6/) · [Civilization VI wiki](https://civilization.fandom.com/wiki/Victory_(Civ6)#Score/Time)

| Component | Points in this simulator |
| --- | ---: |
| City and population | 5 per owned city, plus 1 per citizen |
| District | 2 per completed regular district, 4 per completed unique district |
| Building | 1 per owned building, including the Palace |
| World wonder | 15 per owned wonder |
| Great Person | 5 per recruited Great Person |
| Religion | 10 for founding a religion, plus 2 per foreign city with that religion's majority |
| Technology | 2 per completion, including every Future Tech completion |
| Civic | 3 per completion, including every Future Civic completion |
| Era Score | 1 per nonnegative Era Score point |

The weights follow the wiki's Rise and Fall and Gathering Storm table. The
Civilopedia names score sources more generally. The original base-game manual
describes territory scoring, and Gathering Storm sources leave its weight
unresolved. The breakdown reports owned tiles as a diagnostic. Belief count is
also diagnostic because the wiki assigns per-belief points only under the base
rules. The simulator gives military accomplishments no separate points beyond
its existing Era Score effects. It applies a zero floor to the Era Score
contribution and has no additional score cap or game-speed, difficulty, or
map-size scaling. [Civilization VI wiki](https://civilization.fandom.com/wiki/Victory_(Civ6)#Score/Time) · [Gathering Storm Civilopedia](https://www.civilopedia.net/pl/gathering-storm/concepts/victory_6/) · [Civilization VI base manual](https://downloads.2kgames.com/civilization/vi/manuals/eu/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) · [Gathering Storm manual](https://cdn.2kgames.com/manuals/civilization-vi/gathering_storm/2KGMKT_CIV6_Gathering_Storm_PC_Online_Manual_V7_US.pdf)

City Centers count as completed districts. Placed but unfinished districts and
queued buildings and wonders earn points after completion. A completed district
or building still counts while pillaged because the owner retains it. Captured
cities and surviving assets score for their current owner, including world
wonders. Reports disagree on whether captured wonders score in Gathering Storm.
The model follows current ownership as described by the wiki and base manual.
The Palace is derived from the current capital. Great Person recruitment counts
persist through retirement, and the religion spread count includes foreign
city-states and Free Cities with a strict religious majority. The published
weights give no finer eligibility rules for these cases.
[Civilization VI wiki](https://civilization.fandom.com/wiki/Victory_(Civ6)#Score/Time) · [Civilization VI base manual](https://downloads.2kgames.com/civilization/vi/manuals/eu/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) · [City Center Civilopedia](https://civ6pedia.x0.com/GS/?l=en_US&p=DISTRICT_CITY_CENTER)

Equal totals compare civics, cities, completed district count, population,
recruited Great People, religion points, technologies, and wonders in that
order. The published tie order gives no final fallback. The simulator uses the
lowest stable player ID after a full tie. [Civilization VI wiki](https://civilization.fandom.com/wiki/Victory_(Civ6)#Score/Time)

`systems::score_breakdown(rules, game, player)` derives counts from the
authoritative snapshot. It has no serialized or cached score and requires full
game state. Policy observations do not gain access to private score inputs.
