# Contextual civilization and leader mechanics

This is a public-documentation-based, approximate simulator. Registering all civilization/leader names does not implement all of their rules. Typed `Ability::Rule(Trait)` values drive immutable queries and engine actions; unsupported portions remain in each definition. No original engine or reverse-engineering material was used.

Before this extension, the catalog executed bounded flat tile/trade/kill yields, charges, production modifiers, founding buildings/territory and research boost percentages for 11 civilizations and 10 leaders. This extension adds the contextual mechanics below. The core consumes tile, city, housing, amenity, adjacency, policy-slot, production, founding-population and trade hooks; the Inca working exception is used by citizen selection. Every amount uses the simulator's fixed-point yield convention.

| Identity | Newly executable mechanics | Remaining scope |
|---|---|---|
| Japan | +1 adjacency per adjacent district, replacing ordinary half adjacency | Other unique-unit/building effects |
| Netherlands | +2 Campus/Theater/Industrial adjacency on rivers | Harbor culture bombs; flood-defense production |
| Australia | +3 coastal housing; +1/+3 appropriate district adjacency at Charming/Breathtaking appeal | Pasture culture bombs; Curtin war/liberation triggers |
| Brazil | Rainforest adjacency for Campus/Commercial/Holy/Theater families | Rainforest appeal; great-person refunds |
| Indonesia | Minor coastal adjacency for Campus/Holy/Industrial/Theater families | Coastal entertainment amenities; other uniques |
| Korea | Seowon +4 science minus adjacent districts; farm food/mine science near Seowon | Hill-only Seowon placement; leader governor/era rules |
| Maya | Farms add housing; freshwater/coast premium removed; adjacent luxury amenities; Observatory plantation/farm adjacency | Farm production beside Observatory; unique placement details |
| Germany | One extra specialty district; Hansa resource and infrastructure adjacency | Other unique effects; Barbarossa city-state combat |
| Greece | Wildcard policy slot; Acropolis major district/city-center adjacency | Acropolis free envoy and placement details; Pericles policy |
| Mali | City-center food/faith per adjacent desert; mine -1 production/+4 gold; -30% unit/building production | Commercial-building faith purchases |
| Inca | Mountain working; +2 mountain production; food beside Terrace Farms | Tunnels and detailed Terrace Farm infrastructure rules |
| Māori | Unimproved Woods/Rainforest production and Mercantilism/Conservation scaling | Sea start/access, embarkation, starting technologies, resource harvest/Writer restrictions, fishing culture bombs |
| France | +20% production for Medieval/Renaissance/Industrial wonders, using unlock era | Doubled wonder tourism |
| Egypt | +15% river district/wonder production | Flood immunity |
| Vietnam | District buildings gain culture/science/production on Woods/Rainforest/Marsh | District placement and early Woods planting |
| America | Diplomatic slots converted to wildcard | Wildcard diplomatic favor |
| Poland | One military slot converted to wildcard | District/fort culture bombs |
| Georgia | +50% defensive-building production | Dedication/Golden Age rules |
| Lady Six Sky | Noncapital cities within six tiles gain 10% yields; others lose 15% | Free founding Builder; nearby combat strength |
| Frederick Barbarossa | Extra military policy slot | City-state combat strength |
| Kublai Khan | Extra economic policy slot for either civilization | Trading-post research/civic triggers |
| Kupe | First city population two; capital +3 housing/+1 amenity | Pre-settlement yields, free Builder, sea start |
| Gitarja | Coastal city-center +2 faith | Naval faith purchases, religious embarkation |
| Yongle | Cities at population ten receive per-population gold/science/culture | Lijia conversion projects |
| Wilfrid Laurier | Tundra farm/camp food and mine/lumber production bonuses | Snow/tundra placement exceptions, purchase discounts |
| Teddy Bull Moose | Breathtaking tiles adjacent to mountains gain science; Woods gain culture | Natural-wonder alternative, National Park appeal |
| Victoria, Age of Steam | Strategic resource +2 production; city production +10% per completed active Industrial Zone building | Uses simulator resource revelation/production model |
| Pachacuti | Domestic route food per mountain in origin territory | Mountain tunnels |
| Mansa Musa | International route gold per flat desert in origin territory | Golden Age trade capacity |
| Peter | International routes gain science/culture per three technologies/civics behind destination owner | Uses counts, never unequal branch-set size |

District replacements use their registered base family for common adjacency, production and prerequisite rules. Seowon/Observatory/Hansa replace the corresponding generic adjacency result rather than accidentally stacking incompatible mountain/forest rules. Pillaged improvements and districts do not contribute the ability portions that depend on them. All hooks inspect authoritative state without consuming RNG or executing a player policy.

Housing, adjacency, era, resource revelation, city production, tile ownership, continental distinctions and the rest of the base simulator remain approximations. Partial traits do not establish full civilization, leader, district, action or turn equivalence. All unlisted abilities remain unsupported unless separately described in [civilizations.md](civilizations.md) or another implemented subsystem.

Public reference entry points: [Civilopedia civilization and leader catalog](https://www.civilopedia.net/en-US/gathering-storm/civilizations/), [Māori](https://www.civilopedia.net/en-US/gathering-storm/civilizations/civilization_maori/), [Lady Six Sky](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_lady_six_sky/), [Victoria, Age of Steam](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_victoria_alt/). Values are independently implemented from public ability descriptions and memory, with the explicit boundaries above.

`tests/civilization_traits.rs` checks actual queries for different owners, unique adjacency families, pillaging, mountain work, civic scaling, Maya housing/distance, Victoria's completed buildings, Peter's equal-count disjoint research, and a live Kupe founding action plus snapshot roundtrip. These are synthetic simulator regressions, not game parity checks.

The same contextual boundary also executes three unique infrastructure rules, including their placement checks:

| Infrastructure | Executable behavior | Limits |
|---|---|---|
| Marae | +1 culture/+1 faith on city tiles with passable features; +1 tourism per such tile after Flight; disabled when its district is pillaged | Natural wonders are not represented; harvesting/Great Writer restrictions remain Māori-wide gaps |
| Chemamull | Breathtaking appeal required to build; +1 base production; culture equals the whole-number floor of 75% of current appeal; equal tourism after Flight | Uses stored simulator appeal; no native appeal parity |
| Open-Air Museum | One per city, including a pillaged existing museum; +2 city loyalty; +2 culture and tourism per distinct Grassland/Plains/Desert/Tundra/Snow terrain hosting one of the owner's city centers | Uses current owner city-center terrain; broader continental/loyalty simulation is approximate |

These tile tourism effects include owned unworked tiles and are recomputed from current feature, building, appeal and empire terrain state. Pillaged improvements provide no ability yields, tourism or loyalty. Infrastructure effects survive capture through actual building/improvement ownership rather than requiring the constructing civilization's identity.

## Semantic history and explicit civilization decisions

Civilization effects now consume the canonical serialized `engine::GameEvent` queue. Founding, construction, research, kills, conquest, routes, movement, improvements, era changes and declarations enter the queue at authoritative engine transitions. Construction events identify production, purchase and grants, so Scythia's second trained unit and Ambiorix's training culture cannot accidentally trigger on purchases or free units. Per-player first-district, foreign trading-post reward and first-technology-era histories are serialized in `SystemsState.civilization`. Trading posts themselves live only in the trade subsystem. Permanent civilization route capacity is derived from recorded Golden Ages, first-settled foreign continents and retired Comandantes rather than a second capacity counter. Free promotions use the tactics counter, training experience modifiers live on the unit, and persistent unique combat/resource exemptions use typed ability state rather than invented promotion names.

The additional concrete consumers include Hammurabi's first-district buildings/envoys, Babylonian technology boosts, Cree's Pottery Trader, Scythian training copies, Ramses completion culture, Lincoln's Industrial Zone melee units, Acropolis envoys, Oppidum's Apprenticeship boost, first-city Kupe and nearby Maya Builders, Chinese wonder boosts, Kublai's foreign trading-post boosts, Sejong's first-era technology culture, Curtin/Bruce temporary production, movement/combat timers, Tomyris kill healing and Mapuche kill loyalty. Free units use the engine's shared constructor so their movement, charges, religion and other domain metadata follow the same initialization path.

External policies receive civilization commands for Aztec district rushing, Qin's ancient/classical wonder rushing, Unifier barbarian conversion, and charged unique infrastructure. Invalid identity, ownership, location, charge and placement conditions reject before mutation. Generated-only improvements remain unavailable through the ordinary Builder command; their charged unit action is the creation path. The ten Comandante identities have distinct retirement effects and explicit target choices, with a serialized global selection pool. Lijia uses typed continuous projects; Court Festival, Carnival and capital relocation use finite projects. Capital relocation to a captured city still requires resolving original-capital logical identity before that branch can be considered complete. Registration alone does not establish every surrounding mechanic.

Contextual queries additionally evaluate Ethiopia's improved-resource faith, Menelik's post-yield faith conversion, Arabia's foreign-converted-city science, Scotland's happiness bonuses, Pericles' suzerainty culture, Seondeok's governor promotions, Nzinga Mbande's continent distinction, Theodora's Holy Site culture, Khmer Aqueduct/farm effects, Nubian resource mines, many unique improvement adjacency/scaling rules, conditional combat strengths, international-route restrictions and purchase exceptions. Dynamic Appeal comes from the geography subsystem, including natural wonders; stored `Plot.appeal` is an additive modifier. Pillaged improvements do not provide conditional yields. These are independently authored approximate simulator rules; they do not establish exact Civ VI equivalence.

The current Gathering Storm Civilopedia descriptions were read directly for all 50 civilizations and leader/persona pages. Representative references: [Babylon](https://www.civilopedia.net/en-US/gathering-storm/civilizations/civilization_babylon_stk/), [Hammurabi](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_hammurabi/), [Ramses](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_ramses/), [Sejong](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_sejong/), [Khmer](https://www.civilopedia.net/en-US/gathering-storm/civilizations/civilization_khmer/), [Château](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_chateau/), [Hacienda](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_hacienda/), [Palgum](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_palgum/). The module uses the common approximate simulator economy, map, trade-route representation and combat model; it does not reproduce undisclosed game algorithms. Capture probability formulas remain a documented simulator approximation where public descriptions provide only a chance.

`tests/civilizations_complete.rs` adds focused synthetic scenarios for off-selection Babylon boosts, one-time first-district rewards, production/purchase causes, actual Builder charge spending, ownership reconciliation during conversion, pure post-yield conversion and diplomacy restrictions. Two additional cases exercise all ten Comandante retirement effects and pool exhaustion/snapshot continuation. The filename describes the ongoing feature area; it is not a full-roster completion certificate.
