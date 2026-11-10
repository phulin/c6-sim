# Stock rules catalog

This is an independently written, approximate Civilization VI-inspired catalog for
`c6-sim`. It is not extracted from the game, an exact reproduction of an official
rules database, or evidence of original-engine parity. The source tables are
ordinary Rust data in `src/content.rs`; they can be replaced by callers.

Definitions use stable lowercase `snake_case` string IDs. Display names are
presentation strings, never identity. Prerequisite lists mean **all** listed
prerequisites. Unlock requirements are carried on the unlocked definition, so
consumers should inspect its technology and civic requirements rather than
maintaining a second unlock list.

Construct the catalog with `content::stock_ruleset()` or `Ruleset::stock()`.
All maps are `BTreeMap<String, Definition>` and support direct named lookup, for
example `rules.units.get("warrior")` and
`rules.projects.get("launch_exoplanet_expedition")`. Construction has no I/O or
random draws and returns owned definitions; callers can edit them before play.
The stock identity is `c6-sim-stock-v1`.

| Definition kind | Count |
| --- | ---: |
| Technologies | 55 |
| Civics | 46 |
| Units | 52 |
| Districts | 14 |
| Buildings | 38 |
| Improvements | 13 |
| Resources | 33 |
| Governments | 12 |
| Policies | 30 |
| Wonders | 18 |
| Projects | 14 |
| Beliefs | 18 |

Yields and monetary/research/production costs use hundredths: warrior production
cost `4000` means 40 production. Movement, strength, housing, amenities, population,
charges and percentage modifiers use whole integers. City-center minimum tile
yields and freshwater housing are derived by the city query, so the city-center
district definition contributes zero additional base yield or housing.

The catalog deliberately supplies a connected progression across the Ancient,
Classical, Medieval, Renaissance, Industrial, Modern, Atomic, Information and
Future eras. It includes civilian, land combat, naval, air and religious units;
city districts and building chains; improvements and strategic/luxury/bonus
resources; governments and policy cards; wonders; religion beliefs; and a
sequential space program. These are generic choices, without civilization-specific
units, leaders, abilities or buildings.

Costs, research costs, prerequisites, yields and modifiers are hand-selected
approximations for a playable compact ruleset. Some intermediate official
technologies and civics are omitted and their dependencies compressed. Future
research is a fixed graph rather than Gathering Storm's randomized tree. Policies, beliefs, wonders and governments often map their names to a smaller
set of generic yield, production, movement, housing or strength effects. For
example, Agoge and Ilkum are generic city production bonuses, Survey grants
movement, Tithe grants flat city gold, and Petra grants fixed city yields;
these do not reproduce the official conditional or per-tile abilities. Many
wonders supply only their listed yields. Great works, aircraft carriers and
support units have no catalog-defined unique ability. Exact eligibility and
special abilities must not be inferred from a familiar name. Catalog
presence alone does not assert that every official special ability, placement
condition, passive modifier or era interaction exists in the engine. In
particular, exact official combat balance, unique civilization abilities,
climate/disasters, loyalty/governors, great-person rosters, diplomatic congress
resolutions, espionage missions and scenario/game-mode content are outside this
catalog. Engine behavior and errors determine supported actions.

## Public references

Public references were consulted on 2026-11-10 to check names and broad mechanic
relationships; no proprietary code, private reverse-engineering material or
original-engine runtime was used.

- [Civilization VI official manual](https://cdn.cloudflare.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf): research prerequisites, separate civic development, districts and policy governments.
- [Civilopedia: Rocketry](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_rocketry/): late research progression and space-era context.
- [Civilopedia: Science victory](https://www.civilopedia.net/en-US/standard-rules/concepts/victory_3/): space projects form an ordered victory progression. The compact catalog uses a single Mars colony followed by an exoplanet expedition, a deliberate blend of expansion-era concepts rather than the base game's three Mars components.
- [Civilopedia: Policy types](https://www.civilopedia.net/en-US/standard-rules/concepts/govt_4/): military, economic, diplomatic and wildcard slots.
- [Civilization Wiki: technologies](https://civilization.fandom.com/wiki/List_of_technologies_in_Civ6), [projects](https://civilization.fandom.com/wiki/List_of_projects_in_Civ6), and [government](https://civilization.fandom.com/wiki/Government_%28Civ6%29): secondary cross-checks for catalog scope. Values here remain explicitly approximate.
