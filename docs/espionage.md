# Espionage

The simulator supports the ordinary Gathering Storm mission roster, with modeled probabilities and bounded mission effects. External policies choose travel, assignments, operations, promotions, escape routes, and prisoner releases or exchanges. The resolver advances active work on the owner's turn. The Gathering Storm Civilopedia gives the mission durations, base odds, costs, and promotion cap. [Spy](https://www.civilopedia.net/en-US/gathering-storm/units/unit_spy/)

## Agents and timing

Spies cost 225 production and 4 gold per turn. Diplomatic Service unlocks training. Nationalism, Ideology, Cold War, Computers, and an operational Intelligence Agency increase capacity. Catherine (Black Queen) and Wu Zetian have their own early grant and capacity unlocks. Catherine's spies start at Agent with a pending promotion. Wu Zetian can purchase spies with Faith. She adds an offensive level and receives the target city's science, culture, and faith from before a successful operation's effects. Captured agents and queued spies count toward the limit. [Spies and Espionage](https://www.civilopedia.net/en-US/gathering-storm/concepts/diplo_5/) [Intelligence Agency](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_gov_spies/) [August 2023 leader update](https://store.2k.com/news/civ-vi-august-2023-update-includes-new-leader-abilities)

A Spy can travel to a known own city, non-allied major city, or peaceful city-state. The player chooses the destination. The simulator quotes the fastest known mode, breaking Standard-speed ties in the order Air, Road, Sea, Foot. A deployed Spy leaves from their assigned city. A Spy at home leaves from the city at their unit's plot if still owned. The capital or unit's plot serves as the fallback. [Spies and Espionage](https://www.civilopedia.net/en-US/gathering-storm/concepts/diplo_5/) [Espionage activity](https://civilization.fandom.com/wiki/Espionage_(Civ6)#Spy_Activity)

Standard-speed transport uses the following approximations. Distances count hexes and account for map wrap.

| Mode | Transport time and eligibility |
| --- | --- |
| Air | One turn if both cities have an operational Aerodrome that is owned or currently visible. |
| Road | One turn per ten steps, rounded up. Search up to fourteen steps along known intact roads and City Centers. |
| Sea | One turn per twelve route steps, rounded up. Search up to twenty-four steps through connected known water, counting the steps between each city and the water. The route starts in a known Ocean tile or a mapped Coast component connected to Ocean or larger than nine tiles. |
| Foot | One turn per six hexes of straight-line distance, rounded up and clamped to one through five turns. Foot is available for every eligible destination, including travel within the same city. |

Foreign establishment adds two Standard-speed turns. Disguise and the relevant Bodyguard of Lies dedication waive that period. Game speed scales and rounds up the transport time and the total time separately. The quote shows the difference as establishment time. The owner's view exposes the current estimates in `espionage.travel_quotes`, keyed by Spy and destination. Quotes use the owner's current observations and remembered map. Geography and infrastructure learned after departure affect future quotes. The committed assignment fixes the mode, arrival turn, and ready turn until completion, recall, or cancellation following a change in city control or host eligibility. Reconnaissance and mission choices become available once establishment finishes. Older saved assignments finish at their original due turn. [Disguise](https://www.civilopedia.net/en-US/gathering-storm/unitpromotions/promotion_spy_disguise/)

Counterspy can protect the city center or a district, and offensive missions use the Spy's reconnaissance. Missions end in a new decision and never repeat automatically. Game speed, active Machiavellianism, Linguist, and offensive Bodyguard of Lies modify mission time. Timing locks on assignment. [Linguist](https://www.civilopedia.net/en-US/gathering-storm/unitpromotions/promotion_spy_linguist/) [Machiavellianism](https://www.civilopedia.net/en-US/gathering-storm/governments/policy_machiavellianism/)

Gain Sources creates a network for that owner and city for 24 Standard-speed rounds. Listening Post grants one diplomatic visibility level, or two at Secret Agent or above, during the operation. Counterspy lasts 16 Standard-speed rounds and protects its position and adjacent districts. Surveillance covers the rest of the city and increases protection adjacent to the guard. Seduction increases effective counterspy level. Counterspy credit goes to the strongest covering agent when a detected opponent is captured or killed. A city control change cancels related assignments. [Gathering Storm manual](https://cdn.2kgames.com/manuals/civilization-vi/gathering_storm/2KGMKT_CIV6_Gathering_Storm_PC_Online_Manual_V7_US.pdf)

## Offensive effects

| Operation | Modeled effect |
| --- | --- |
| Siphon Funds | Transfer modeled gross city gold at resolution multiplied by the locked mission duration, limited by the defender's treasury and recipient balance capacity. |
| Steal Tech Boost | Pick a random eligible technology known by the defender and grant its Eureka through research. Nuclear Espionage adds a second eligible Eureka after an undetected success. |
| Great Work Heist | Move an eligible Theater Square work into a compatible vacant owned slot. Writing precedes art and artifacts, then music. |
| Disrupt Rocketry | Pillage the Spaceport. Dependent space projects stop gaining work and keep their existing investment for repair and resume. |
| Sabotage Production | Put the district's buildings into the existing pillaged-building inventory. Retain the district and existing production investments. |
| Breach Dam | Pillage the dam and run the existing river flood transition at severity two. |
| Recruit Partisans | Pillage the neighborhood and spawn up to a gameplay-RNG-selected two to four era-appropriate barbarian anti-cavalry units in available adjacent land. |
| Foment Unrest | Remove 20 loyalty plus 5 per rank from an eligible foreign major city. A major city reduced to zero loyalty enters the ordinary revolt transition immediately. |
| Neutralize Governor | Remove an established governor and block reassignment for seven Standard-speed rounds plus one per rank. The owner then chooses where to assign the recovered governor. |
| Fabricate Scandal | In a non-suzerained city-state, remove three actual envoys plus one per rank from its top rival by effective envoys, breaking ties by player ID. |

Siphoning approximates attributable district income using whole-city income at completion. Eureka and Great Work targets are chosen during resolution. City governor status, inventory, and research remain hidden from legality queries. An operation may fail if it rolls successfully and has no eligible effect. Zombie Defense operations require a separate mode. [Espionage mission reference](https://civilization.fandom.com/wiki/Espionage_(Civ6)) [Envoys](https://www.civilopedia.net/en-US/gathering-storm/concepts/citystates_4/)

## Security, escape, and observation

A public estimate uses the spy's base mission probability and own effective levels. For risk-bearing missions, the simulator adjusts the base by 12 points per level and clamps the result to 5–95%. Resolution additionally uses hidden defensive policy, Polygraph, Amani's Local Informants, a nearby operational Diplomatic Quarter, Consulate, and the strongest covering counterspy. Offensive levels include the appropriate specialist promotion, established sources, friendly Quartermaster, leader, active policy, Intelligence Agency, and applicable Espionage Pact effects. The Pact can also block new assignments. [Local Informants](https://www.civilopedia.net/en-US/gathering-storm/governors/governor_promotion_local_informants/) [Diplomatic Quarter](https://www.civilopedia.net/en-US/rise-and-fall/districts/district_diplomatic_quarter/)

A separate detection draw starts at 20% after success or 45% after failure, with 15 points per covering counterspy capped at three. Detection gives the owner a `SpyEscape` obligation, and a major defender records an incident for its external diplomacy decisions. The owner can choose foot, vehicle, boat, or air if the appropriate transport district is reconnoitered. Foot is always available. Standard-speed return times are four, three, two, or one round. Base escape probabilities are 80%, 65%, 60%, and 50%, respectively. Ace Driver adds 15 points. A failed escape in a major civilization results in capture below a roll of 95 or death otherwise. A failed city-state escape kills the agent in this model. Chancery applies its capture or kill science through research. A captive retains their stable unit and can be exchanged through diplomacy. [Ace Driver](https://www.civilopedia.net/en-US/gathering-storm/unitpromotions/promotion_spy_ace_driver/) [Chancery](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_chancery/)

Offensive success and credited interceptions advance a Spy toward three promotions. Each choice normally has three randomly sampled offers. Non-State Actors permits any remaining promotion while active. The ordinary offers are retained across policy changes and saves. Older schema 7 saves keep their already-open unrestricted promotion choices and move active sources into the city network on reconciliation. Outcomes, selections of random targets, and promotion offers use gameplay RNG. Estimates, validation, and observation consume no RNG. The policy view exposes owned agents, their district reconnaissance and promotion offers, applicable public prohibitions, and held prisoners. Undisclosed defenders and pursuit identities stay in authoritative state.


Travel discovery and command preparation share the route quote calculation. Engine execution consumes a prepared operation with the destination, host, and timing already resolved. Mission-start discovery and admission share the eligibility assessment, including the city-center district for Counterspy. A conditional option may be blocked by undisclosed city control changes. Visible changes to an established Spy's host suppress their mission choices.
