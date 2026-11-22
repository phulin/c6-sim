# Diplomacy and trade

## Negotiated agreements

Policies submit typed offers and choose whether to accept, decline or withdraw. Terms can combine immediate transfers, Gold per turn, luxury leases, cities, Great Works, captive spies, missions, Open Borders, friendship, alliances, peace and Joint War. Submission checks public constraints and the proposer's assets. Acceptance checks both sides against current assets, applying the complete deal together or resolving it as unavailable. Offers expire and reserve no assets while pending.

Luxury leases follow connected domestic supply. Imported copies cannot be exported again. Losing a promised source can remove the remaining terms of the affected agreement. Earlier accepted agreements have priority when reduced supply cannot fund all leases.

Open Borders grants are directional. A major civilization's borders close when it completes Early Empire. Alliances grant shared access and develop benefits by type and level. War cancels incompatible agreements and Trade Routes and affects Grievances. The simulator expels units whose presence becomes unauthorized where the applicable transition requires it, using the nearest legal destination and stable ties. Durations, grievance totals and some alliance effects use simulator rules. [Gathering Storm Open Borders](https://www.civilopedia.net/en-US/gathering-storm/concepts/diplo_9/) · [Civilization VI manual](https://cdn.akamai.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf)

A major civilization records a conquest at capture and chooses the city's disposition separately. Choosing Keep sets occupation and charges its Grievances. Razing has its own Grievance charge, and liberation applies its own reduction. The simulator uses contact at the time of capture to determine who receives third-party Grievances when a city-state loses its last city. [Conquering a City](https://www.civilopedia.net/en-US/gathering-storm/concepts/combat_10/) · [Gathering Storm Grievances](https://www.civilopedia.net/en-US/gathering-storm/concepts/grievances/)

## Trade Routes

An idle Trader can transfer to another owned city or establish a route to a known eligible destination. Trader acquisition and new routes each check capacity. Foreign Trade and operating Market or Lighthouse families supply ordinary capacity, with at most one ordinary building contribution per city. Other installed effects can add capacity. A capacity bonus can use a completed structure or require it to be operating, according to its effect. Existing routes survive capacity loss.

The Trader follows a stored land and sea itinerary, builds roads on land, and returns at completion. Geography, technology, trading posts and current infrastructure constrain the path. A blocked segment or war with an endpoint can end the route early. Successful journeys establish trading posts. Renewal remains an external decision. The simulator uses deterministic routing and speed-scaled minimum durations. [Gathering Storm Trade Routes](https://www.civilopedia.net/en-US/gathering-storm/concepts/trade_1/) · [Trading Posts](https://www.civilopedia.net/en-US/gathering-storm/concepts/trade_4/)

Yields depend on current destination districts, terrain, trading posts, alliances and other live effects. Military units can target hostile traveling Traders for plunder when eligible. Hidden escorts or other protections can make a visible plunder option conditional. Route selection uses current permissions without revealing hidden city records or itineraries.

## City-states and governors

Governments generate Influence toward Envoys. Sending Envoys unlocks category bonuses, with replacements qualifying for the corresponding building family. The unique leader with at least three Envoys becomes Suzerain, unlocking the city-state's installed benefit and eligible levies. A levy temporarily transfers control and returns surviving units at expiry or loss of eligible relations. Conquest and liberation settle envoy, quest and diplomatic effects. [Civilization VI manual](https://cdn.akamai.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf)

City-state quests respond to actual events, such as clearing a particular outpost, obtaining a boost, training a unit or establishing a Trade Route. Success awards an Envoy and removes the quest. War can cancel a quest. Eligible peaceful World Era changes can open a new request after the previous one resolves. Detection of impossible objectives is partial.

A policy appoints, assigns and promotes governors. Assigned governors establish over time before their establishment-dependent abilities apply. Amani can serve in city-states and affects Envoys according to her promotions. Neutralization or reassignment changes the applicable effects. [Gathering Storm Governors](https://www.civilopedia.net/en-US/gathering-storm/concepts/governors_1/)

### Loyalty

Loyalty combines citizen pressure, age and capital weights, governors, occupation, Happiness, starvation, religion and active effects. City yields and growth decline as Loyalty falls. A city at zero can revolt and become a Free City. Pressure can produce a pending offer to join a major civilization, which that civilization's policy accepts or declines. A major civilization that has founded a city is eliminated when Loyalty takes its last city, along with any remaining units. The simulator sets pressure rounding, refusal and garrison rules. [Gathering Storm Loyalty](https://www.civilopedia.net/en-US/gathering-storm/concepts/loyalty_1/)

Once established, Victor's Garrison Commander gives +4 Loyalty per turn to his host and his player's other cities within nine tiles, and Amani's Emissary gives −2 Loyalty per turn to cities within nine tiles outside her player's empire, with her host city excluded even when she serves in a city-state. [Garrison Commander gameplay](https://www.reddit.com/r/civ/comments/qi1wyr/saw_a_discussion_on_here_a_couple_of_days_ago/) · [Emissary gameplay](https://www.reddit.com/r/civ/comments/ejz0n6/amani_emmisary_ability_while_in_city_state/)

## Espionage

Spies travel, establish networks, conduct offensive missions and counterspy. Installed mission effects cover theft, sabotage, partisans, governor disruption and other ordinary operations. Results depend on mission type, security, promotions, timing and the gameplay RNG. Discovery can require the owner to choose an escape method. Capture can make the spy available in a negotiated exchange. Observations expose one's own agent status and visible or disclosed mission facts. Travel, success rates and rewards follow the simulator's profiles. [Espionage implementation](../src/espionage.rs)

## World Congress

Ordinary sessions start in the Medieval World Era, with a speed-scaled cadence. External policies pick sides, targets, vote counts or abstention. The first vote is free and additional votes cost Diplomatic Favor. An unanswered required ballot blocks ending the player's turn. Sessions can span activations. Active resolutions alter real rules until expiry, including costs, yields, policy slots, pressure, diplomatic effects and eligibility. Matching a winning outcome and target can award a Diplomatic Victory Point. Modern sessions can vote to add or remove victory points. [World Congress reference](https://civilization.fandom.com/wiki/World_Congress_(Civ6))

Tied sides and targets use the highest percentage of available Diplomatic Favor spent, then the least Favor remaining. The simulator measures remaining Favor at session close before refunds and uses the lowest player ID for exact ties. [Gathering Storm FAQ](https://support.civilization.com/hc/en-us/articles/37663317924883-Civilization-VI-Gathering-Storm-FAQ) · [June 2019 patch notes](https://support.civilization.com/hc/en-us/articles/37662399287443-Patch-Notes-June-18-2019)

Special sessions support emergency sponsorship, voting and enrollment. Military, religious, city-state, betrayal, nuclear and aid emergencies use explicit objectives, deadlines and results. Scored competitions track enrolled players' contributions and award prizes by result. Prizes can include Favor, victory points, unlocks and other persistent effects. The simulator sets its own tie-breaking, contribution magnitudes and some reward details. See [competitions and prizes](../src/congress/competitions.rs) and [Diplomatic Victory](victory.md#diplomatic).

A Military Emergency opportunity requires the captor of a major civilization's city to lead an enabled victory condition when the city changes hands. The simulator requires an outright lead among living major civilizations. It compares held victory capitals, technologies researched before the first space milestone and then space milestones and expedition distance, visiting tourists, civilizations following the founded religion, Diplomatic Victory Points, or Score. [Gathering Storm Civilopedia on Emergencies](https://www.civilopedia.net/en-US/gathering-storm/concepts/emergency_alliances_1/)

After a Religious Spread converts a rival Holy City, the victim or an eligible participant may spend 30 Diplomatic Favor to request a Religious Emergency while the city follows the imposed religion. A third party must be a living major civilization that has met the victim, founded a different religion, and has neither Declared Friendship nor an Alliance with the target. [Gathering Storm Civilopedia on World Congress](https://www.civilopedia.net/en-US/gathering-storm/concepts/world_congress/) · [Rise and Fall manual](https://steamcdn-a.akamaihd.net/steam/apps/645402/manuals/CIV_VI_EXP_ONLINE_MANUAL_ENG.PDF)
