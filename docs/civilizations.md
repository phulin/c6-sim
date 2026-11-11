# Official civilizations, leaders and unique content

This is an independently authored approximate simulator catalog, not an exact Civ VI implementation or an official database. It registers **50 civilizations**, **75 distinct leader/persona definitions**, and **77 civilization–leader selections**. Eleanor and Kublai each have two civilization choices. Base, expansion, New Frontier Pass and Leader Pass identities are selectable together in one approximate Gathering Storm-inspired profile; there is no DLC ownership filter or separately accurate base-game balance profile. Original pre-persona names are stable keys for the corresponding default persona, not extra historical variants.

A selectable identity is **registered**, not a mechanically complete civilization. Every definition has an explicit `unsupported` list. “Partial” below means a concrete gameplay consumer exists for the stated subset. “Unique only” means the civilization has typed, gated unique content but no implemented civilization-wide trait. No civilization or leader is claimed complete. Unit statistics are explicit approximate GS-era values; exact upkeep, strategic-resource quantities, upgrade exceptions, specialized combat abilities and acquisition triggers are not modeled by this catalog. Unique district costs use the simulator's fixed base-cost economy and do not claim the game's scaling formula.

Unique units/buildings/districts/improvements are gated by the selected identity. A replacement suppresses its generic base for that owner; other civilizations retain the generic item. Nonreplacement units remain additional choices. Building district prerequisites understand replacement families. Generated-only Comandante Generals and charged Roman Fort, Pā, Qhapaq Ñan and Feitoria infrastructure cannot become ordinary train/build actions. Their era event, retirement and charged unit commands are separate creation/use paths. Queen's Bibliotheque construction is being connected to the Government Plaza building chain; its work slots alone do not establish construction support. Ibrahim uses the typed Governor subsystem rather than an ordinary generic Governor.

Unique infrastructure supplies concrete base costs, yields, housing and amenities where available. Dedicated conditional rules are described below; most other special placement, regional effects and later research scaling remain unsupported. Improvement housing uses hundredths, including the half-housing from Hacienda, Outback Station and Polder. Seowon, Observatory, Hansa and Acropolis have dedicated bounded adjacency; other districts inherit ordinary adjacency until their special rules are implemented. Marae grants +1 culture/faith on worked passable feature tiles, including every passable natural-wonder tile, and +1 post-Flight tourism on all owned feature/natural-wonder tiles in its city, including unworked and impassable wonders. Its installed building effects control these bonuses, which stop when the Marae or its district is pillaged and follow the city after capture. Its zero maintenance, absent Great Work slots and absent building Great Writer points replace the Amphitheater benefits. Volcanic soil also grants these yields and tourism through disaster metadata; volcanoes grant tourism only. Ice is not represented by the simulator. Chemamull grants +1 production, floor(75% Appeal) culture, post-Flight tourism and requires Appeal 4+ to build. Open-Air Museum grants culture/tourism per distinct ordinary city-center terrain and +2 city loyalty, with one per city. Its terrain diversity records actual founding terrain for new games, retaining that history after conquest or city loss. Synthetic imported fixtures without this history use current owned-city terrain as an explicit fallback. Improvements currently use the simulator's terrain constraints, so official adjacency/spacing/river/appeal restrictions are incomplete. This is an exposed approximation, not exact legal-action equivalence.

Portugal's [Navigation School](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_navigation_school/) retains the University's 250 Production / 1000 Gold cost, 2 Gold maintenance, +4 Science, +1 Housing, one specialist slot and +1 Great Scientist point. It adds +1 Great Admiral point, +25% Production toward all sea-domain units (including carriers), and +1 Science per complete pair of city-owned Coast/Lake tiles, whether worked or not. Terrain science is separate from building Science, so building-only multipliers such as Rationalism do not multiply it; ordinary city-wide modifiers still apply. Naval Production joins the existing additive production-rate evaluator and does not reduce purchase costs. Building/district pillage or incomplete district construction disables these effects; a captured operational building follows its current city's owner. No power is required. Coast already represents both shallow sea and inland lake water in this simulator; Ocean does not count. Complete-pair truncation is the simulator's interpretation of the public description, not a native-validated rounding claim. `tests/navigation_school.rs` covers live science settlement, naval completion, purchasing, state restoration and pure queries.

Ordu inherits the Stable's production, housing, maintenance, General point, specialist slot, +10 strategic resource capacity, militaristic envoy building tier and cavalry/siege experience training. Produced and purchased light/heavy cavalry and the ranged-class Keshig receive a permanent +1 movement instruction; free unit grants do not acquire city training. Pillaged buildings, pillaged districts and unfinished districts do not train units. Existing instruction survives pillage, city capture, unit transfer, upgrades and formation merges (maximum movement instruction, never summed). This uses the simulator's approximate production and specialist systems. Public references: [Ordu Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_ordu/) and [Ordu Wiki](https://civilization.fandom.com/wiki/Ordu_%28Civ6%29).

The Cothon's installed district definition grants full recovery to resting sea-domain units on physically owned tiles in its current city's territory, at the next owner activation. Completed, unpillaged districts operate; capture transfers the benefit to the current owner without a Phoenician identity check. Ordinary strategic-resource/upkeep restrictions and explicit active-healing capabilities remain in force. Moving or attacking prevents this full-recovery bonus without an active-healing capability; land and embarked land units do not receive it. This uses the simulator's approximate ordinary recovery system. Public references: [Cothon Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/districts/district_cothon/) and [Combat Wiki healing](https://civilization.fandom.com/wiki/Combat_%28Civ6%29#Healing).

The Royal Navy Dockyard's installed district definition grants permanent +1 movement instruction to sea-domain units produced or purchased in its city, including Aircraft Carriers; land units do not qualify when embarked. Instruction survives pillage, capture, unit transfer, upgrades and formation merges (maximum, never summed). Generic free grants do not train; Victoria’s free naval unit from completing the Dockyard receives its movement instruction without city experience training. Completed, unpillaged Dockyards grant +4 loyalty per round when their physical city is on a different known continent from its current capital; the water district tile needs no continent. These effects follow the installed district after capture without an English identity check. Missing continent information gives no loyalty bonus. This uses the simulator's approximate production, capital relocation and loyalty systems. Public references: [Gathering Storm Dockyard Civilopedia](https://www.civilopedia.net/zh-CN/gathering-storm/districts/district_royal_navy_dockyard/), [Dockyard Wiki](https://civilization.fandom.com/wiki/Royal_Navy_Dockyard_%28Civ6%29) and [Loyalty Wiki](https://civilization.fandom.com/wiki/Loyalty_%28Civ6%29) and [England Gathering Storm guide](https://steamcommunity.com/sharedfiles/filedetails/?id=1905994186).

## Sources and profile

Roster and variant coverage follows the public [civilization list](https://civilization.fandom.com/wiki/Civilizations_%28Civ6%29), [leader list](https://civilization.fandom.com/wiki/Leaders_%28Civ6%29), and [Leader Pass](https://civilization.fandom.com/wiki/Civilization_VI:_Leader_Pass). Trait implementations use public Civilopedia/wiki descriptions: [Russia](https://civilization.fandom.com/wiki/Russian_%28Civ6%29), [China](https://civilization.fandom.com/wiki/Chinese_%28Civ6%29), [Trajan](https://www.civilopedia.net/en-US/rise-and-fall/civilizations/leader_trajan/), [Qin](https://civ6pedia.x0.com/GS/?l=en_US&p=LEADER_QIN), [Nubia](https://www.civilopedia.net/ru/gathering-storm/civilizations/civilization_nubia/), [Wilhelmina](https://civilization.fandom.com/wiki/Wilhelmina_%28Civ6%29), [Gaul](https://www.civilopedia.net/en-US/rise-and-fall/civilizations/civilization_gaul/), [Maya](https://www.civilopedia.net/en-US/rise-and-fall/civilizations/civilization_maya/), [Maori](https://www.civilopedia.net/en-US/gathering-storm/civilizations/civilization_maori/), [Chemamull](https://civilization.fandom.com/wiki/Chemamull_%28Civ6%29), and [Marae](https://civilization.fandom.com/wiki/Marae_%28Civ6%29). Unit/infrastructure references are the public Civilopedia and Civilization Wiki entries linked from those rosters. No original code, private reverse engineering material or proprietary binaries were consulted. Values initially authored from game knowledge remain approximate unless specifically verified; this document does not claim a full database transcription.

## Civilization coverage

All rows include their official unique content through the typed registry. “Partial” applies only to the explicitly stated trait subset.

| Civilization | Coverage | Trait subset / outstanding scope |
|---|---|---|
| America | Partial | Diplomatic slots convert to wildcard. Favor per wildcard slot remains unsupported. |
| Arabia | Unique only | The Last Prophet: free last Prophet; science from foreign followers; civilization-wide trait unsupported. |
| Australia | Partial | Coastal housing +3 and appeal-based district adjacency. Pasture culture bombs remain unsupported. |
| Aztec | Unique only | Legend of the Five Suns: Builder charges rush districts; civilization-wide trait unsupported. |
| Babylon | Unique only | Enuma Anu Enlil: Eurekas complete technologies; reduced science; civilization-wide trait unsupported. |
| Brazil | Partial | Rainforest district adjacency. Rainforest appeal remains unsupported. |
| Byzantium | Unique only | Taxis: holy-city combat bonuses, religion spread on kills, Prophet points; civilization-wide trait unsupported. |
| Canada | Partial | War restrictions, tourism favor and [completion reward favor](canada-rewards.md). Medal and defense eligibility follow the documented profile. |
| China | Partial | Eureka/Inspirations cover 50% (GS baseline 40% + 10%). Wonder-triggered boosts remain unsupported. |
| Cree | Unique only | Nihithaw: trade capacity and Trader at Pottery; trader tile acquisition; civilization-wide trait unsupported. |
| Egypt | Partial | River-adjacent district/wonder production +15%. Flood immunity remains unsupported. |
| England | Unique only | Workshop of the World: resource accumulation, engineer charges/production, powered building yields; civilization-wide trait unsupported. |
| Ethiopia | Unique only | Aksumite Legacy: resource faith, international trade faith and faith archaeology; civilization-wide trait unsupported. |
| France | Partial | Medieval/Renaissance/Industrial wonder production +20%. Wonder tourism remains unsupported. |
| Gaul | Partial | Mines +1 culture. Culture bombs and special district rules remain unsupported. |
| Georgia | Partial | Defensive building production +50%. Era dedication effects remain unsupported. |
| Germany | Partial | Extra specialty district and Hansa adjacency within simulator district representation. |
| Gran Colombia | Partial | All units +1 movement. Free promotions without consuming movement remain unsupported. |
| Greece | Partial | Wildcard policy slot and Acropolis adjacency within simulator district representation. |
| Hungary | Unique only | Pearl of the Danube: district/building production across rivers; civilization-wide trait unsupported. |
| Inca | Partial | Work mountains; mountain production and Terrace Farm food adjacency. Era scaling and tunnel creation remain gaps. |
| India | Partial | Missionaries gain two spread charges. Other Dharma effects remain unsupported. |
| Indonesia | Partial | Coastal district adjacency. Coastal Entertainment Complex amenities remain unsupported. |
| Japan | Partial | Major district adjacency within the simulator ordinary adjacency model. |
| Khmer | Unique only | Grand Barays: river Holy Site yields/housing and Aqueduct amenities/faith; civilization-wide trait unsupported. |
| Kongo | Partial | Nkisi relic/artifact/sculpture yields including Faith, themed work multipliers, Great Person points and extra Palace slots. Shared work, religion and economy models remain approximate. |
| Korea | Partial | Seowon fixed adjacency with adjacent district penalties; nearby farm food/mine science. |
| Macedon | Unique only | Hellenistic Fusion: conquest Eurekas/Inspirations and wonder-city healing; civilization-wide trait unsupported. |
| Mali | Partial | Adjacent desert city food/faith; mine -1 production/+4 gold; unit/building production -30%. Faith building purchase remains unsupported. |
| Maori | Partial | Fishing Boats +1 food; unimproved Woods/Rainforest production +1. Ocean start, technologies, embarkation, later scaling and restrictions remain unsupported. |
| Mapuche | Unique only | Toqui: Governor yields/experience/loyalty and combat against Golden Ages; civilization-wide trait unsupported. |
| Maya | Partial | Farm gold/housing, no freshwater/coastal housing premiums, luxury-adjacent amenities and Observatory adjacency. Farm production beside Observatory remains unsupported. |
| Mongolia | Unique only | Ortoo: trading posts, visibility and diplomatic visibility combat bonus; civilization-wide trait unsupported. |
| Netherlands | Partial | River district adjacency +2; [Harbor completion culture bombs and +50% Dam/Flood Barrier production](dutch-rivers.md). Shared territory, river and production models remain approximate. |
| Norway | Unique only | Knarr: early ocean access, embarkation costs, neutral-territory naval healing; civilization-wide trait unsupported. |
| Nubia | Partial | Ranged-unit production +30%. Ranged experience and resource-specific mine yields remain unsupported. |
| Ottoman | Partial | Siege production/strength, [conquest population preservation and recurring foreign-founded-city amenity/loyalty](ottoman-conquest.md). Shared combat, occupation and city models remain approximate. |
| Persia | Partial | Domestic routes gain +2 gold/+1 culture. Capacity and road changes remain unsupported. |
| Phoenicia | Unique only | Mediterranean Colonies: Writing Eureka; coastal same-continent loyalty; Settler embarkation; civilization-wide trait unsupported. |
| Poland | Partial | Military-to-wildcard conversion and Encampment/Fort culture bombs use the approximate shared production/ownership model. |
| Portugal | Partial | Enhanced international routes, coastal destination restrictions and trader embarkation, Navigation School and [Nau-built Feitoria economics/access/capture](feitoria.md). Shared trade and lifecycle models retain documented profiles. |
| Rome | Unique only | All Roads Lead to Rome: free roads/trading posts and domestic route gold; civilization-wide trait unsupported. |
| Russia | Partial | Five extra founded tiles; tundra +1 production/+1 faith. Tile selection is deterministic simulator ordering; blizzard rules remain unsupported. |
| Scotland | Unique only | Scottish Enlightenment: happy/ecstatic yields and Great Person points; civilization-wide trait unsupported. |
| Scythia | Unique only | People of the Steppe: double light cavalry and Saka Horse Archer production; civilization-wide trait unsupported. |
| Spain | Partial | All routes +3 gold/+2 faith/+1 production. Intercontinental multiplier and other Treasure Fleet effects remain unsupported. |
| Sumeria | Unique only | Epic Quest: tribal-village rewards from outposts; discounted levies; civilization-wide trait unsupported. |
| Sweden | Unique only | Nobel Prize: Great Person favor, university/factory points and Nobel competitions; civilization-wide trait unsupported. |
| Vietnam | Partial | Building yields from district feature. District placement restrictions and early Woods planting remain unsupported. |
| Zulu | Partial | Garrison loyalty and [capture-triggered formation upgrades](zulu-capture.md), alongside direct Ikanda formation training. Formation/civic behavior follows the documented profile. |

## Leader and persona coverage

Leader “Registered” rows still use their civilization’s available mechanics and content, but their personal trait is unsupported. Every unsupported trait is named in the typed definition.

| Leader/persona | Civilizations | Coverage | Personal trait scope |
|---|---|---|---|
| Teddy Roosevelt (Bull Moose) | america | Partial | Breathtaking tiles gain mountain-adjacent science/Woods-adjacent culture. Natural/Wonder alternatives and National Park appeal remain unsupported. |
| Teddy Roosevelt (Rough Rider) | america | Registered | Roosevelt Corollary: home-continent strength, envoys and Rough Rider; unsupported. |
| Abraham Lincoln | america | Registered | Emancipation Proclamation: Industrial Zone loyalty and free melee units; plantation loyalty penalty; unsupported. |
| Saladin (Vizier) | arabia | Registered | Righteousness of the Faith: discounted worship buildings and their city yield bonuses; unsupported. |
| Saladin (Sultan) | arabia | Registered | The Victorious: doubled flanking/support bonuses; unsupported. |
| John Curtin | australia | Registered | Citadel of Civilization: temporary production after war declaration or liberation; unsupported. |
| Montezuma | aztec | Registered | Gifts for the Tlatoani: luxury amenities and combat strength; unsupported. |
| Hammurabi | babylon | Registered | Ninu Ilu Sirum: first district buildings and first district envoy; unsupported. |
| Pedro II | brazil | Registered | Magnanimous: Great Person point refund; unsupported. |
| Basil II | byzantium | Registered | Porphyrogennetos: cavalry wall damage and Tagma; unsupported. |
| Theodora | byzantium | Registered | Metanoia: Holy Site culture, farms and Hippodrome/Holy Site faith adjacency; unsupported. |
| Wilfrid Laurier | canada | Partial | Tundra improvement food/production bonuses. Snow effects, farm placement, resource accumulation and tile discounts remain unsupported. |
| Qin Shi Huang (Mandate of Heaven) | china | Partial | Builders +1 charge, existing ancient/classical wonder rushing, and [Canals at Masonry](qin-canals.md). Shared construction and custom prerequisites retain documented profiles. |
| Qin Shi Huang (Unifier) | china | Registered | Thirty-Six Stratagems: convert adjacent barbarians by sacrificing melee units; unsupported. |
| Kublai Khan | china, mongolia | Partial | Economic policy slot; trading-post boosts remain unsupported. |
| Yongle | china | Partial | Population 10+ city yields and externally selected continuous Food/Faith/Gold Lijia projects; shared economy remains approximate. |
| Wu Zetian | china | Registered | Manual of Entrapment: spy level, free spy and successful-mission science/culture; unsupported. |
| Poundmaker | cree | Partial | [Bilateral Camp/Pasture trade yields](bilateral-trade.md); surrounding alliance and route mechanics use the simulator profile. |
| Cleopatra (Egyptian) | egypt | Partial | Outgoing international +4 Gold and [incoming sender Food/recipient Gold](bilateral-trade.md); alliance behavior remains separately bounded. |
| Cleopatra (Ptolemaic) | egypt | Registered | Arrival of Hapi: floodplain resource food/culture and appeal; unsupported. |
| Ramses II | egypt | Registered | Abu Simbel: culture from completed buildings and wonders; unsupported. |
| Victoria (Age of Empire) | england | Registered | Pax Britannica: off-continent first-city units/capacity and Royal Navy Dockyard units; unsupported. |
| Victoria (Age of Steam) | england | Partial | Strategic-resource tile production +2 and city production per Industrial Zone building. Other production interactions follow the simulator economy. |
| Elizabeth I | england | Registered | Drake's Legacy: Admiral route capacity, city-state trade gold and privateer pillage yields; unsupported. |
| Eleanor of Aquitaine | england, france | Partial | [Court of Love](eleanor.md): live Great Work loyalty pressure and typed external peaceful accession. Pressure ties, alliances and response timing follow the documented profile. |
| Menelik II | ethiopia | Registered | Council of Ministers: hills city faith conversion to science/culture and hills combat; unsupported. |
| Catherine de Medici (Black Queen) | france | Registered | Catherine's Flying Squadron: diplomatic visibility and spy bonuses; unsupported. |
| Catherine de Medici (Magnificence) | france | Registered | Catherine's Magnificences: luxury culture and Court Festival project; unsupported. |
| Ambiorix | gaul | Registered | King of the Eburones: culture from unit training and adjacent-unit combat strength; unsupported. |
| Tamar | georgia | Partial | 50% defeated combat strength as faith; religious envoys unsupported. |
| Frederick Barbarossa | germany | Partial | Military policy slot; city-state combat remains unsupported. |
| Ludwig II | germany | Registered | Swan King: unfinished wonder culture and early culture-adjacency tourism; unsupported. |
| Simon Bolivar | gran_colombia | Registered | Campana Admirable: Comandante General each era; unsupported. |
| Pericles | greece | Registered | Surrounded by Glory: culture per suzerained city-state; unsupported. |
| Gorgo | greece | Partial | 50% defeated combat strength as culture; military policy strength unsupported. |
| Matthias Corvinus | hungary | Registered | Raven King: levy movement/strength/upgrades/envoys and Black Army; unsupported. |
| Pachacuti | inca | Partial | Domestic route food per origin mountain. Mountain tunnel creation remains unsupported. |
| Gandhi | india | Registered | Satyagraha: faith from peaceful religious civilizations and enemy war weariness; unsupported. |
| Chandragupta | india | Registered | Arthashastra: early territorial wars and temporary combat/movement; unsupported. |
| Gitarja | indonesia | Partial | Coastal cities +2 faith, naval Faith-purchase eligibility and [zero-cost religious shore transitions](gitarja-shore.md). Shared purchase, movement and positive-budget eligibility retain documented profiles. |
| Hojo Tokimune | japan | Partial | Encampment/Holy Site/Theater Square +100% production; other Divine Wind effects unsupported. |
| Tokugawa | japan | Registered | Bakuhan: domestic trade yields, international penalties, isolation tourism and capital loyalty; unsupported. |
| Jayavarman VII | khmer | Registered | Monasteries of the King: Holy Site food/housing; river food and culture bombs; unsupported. |
| Mvemba a Nzinga | kongo | Partial | Religion restrictions and majority-faith consumers; [completed-district Apostles](mvemba.md) use local faith and retained blocked grants. This does not certify every Religious Convert belief interaction. |
| Nzinga Mbande | kongo | Registered | Queen of Ndongo and Matamba: home-continent yields and other-continent penalty; unsupported. |
| Seondeok | korea | Registered | Hwarang: Governor promotion science/culture; unsupported. |
| Sejong | korea | Registered | Hangul: culture upon first technology of each era; unsupported. |
| Alexander | macedon | Registered | To the World's End: no war weariness, military science and Hetairoi; unsupported. |
| Mansa Musa | mali | Partial | International route gold per origin flat desert. Golden Age capacity remains unsupported. |
| Sundiata Keita | mali | Registered | Sogolon: gold Great Person discounts and writing gold/production; unsupported. |
| Kupe | maori | Partial | Deterministic embarked ocean start with reachable land, pre-founding science/culture, first-city population 2 and Builder, capital housing +3/amenity +1. Approximate setup falls back to the balanced land start when no eligible ocean is available. |
| Lautaro | mapuche | Registered | Swift Hawk: combat-kill loyalty damage and free-city combat bonus; unsupported. |
| Lady Six Sky | maya | Partial | Noncapital city yields +10% within six tiles, -15% farther away. Nearby Builder and combat bonuses remain unsupported. |
| Genghis Khan | mongolia | Partial | Light/heavy cavalry +3 strength; Keshig cavalry bonus and capture unsupported. |
| Wilhelmina | netherlands | Partial | Outgoing and [incoming foreign-route Culture](bilateral-trade.md), plus existing domestic-route loyalty; shared route/loyalty models remain approximate. |
| Harald Hardrada (Konge) | norway | Partial | Naval melee production +50%; raids and Longship special effects unsupported. |
| Harald Hardrada (Varangian) | norway | Registered | Varangian Guard: discounted levies and levy-kill yields; unsupported. |
| Amanitore | nubia | Partial | All district production +20%; adjacent Pyramid extra +20% unsupported. |
| Suleiman (Kanuni) | ottoman | Registered | Grand Vizier: Ibrahim Governor and Janissary; unsupported. |
| Suleiman (Muhtesem) | ottoman | Registered | The Magnificent: Golden Age science/culture and non-Golden combat bonus; unsupported. |
| Cyrus | persia | Partial | Surprise War movement trigger, Formal War declaration/conquest penalty interpretation and occupied-city loyalty. Shared occupation, grievances and timing remain approximate. |
| Nader Shah | persia | Registered | Sword of Persia: full-health combat and conquered-city domestic route yields; unsupported. |
| Dido | phoenicia | Partial | [Move Capital](capital-identity.md) moves the Palace and an owned domination claim. The Government Plaza adds district production; [completed Plaza and compatible installed buildings each add trade capacity](dido-capacity.md). |
| Jadwiga | poland | Partial | Lithuanian Union: foreign cities losing territory to culture bombs adopt Poland’s founded faith; Holy Site district adjacency and relic yields. Religion/ownership remain approximate. |
| Joao III | portugal | Registered | Porta do Cerco: sight, city-state open borders and meet-civilization trade capacity; unsupported. |
| Trajan | rome | Partial | Free Monument in founded cities (ancient-start scope). |
| Julius Caesar | rome | Registered | Veni, Vidi, Vici: city/outpost gold, barbarian experience and combat; unsupported. |
| Peter | russia | Partial | International trade science/culture per three technologies/civics the partner leads. Uses current counts at route establishment. |
| Robert the Bruce | scotland | Registered | Bannockburn: liberation-war timing and temporary production/movement; unsupported. |
| Tomyris | scythia | Registered | Killer of Cyrus: combat against wounded units and kill healing; unsupported. |
| Philip II | spain | Registered | El Escorial: Inquisitor charges, inquisition strength and combat against other religions; unsupported. |
| Gilgamesh | sumeria | Partial | [Enkidu](enkidu.md): common-war alliance progress, recipient-specific combat XP/plunder, allied-enemy strength and declaration exception. Source ambiguities and modifier layering follow the documented profile. |
| Kristina | sweden | Registered | Minerva of the North: automatic theming and Queen's Bibliotheque; unsupported. |
| Ba Trieu | vietnam | Registered | Drive Out the Aggressors: feature combat/movement doubled in own territory; unsupported. |
| Shaka | zulu | Registered | Amabutho: earlier corps/armies and stronger formations; unsupported. |

## Validation

`tests/catalog_roster.rs` verifies official identity/variant counts, compatible defaults, concrete unique definitions, scoped replacement availability, generated-only construction rejection and fixed-point representative traits. `tests/civilization.rs` exercises the runtime trait hooks and Trajan founding; contextual trait tests cover the additional public-Civilopedia-based rules. The stock content closure test verifies every research, building, district, resource and upgrade reference after assembling domain supplements. These tests establish simulator consistency, not native game parity.


Maryannu and Berserker now use installed [conditional starting movement](start-movement.md)
capabilities rather than permanent movement modifiers. Their open-terrain and
enemy-territory grants, historical budgets and acquisition timing follow the
documented simulator profile; this does not establish every unique-unit ability.
