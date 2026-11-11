# Research triggers

This is an approximate, public-documentation-based Gathering Storm trigger layer.
It is not original-engine parity or a complete Civ VI implementation. Every one
of the stock 77 technologies and 61 civics has a typed `Condition` returned by
`research_boosts::definitions`. No localized description is interpreted at runtime.
`input_requirements` identifies the authoritative domain or historical event needed;
`missing_references` reports missing content IDs for partial/custom rulesets.

The executable catalog covers unit ownership, exact unit-kind kills and barbarian
kills, city and empire population, different specialty districts, buildings,
improvements, improved resources, contacted civilizations/city-states, routes,
religion, alliances, inherent government slots, recruited great people, parks,
museum theming, mountain-adjacent universities, appeal and wonder completion eras.
Unique replacements follow `Ruleset.unique_content.replaces` irrespective of the
current civilization, including captured foreign infrastructure. Current counts
require owned, unpillaged infrastructure; this usability interpretation and
endpoint-count interpretation of construction requirements are simulation choices.
Historical triggers remain recorded after the builder dies or the object is lost.

`SystemsState.research_boosts` stores serializable per-player history. `record`
accepts typed events emitted after successful actions; `CombatKill` records both
actual unit kinds and attacker class. It does not roll RNG or select a policy.
Callers importing an endpoint must also supply relevant history; absent history is
zero and is never inferred from removed objects. `WonderCompleted` records both
the general completion and era-specific completion; do not additionally record
`WonderBuilt` for that same completion.

`eligible` is a pure query. `apply` credits each newly eligible unfinished item
through the same grant used by scripted Eureka and Inspiration rewards. Technology
keys precede civic keys and both use `BTreeMap` key order. Historical boost IDs
persist after completion. A boost may finish an item that already has enough work,
including an unselected item, and the engine never chooses a successor. The
[investment model](research-progress.md) defines era prices, boost credit, Babylon's
full Eureka and ordinary overflow.

Geography now enables Astrology from an actual natural-wonder discovery and Foreign
Trade from discovery of a second continent. Both use persistent typed discovery
history, including ocean-start first-continent handling. Rapid Deployment requires
actual construction of **one Aerodrome or Airstrip on a foreign continent**, relative
to the original capital's continent. `geography::on_event` records successful district
or improvement construction; simply owning/capturing an existing foreign airfield
does not qualify. The persistent construction record survives pillage, loss and
snapshot restoration. Three Airports or three distinct continents are not this
requirement. Geography state is an explicit input requirement for this condition.

Explicit unavailable ordinary conditions include Chemistry (level-two
alliance progression), Nationalism (the modeled diplomacy commands do not implement
the required casus belli) and Distributed Sovereignty (Rock Bands). Their real
requirements are not replaced with easier substitute actions. Animal Husbandry,
Mining, Pottery, Code of Laws and Ideology have no ordinary trigger. Future Tech,
Future Civic and the five late future civics have no ordinary trigger in this
catalog; the future layout itself remains fixed/approximate.

Rocketry, Nuclear Fission, Stealth Technology and Telecommunications require an
explicit great-person/spy reward rather than generic recruitment or an automatic
state threshold. The seven nonrepeatable future technologies similarly declare
external spy rewards; this does not implement the randomized future tree. Existing
culture and espionage reward paths retain their own legal selections and RNG.

Public sources (read 2026-11-10):

- [Civilopedia Gathering Storm technology tree](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_archery/) and [civic tree](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_diplomatic_service/): each linked entry exposes its boost requirement.
- [Public technology list](https://civilization.fandom.com/wiki/List_of_technologies_in_Civ6), [civic list](https://civilization.fandom.com/wiki/List_of_civics_in_Civ6), and [boost list](https://civilization.fandom.com/wiki/List_of_boosts_in_Civ6) distinguish expansion and historical requirements; no original-game files were consulted.
- Concrete later-game references: [Electricity: two Privateers](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_electricity/), [Advanced Flight: two Biplanes](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_advanced_flight/), [Combined Arms: three Armies/Armadas](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_combined_arms/), [Siege Tactics: two Trebuchets](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_siege_tactics/), [Replaceable Parts: three Line Infantry](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_replaceable_parts/).
- [Civil Engineering: seven different specialty districts](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_civil_engineering/), [Conservation: Breathtaking Neighborhood](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_conservation/), [Cultural Heritage: themed building](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_cultural_heritage/), [Professional Sports: two Entertainment Complexes](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_professional_sports/), [Environmentalism: two Solar Farms](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_environmentalism/), [Globalization: two Airports](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_globalization/).
- Geography-trigger references: [Astrology: find a natural wonder](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_astrology/), [Foreign Trade: discover a second continent](https://civilization.fandom.com/wiki/Foreign_Trade_(Civ6)), and [Rapid Deployment: build an Aerodrome or Airstrip on a foreign continent](https://civilization.fandom.com/wiki/Rapid_Deployment_(Civ6)).
- [Distributed Sovereignty: Rock Band](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_digital_democracy/), [Venture Politics: Uranium mine](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_corporate_libertarianism/), [Optimization Imperative: Robotics](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_synthetic_technocracy/), [Near Future Governance: ten inherent slots](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_near_future_governance/).

Civilopedia/search copies can retain older expansion or patch text. The catalog
uses the current public two-Biplane/two-Privateer and Line Infantry/Trebuchet
requirements, with one Oil Power Plant for Advanced Ballistics, rather than older
three-unit/two-generic-Power-Plant descriptions. It makes no version-specific
original-engine acceptance claim.

Focused validation: `cargo test --test research_boosts --test geography`. Tests cover every declared
content reference, negative thresholds, history serialization, repeat suppression,
RNG preservation, captured replacements, pillage, cross-domain inputs, wonder eras,
and a public-engine resource-farm action which completes selected Irrigation and
removes an exhausted builder while retaining the historical trigger.


[Ordinary boost consumers](ordinary-boosts.md) now connect Chemistry to any
level-two alliance history, Nationalism to actual new qualifying aggressive
declarations, and the Distributed Sovereignty alias `digital_democracy` to current
Rock Band ownership. Proposals, refusals, defensive participation and repeated
commitments do not fabricate declaration history. [Future layout](future-layout.md)
uses its generated prices for credits and reveals boosted nodes; ordinary Future
civics have no ordinary Inspiration trigger. Exceptional external credits retain
the separately documented simulator semantics.
