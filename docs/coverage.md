# Mechanical coverage and approximations

This is a **new standalone Civilization VI-inspired simulator**, not the exact `c6` library. It does not inspect, execute or validate against original game code. Its portable SplitMix64 streams, rules, timings, formulas and balance are independent approximations. No native parity is claimed. The public wiki and Civilopedia informed the gameplay shape; implementation constants below are deliberate simplifications.

## Advanced systems

Major civilization choices are explicit `SystemCommand`s, validated before mutation and included in legal command enumeration. No AI selects religion, targets, diplomatic votes, peace or war inside upkeep. NPC unit policies are separate. All yield quantities use hundredths.

| Domain | Implemented path | Simplifications / exclusions |
|---|---|---|
| Trade | Trader at origin establishes a 30-turn route within 15 hexes; domestic food/production or international gold/science/culture; capacity grows with commercial hubs/harbors; returning trader at expiry; blocked returns wait without income for a free deployment tile; war cancels affected routes | No path obstruction, trading posts, pillage interception, trader travel simulation or leader-specific modifiers; capacity starts at one |
| Diplomacy | Met civilizations may declare war; gold, mutual open-border and peace proposals require recipient acceptance; ten-turn peace protection; 30-turn borders; grievances stored | No native relationship policy, casus belli, alliances/friendship creation, joint war, diplomatic visibility or per-turn resource deal negotiation |
| City-states | Envoy assignment, periodic envoy income, unique highest envoy total of at least three grants suzerainty; favor income | No city-state quests, unique suzerain abilities or automatic policy selection |
| Religion | Holy-site + 200 faith founding; unique name, capped religion slots; missionaries/apostles spend charges to spread; deterministic passive pressure within 10 hexes; followers and worldwide majorities | Founding replaces Great Prophet selection; no belief choices/effects, pantheon mechanics, theological combat, inquisitions or exact pressure/follower formulas |
| Great people | District points accumulate; 100 pooled points recruit a generic scholar granting science, culture and permanent tourism | No individual historical people, classes, races, faith/gold patronage or activation targets |
| Governors | Explicit title spending, five-turn establishment, city food and loyalty benefit | One generic steward, no promotions or reassignment; loyalty does not produce rebellions |
| Culture | Persistent lifetime culture/domestic tourists and per-opponent tourism; border and trade modifiers; wonders and recruited scholars supply tourism | Simplified generation and denominators; no great works slots, archaeology, national parks, concerts or native tourism formula |
| Space | Ordered satellite, moon, Mars, exoplanet projects; travel accumulates to 50 light years; laser stations increase speed | No power dependency or native project timings |
| Congress | Every 30 rounds, one explicit candidate/vote choice per major; escalating favor cost, deterministic tie break, winning candidate gets two diplomatic points | One world-leader resolution; no emergencies, competitions or other resolutions |
| Barbarians | Persistent camp spawn schedule; every eight rounds spawns a warrior or later swordsman on free nearby land; owned camp plots clear | No scouts reporting, camp activation/recruitment tables, naval camps or clan game mode |
| Victory | Original capital ownership, science expedition, religious majority of cities in every living major, tourism exceeding each opponent domestic tourists, 20 diplomatic points, score at configured limit | Score formula simplified; simultaneous victories resolved in deterministic player/condition order |

Round order is core city/unit/research upkeep followed by systems player upkeep, then on completing the player cycle passive pressure, treaty expiry, congress, camp spawn and victory evaluation. Passive pressure reads a single pre-round snapshot, avoiding city iteration cascades. Congress ties prefer the lowest player ID; unanswered proposals expire without auto acceptance. These choices are simulator rules, not claims about original engine sequencing.

Eras are research metadata; era scoring and climate fields are reserved state without implemented golden/dark age, climate disasters, emissions/flooding, loyalty rebellion or diplomacy emergency gameplay. Unsupported official variants are absent from the catalog rather than being advertised as exact mechanics.

## Public references

- [Civilopedia: tourism](https://www.civilopedia.net/en-US/gathering-storm/concepts/tourism_1/) describes tourism and boosts from borders, routes and great people.
- [Civilopedia: Exoplanet Expedition](https://www.civilopedia.net/en-US/gathering-storm/wonders/project_launch_exoplanet_expedition/) describes the expedition arrival victory.
- [Civilization Wiki: victory](https://civilization.fandom.com/wiki/Victory_(Civ6)) describes all six victory categories and 50-light-year travel.
- [Civilization Wiki: trade routes](https://civilization.fandom.com/wiki/Trade_Route_(Civ6)), [envoys](https://civilization.fandom.com/wiki/Envoy_(Civ6)), [religion](https://civilization.fandom.com/wiki/Religion_(Civ6)), and [World Congress](https://civilization.fandom.com/wiki/World_Congress_(Civ6)) informed these broad domain relationships.
- [Official base-game manual](https://cdn.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) states the three-envoy unique-leader suzerain condition.

References were consulted on 2026-11-10; tests verify this simulator's documented behavior, not equivalence with Civilization VI.
