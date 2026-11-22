# Standard outposts and tribal villages

Ordinary games seed two tribal villages and one outpost per major player where the map permits it. Both use the map RNG at setup. Set `GameConfig::tribal_villages` to false or pass `--tribal-villages false` to disable villages. The barbarian toggle controls outposts independently. Later camps use gameplay RNG and require neutral land outside non-barbarian visibility and away from cities and other camps.

An outpost is one record keyed by its plot. It supports a guardian, a scout and periodic raiders. A scout away from its camp can spot a foreign city using its own sight. Reaching the camp or an adjacent tile delivers the report and starts a wave. A naval camp launches its scout and raiders onto nearby coast. Surviving units retain their reported target through recovery. Removing a camp stops its spawns and clears its unit assignments. Submergence removes either site without granting a reward. Natural wonder footprints exclude both sites. Its survivors then follow the usual NPC policy. Barbarian melee capture automatically razes cities other than original capitals through the city cleanup path, while a civilization's original capital can be reduced to zero health and stays in play.

New outposts next to Coast become naval. An inland outpost becomes mounted when a passable Horse deposit is within six hexes at placement, including across a wrapped map edge. Other inland outposts field infantry. Outposts draw ordinary units and fallbacks from the common trainable roster. Warrior Monks require a Faith purchase unlocked by their Follower belief. Mounted outposts start with Barbarian Horsemen for melee slots and field Barbarian Horse Archers for ranged wave slots. Both specialists have three base movement points and come from outposts. The Horse Archer uses the simulator's ordinary Ranged class combat and movement rules. Higher-ranked melee cavalry become eligible through the outpost's shared major-research threshold, while the mounted ranged slot keeps its specialist.

An ordinary Barbarian Raid uses the same schedule against every target at a given Game Difficulty. A game with no difficulty setting uses the Prince raid schedule. Each roster alternates melee and ranged slots starting with melee until it runs out of ranged slots.

| Game Difficulty | Infantry outpost | Mounted outpost | Naval outpost | Rounds between spawns |
| --- | --- | --- | --- | --- |
| Settler and Chieftain | 2 melee | 1 melee | 2 melee | 2 |
| Warlord through Emperor | 2 melee, 1 ranged | 2 melee, 1 ranged | 2 melee, 1 ranged | 2 |
| Immortal and Deity | 3 melee, 2 ranged | 3 melee, 2 ranged | 3 melee, 2 ranged | 1 |

The first raider is due at the next round after the report. A blocked slot stays due and is retried at each round until it can spawn. The subsequent delay starts when that slot spawns. A naval ranged slot can use a Galley from the common roster when no ranged ship is eligible. Starting a raid uses no randomness.

An active raid retains its stored next round and number of pending units on load. The pending count selects the corresponding tail of the difficulty schedule. A raid record carried forward into the current Game state can have more pending units than the current schedule can hold. Its excess slots use the earlier alternating order, with a ranged slot when the pending count is even.

Entering a village with a major civilization's land unit grants a reward and consumes the village. A coastal raider can claim an adjacent visible village with the ordinary `CoastalRaid` command and stays aboard. City founding, cultural border growth, free border expansion, Gold tile purchases and Culture Bombs also collect villages on newly claimed neutral tiles. Territorial claims draw from the same reward pool with unit healing and experience ineligible. Each collected village grants the Tribal Village Contacted Historic Moment for 1 Era Score during the Ancient World Era.

Villages and outposts are displayed while visible. Foreign players cannot inspect scout reports, raids or spawn schedules. NPC policy receives its own mission destinations and picks from its normal observed action space.

A returning Scout prefers offered moves with the shortest known route to the outpost or a passable adjacent tile. Its approximate search uses observed and remembered terrain, treats observed occupants as obstacles on later steps and looks ahead up to twelve hex steps after the offered move. When the search finds no route, the Scout uses hex distance to the outpost.

A Scout searching for cities favors offered moves next to unexplored tiles. When all offered moves and their neighbors are already known, it prefers a shortest known route to a passable tile next to unexplored terrain. Land and naval Scouts use their own movement capabilities and look ahead up to twelve hex steps after the offered move. When the search finds no frontier, the policy breaks ties with its seeded random stream.

Villages and Sumeria's Epic Quest use the same pool. The gameplay RNG selects among eligible reward families, then among eligible weighted outcomes, then among research items if needed. The pool supports gold, faith, technology and civic boosts, a free technology, relics, envoys, Diplomatic Favor, governor titles, units, healing, experience, strategic stock and population. Gold and faith values and turn thresholds scale by game speed. Deployment space, available research, relic storage, trade capacity, stockpile capacity and the visiting unit constrain rewards. A recon visitor earns five additional XP when claiming a village. Envoys and governor titles remain available for normal external assignment decisions.

Camp spacing, schedules, wave sizes, available unit substitutions, village density and research reward eligibility are approximate. Coastal missions use adjacent coast as their deployment and report boundary. Barbarian Clans and Secret Societies are outside the standard feature. Snapshots use schema 7 for typed outposts and village state.

Public mechanics references

- [Civilopedia, Barbarians](https://www.civilopedia.net/en-US/gathering-storm/concepts/world_6/)
- [Firaxis, Civilization VI Patch Notes, February 7, 2018](https://store.steampowered.com/news/posts/?appids=289070,353370&enddate=1518067100#:~:text=Barbarian%20difficulty)
- [Civilization VI manual, Barbarian Outposts](https://cdn.akamai.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf#page=91)
- [Civilopedia, Barbarian Horseman](https://www.civilopedia.net/en-US/rise-and-fall/units/unit_barbarian_horseman/)
- [Civilopedia, Barbarian Horse Archer](https://www.civilopedia.net/en-US/gathering-storm/units/unit_barbarian_horse_archer/)
- [Civilopedia, Warrior Monks](https://www.civilopedia.net/en-US/gathering-storm/religions/belief_warrior_monks/)
- [Civilopedia, Tribal Villages](https://www.civilopedia.net/en-US/gathering-storm/concepts/world_5/)
- [Civilopedia, Tribal Village Contacted](https://www.civilopedia.net/en-US/gathering-storm/moments/moment_goody_hut_triggered/)
- [Civilopedia, Sumeria](https://www.civilopedia.net/en-US/gathering-storm/civilizations/civilization_sumeria/)
- [Civilization Wiki, Barbarian](https://civilization.fandom.com/wiki/Barbarian_%28Civ6%29)
- [Civilization Wiki, Tribal Village](https://civilization.fandom.com/wiki/Tribal_Village_%28Civ6%29)
- [Player reports of border growth and founding](https://www.reddit.com/r/CivVI/comments/1rvefdh/border_expansion_claims_tribal_village_bonuses/)
- [Player reports of Gold tile purchases](https://www.reddit.com/r/civ/comments/u5f6f2/)
- [Player report of a Polish Culture Bomb](https://www.reddit.com/r/civ/comments/13oru9y/)
