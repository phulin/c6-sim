# Seasteads

This independent approximate simulator installs the ordinary Gathering Storm
Seastead as a Builder improvement requiring Seasteads technology: +2 Food,
+2 Housing, +1 Production per adjacent operating Fishing Boats, and +1 Culture
and +1 Tourism per adjacent Reef. Fishing Boats reciprocally gain +1 Production
per adjacent operating Seastead. Seasteads require Coast or Ocean, reject Reefs,
and cannot border another Seastead, including a foreign or pillaged one.

The simulator has Coast/Ocean terrain and no distinct Lake terrain. Its existing
coarse water representation remains in use; this feature does not invent a lake
classifier. Resources remain in place under the existing generic improvement
construction rules; Seastead does not harvest resources or connect a resource
requiring another improvement. Public descriptions specify water terrain, without
a resource requirement. Resource coexistence follows that bounded simulator rule;
this is not a claim about every original-game resource/placement edge case.

Ordinary Builder readiness, ownership, charge consumption and movement exhaustion
apply. Placement and observation use the shared work assessment. A bounded local
constructibility permission may reflect hidden spacing blockers without exposing
their records, matching the simulator's founding-permission contract. Unknown
resource records remain redacted. A final charge
removes the Builder through the common lifecycle. Repair and removal retain the
ordinary explicit commands.

`ImprovementDef.adjacency_effects` owns bounded feature/improvement selectors,
yields and Tourism in hundredths. `ImprovementDef.tourism` supplies base Tourism.
Both support changed/custom definitions without hardcoded Seastead or Ski Resort
runtime keys. Effects use current board state and unique physical neighbors,
including wrapped boards. Improvement sources and recipients must be unpillaged improvements; route damage
(`Plot.pillaged`) does not disable these effects.
Reef features remain features even when an improvement on them is pillaged.
Neighbor ownership and whether citizens work either plot do not alter physical
adjacency. Tourism belongs to the current plot owner and does not require Flight
or a worked plot; city Tourism scopes it to that city's territory. Existing global
and per-target Tourism modifiers still apply downstream. Seaside Resort's existing
appeal-derived domain rule remains separate. Queries mutate no state or RNG.

Public references consulted 2026-11-11:

- [Civilopedia: Seastead](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_seastead/): Builder, technology, terrain, spacing and effects.
- [Civilization Wiki: Seastead](https://civilization.fandom.com/wiki/Seastead_(Civ6)): ordinary improvement and water placement.
- [Civilization Wiki: Housing](https://civilization.fandom.com/wiki/Housing_(Civ6)): two Housing and Reef exclusion.
- [Civilization Wiki: list of improvements](https://civilization.fandom.com/wiki/List_of_improvements_in_Civ6): reciprocal boat production and Reef Culture/Tourism.

Synthetic tests cover construction and rejection, observation choices, charge
exhaustion, live housing/yields/Tourism, ownership, pillage/repair/removal, custom
rules, serialization, wrapped neighbors and query purity. No proprietary source,
native execution or original-game parity is used or claimed. Wider terrain,
resource, yield modifiers and city assignment retain the simulator's approximations.
