# Mechanical coverage and approximations

This is an independent, approximate Civilization VI-inspired simulator. It does not inspect, execute or validate against original game code. SplitMix64 streams, formulas, event order, balance and many prerequisites are simulator rules. No native parity or complete official gameplay claim is made.

## Rules and identities

The stock profile combines a Gathering Storm-oriented ordinary research/content catalog with executable domain supplements. `--profile gs` and `--profile standard` select this same approximate stock profile; they are not different official expansion rulesets. See [standard rules](standard-rules.md) for sourced catalog facts, deliberate fixed Future Era research links and remaining content limitations.

Civilization and leader registration is separate from implemented abilities. `--list-civilizations` and `--list-leaders` show selectable identity keys, executable ability/modifier entry counts and explicit unsupported descriptions. Entry counts are not coverage percentages; even an entry with no unsupported text does not establish complete official behavior. Supported ability fragments include selected terrain/feature/improvement yields, founding bonuses, Builder charges, boost percentages, kill/trade yields and district/unit production modifiers. Unique content definitions remain subject to the simulator's generic unit, district, building and improvement mechanics. Several identities have only these fragments or no executable special ability. Select a compatible roster with `--civilizations` and optionally `--leaders`; invalid combinations reject before play.

## Gameplay boundaries

All major-player choices are external commands. Mandatory research, civic, era dedication and idle-city production choices take priority in the supplied policies. Domain actions are enumerated and validated, but an optional legal choice is not automatically mandatory. Ending a turn is explicit. Major self-play remains a placeholder random policy, with a bounded number of optional actions. City-state, barbarian and free-city policies use actor observations and legal decisions; they do not receive unrestricted world state. Their strategies are simple development, local defense, exploration or raiding heuristics, not replicas of native AI.

| Domain | Executable simulator behavior | Remaining limitations |
|---|---|---|
| Map and cities | Seeded hex maps, visibility, founding, population, worked tiles, housing, amenities, production, purchases and district development | Independent generation, yields, growth and placement rules; no official map-script or save compatibility |
| Research and governments | Prerequisite graphs, selected boosts, governments and policy modifiers | Trigger and modifier coverage is partial; Future Era graph is fixed; catalog inclusion does not implement every unlock's special rules |
| Units and tactics | Land/sea movement, embarking, melee/ranged combat, upgrades, selected named promotions, pillage/repair, city ranged fire, civilian capture, formations and escorts | Approximate pathing, strength and damage; partial promotion trees; generic mechanics do not implement every unique unit, air/naval/support or late-game special operation |
| Trade | Trader routes, capacity, domestic/international yields, timed expiry and return, war cancellation | No trader travel/path obstruction, trading posts or route interception simulation |
| Religion | Pantheon choice, Prophet-based founding with explicit beliefs, religious purchases, spreading, inquisitions, evangelizing, gurus and theological combat; supported belief effects and passive pressure | Selected belief effects and independent pressure/follower/combat formulas; see [religion scope](religion.md); no complete official belief implementation |
| Great people and culture | Class point pools and races, recruitment/pass/patronage, named candidate roster with supported activations, great-work slots and movement, museums/theming, archaeology and national parks; tourism/domestic tourists | Candidate abilities are a supported subset; unsupported activations reject; independent tourism/appeal/park and excavation rules; no complete historical roster or rock-band system |
| Diplomacy | Explicit bilateral offers and responses, lump/per-turn gold, strategic stocks, directional borders, friendship/alliance categories, peace, denouncements and surprise/formal war | Approximate treaty prerequisites, expiry and bonuses; partial casus belli; no native relationship AI, joint war or complete negotiation/emergency system |
| City-states | Envoys, unique-leading suzerainty, categories, explicit quests and supported bonuses | Quest and bonus families are bounded; no complete set of unique suzerain abilities or city-state personalities |
| Governors and loyalty | Named governors, appointment/reassignment, selected promotions, establishment and supported effects; loyalty pressure, rebellion and free-city handling | Partial promotion trees and simplified pressure/recovery; no claim that all governor, occupation or loyalty interactions are implemented |
| Environment and eras | Fuel/resource stock use and power preview/dispatch, emissions, climate phases, sea rise and flood barriers; floods, droughts, storms and volcanoes; era scores, ages and explicit dedication choice | Independent thresholds, hazard distribution, random event rates and affected-area rules; selected dedications; no official disaster/climate probabilities or complete power/era interactions |
| Congress | Periodic explicit candidate/vote choices, escalating favor cost, deterministic tie resolution and diplomatic points | One simplified world-leader resolution; no full resolution catalog, emergencies or competitions |
| Barbarians | Persistent camps, periodic reinforcement, camp clearing and explicit raider policy | No reporting/activation tables, naval camp model or clans mode |
| Victories | Original-capital, science expedition, religion, tourism, diplomacy and turn-limit score conditions | Independent thresholds/formulas and deterministic simultaneous-result ordering; no official score equivalence |

Gameplay, map and policy random streams are persisted separately. Read-only queries do not consume them. Snapshots are versioned simulator JSON with rules identity checks, including expanded domain state; they are not Civilization VI saves. Snapshot round trips and legal-action tests establish internal consistency, not native equivalence. External policy private history is outside the game snapshot; callers must persist it themselves for a mid-activation continuation.

Official scenarios, optional game modes, scenario scripting, multiplayer networking, mods, official maps, proprietary assets and binary save import/export are outside the supported profile. Registered ordinary content and leaders do not imply these variants are supported. Broad playable matches are the delivery target; full Civilization VI gameplay remains incomplete.

## Public references

- [Civilopedia: tourism](https://www.civilopedia.net/en-US/gathering-storm/concepts/tourism_1/) describes tourism and boosts from borders, routes and great people.
- [Civilopedia: Exoplanet Expedition](https://www.civilopedia.net/en-US/gathering-storm/wonders/project_launch_exoplanet_expedition/) describes the expedition arrival victory.
- [Civilization Wiki: victory](https://civilization.fandom.com/wiki/Victory_(Civ6)) describes all six victory categories and 50-light-year travel.
- [Civilization Wiki: trade routes](https://civilization.fandom.com/wiki/Trade_Route_(Civ6)), [envoys](https://civilization.fandom.com/wiki/Envoy_(Civ6)), [religion](https://civilization.fandom.com/wiki/Religion_(Civ6)), and [World Congress](https://civilization.fandom.com/wiki/World_Congress_(Civ6)) informed these broad domain relationships.
- [Official base-game manual](https://cdn.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) states the three-envoy unique-leader suzerain condition.

References were consulted on 2026-11-10; tests verify this simulator's documented behavior, not equivalence with Civilization VI.
