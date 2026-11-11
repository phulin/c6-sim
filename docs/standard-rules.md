# Ordinary Gathering Storm catalog

`standard_rules::install(&mut Ruleset)` replaces the compact baseline research
with editable public-source Gathering Storm definitions. It runs before the
civilization and domain supplements. The simulator remains approximate; catalog
facts do not establish complete Civilization VI behavior.

Research production/science/culture values use the simulator's hundredths unit.
Costs are Standard speed base costs, before era, difficulty, boost and other
adjustments. The installer does not implement eureka/inspiration trigger logic.

## Research profile and confidence

The Ancient through Information research costs and direct prerequisites are
transcribed from each **Gathering Storm** Civilopedia entry's Requirements panel,
including redundant direct prerequisites presented there. Confidence is high for
those displayed facts, with no claim about executable game versions. Sources were
consulted on 2026-11-10. Standard Rules and Rise and Fall tabs were not combined
with this profile. This includes the later ordinary NFP unit additions where the
Gathering Storm Civilopedia lists them; optional game modes are separate.

The actual GS Future Era technology/civic graph is randomized. Civilopedia omits
those randomized prerequisites. This simulator deliberately uses a **fixed future
graph**, defined in `src/standard_rules/research.rs`, to keep its research interface
playable and deterministic. Those fixed links are simulation choices, not sourced
GS prerequisites. Offworld Mission's fixed 2500 science base cost and its unique
link to Future Tech are documented by the public technology list. The Future
Civic graph is likewise a simulator choice and does not reproduce its repeatable
native behavior. No graph-size assertion is used as evidence of gameplay completion.

For API compatibility, IDs `wheel`, `drama_and_poetry`, `games_and_recreation`,
`enlightenment`, and `opera_and_ballet` spell the corresponding public display
names semantically. Legacy IDs `democracy`, `fascism`, and `communism` refer to the
**Suffrage**, **Totalitarianism**, and **Class Struggle** civics. Governments retain
their distinct government table entries; these are not extra research nodes.

Public references:

- [Civilopedia Gathering Storm technologies](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_pottery/)
- [Civilopedia Gathering Storm civics](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_code_of_laws/)
- [Civilopedia Military Tactics](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_military_tactics/)
- [Civilopedia Buttress](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_buttress/)
- [Civilopedia Games and Recreation](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_games_recreation/)
- [Public technology list and randomized Future Era explanation](https://civilization.fandom.com/wiki/List_of_technologies_in_Civ6)

Every research source can be addressed as `https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_ID/`
or `/civics/civic_ID/`; the few display/legacy ID translations above correspond to
`the_wheel`, `drama_poetry`, `games_recreation`, `the_enlightenment`, `opera_ballet`,
`suffrage`, `totalitarianism`, and `class_struggle` on that site.

## Ordinary units

`units.rs` records base production/purchase/maintenance costs, movement, melee,
ranged/bombard strength, range, technology/civic unlock, strategic resource type,
promotion class and ordinary upgrade successor from each GS Civilopedia unit page.
Intermediate GS/NFP units are retained in the upgrade chains; terminal units do
not acquire fabricated successors. For example:

- [Man-At-Arms](https://www.civilopedia.net/en-US/gathering-storm/units/unit_man_at_arms/)
- [Trebuchet](https://www.civilopedia.net/en-US/gathering-storm/units/unit_trebuchet/)
- [Line Infantry](https://www.civilopedia.net/en-US/gathering-storm/units/unit_line_infantry/)
- [Knight](https://www.civilopedia.net/en-US/gathering-storm/units/unit_knight/)
- [Rocket Artillery](https://www.civilopedia.net/en-US/gathering-storm/units/unit_rocket_artillery/)

Confidence is high for displayed base facts. Each entry's source is the same URL
pattern with its ID; `anti_tank_crew` uses `unit_at_crew`, and `anti_air_gun` uses
`unit_antiair_gun`. Religion and culture supplements provide their specialized
civilian units. The ordinary table does not copy civilization-specific units.

**Behavioral limits:** base sight is the existing simulator assumption of two;
idle Trader movement uses a two-point simulator catalog assumption, not a
verified Civilopedia stat. [Active routes](trade.md) advance one itinerary tile
per owner turn, independently of that manual movement budget and terrain.
Dynamic settler/builder cost scaling, resource quantities and upkeep, required
buildings/districts for units, class-specific movement/combat bonuses, naval cargo,
aircraft basing, military-engineer construction, anti-air interception, GDR
promotions, nuclear weapons and special support-unit effects are not established
by these rows. Their presence is base catalog coverage, not complete unit gameplay.
Melee/ranged/bombard channels are retained separately; general combat remains the
simulator's approximation. Base resource identity does not imply stockpile parity.

## Ordinary buildings

`buildings.rs` uses the displayed GS Standard speed base costs, maintenance,
unpowered flat yields, housing/amenities, unlocks, alternative prerequisite
buildings and mutual exclusions. Powered supplemental yields belong to the
independent environment system. This matters particularly for the research lab
(3 base science, 5 additionally powered), stock exchange (4 base gold, 7 powered),
and shopping mall (2 base gold, 2 powered). Citizen specialist yields are not
mistaken for unconditional building yields.

- [Research Lab](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_research_lab/)
- [Stock Exchange](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_stock_exchange/)
- [Shopping Mall](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_shopping_mall/)
- [Armory](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_armory/)
- [Broadcast Center](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_broadcast_center/)

Confidence is high for these displayed fields. The per-entry URL convention is
`/en-US/gathering-storm/buildings/building_ID/`, with mappings `ancient_walls` to
`walls`, `medieval_walls` to `castle`, `renaissance_walls` to `star_fort`,
`art_museum` to `museum_art`, `archaeological_museum` to `museum_artifact`,
`oil_power_plant` to `fossil_fuel_power_plant`, `nuclear_power_plant` to `power_plant`,
and `aquatic_center` to `aquatics_center`.

These ordinary rows omit optional-mode building alternatives (Alchemical Society,
Gilded Vault) rather than enabling those modes. Civilization unique replacement
handling is a separate system. Governor/government, religion, diplomatic-quarter,
Preserve and environmental supplements install their own extra definitions.

Building-specific effects such as regional six-tile coverage, specialist capacity,
monument's full-loyalty culture, water-mill resource food, shipyard adjacency
production, coal-plant adjacency production, lighthouse conditional housing,
trade-route capacity and wall tourism require their consuming systems; the table
alone establishes no such behavior. The compact baseline improvement, wonder and
policy mechanics remain approximate where their separate systems do not replace
them. This supplement does not claim completion of all ordinary content behavior.

## District cost/unlock facts

`districts.rs` supplies the standard GS district base costs and research gates,
including Shipbuilding/Buttress-era additions and ordinary NFP Preserve and
Diplomatic Quarter. Existing compact adjacency/housing definitions are retained
as simulator behavior. New districts use the same simulator population model.
Cost scaling/discounts, placement/adjacency details, empire-wide limits and
conditional housing are not established by this factual cost/unlock table.

- [Water Park](https://www.civilopedia.net/en-US/gathering-storm/districts/district_water_entertainment_complex/)
- [Dam](https://www.civilopedia.net/en-US/gathering-storm/districts/district_dam/)
- [Canal](https://www.civilopedia.net/en-US/gathering-storm/districts/district_canal/)
- [Preserve](https://www.civilopedia.net/en-US/gathering-storm/districts/district_preserve/)
- [Diplomatic Quarter](https://www.civilopedia.net/en-US/gathering-storm/districts/district_diplomatic_quarter/)

Other sources follow `/en-US/gathering-storm/districts/district_ID/`, with
`theater_square` using `theater` and `government_plaza` using `government`.

## Consumed ordinary improvement research yields

The tile-yield query consumes `standard_rules::improvement_yield_bonus` for
unpillaged ordinary improvements. Its additive stages follow the GS Civilopedia
Traits panel: mine (Apprenticeship, Industrialization, Smart Materials), quarry
(Gunpowder, Rocketry, Predictive Systems), pasture (Stirrups, Replaceable Parts,
Robotics), camp (Mercantilism, Synthetic Materials), plantation (Feudalism,
Scientific Theory, Globalization), fishing boats (Cartography, Plastics,
Colonialism), lumber mill (Steel, Cybernetics), and both oil improvements
(Predictive Systems). Each row stores its actual displayed yield type and amount.
Unique improvements do not inherit stages from an inferred ordinary replacement.

- [Mine](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_mine/)
- [Quarry](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_quarry/)
- [Pasture](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_pasture/)
- [Camp](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_camp/)
- [Plantation](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_plantation/)
- [Fishing Boats](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_fishing_boats/)
- [Lumber Mill](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_lumber_mill/)
- [Oil Well](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_oil_well/)
- [Offshore Oil Rig](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_offshore_oil_rig/)
- [Solar Farm](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_solar_farm/)

The installer also corrects these ordinary improvements' displayed base yields
and gates. This does not establish complete placement restrictions. Fractional
half-point improvement housing, Farm/unique-district/Seastead adjacency, feature
requirements, appeal changes, resource harvest and river-dependent effects remain
outside this helper. In particular the existing integer housing field still
cannot represent the displayed 0.5 housing faithfully.
