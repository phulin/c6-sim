# Tier 4 governments

This independent simulator implements an approximate ordinary Gathering Storm profile from public descriptions. It does not claim native parity or complete Civilization VI state/actions/turns.

| Government | Required civic (simulator key) | Military / economic / diplomatic / wildcard slots | Current abilities |
| --- | --- | --- | --- |
| Synthetic Technocracy | Optimization Imperative (`synthetic_technocracy`) | 1 / 3 / 1 / 5 | Three city Power; 30% project Production; minus 10% Tourism |
| Digital Democracy | Distributed Sovereignty (`digital_democracy`) | 1 / 1 / 3 / 5 | Two city Amenities; two Culture per specialty district; eligible units lose three Combat Strength |
| Corporate Libertarianism | Venture Politics (`corporate_libertarianism`) | 3 / 1 / 1 / 5 | Ten percent city Production for each Commercial Hub/Encampment; an additional strategic resource per extracting deposit; minus 10% Science |

`SetGovernment` requires the corresponding civic and clears the prior policy loadout. The abilities belong to the installed `GovernmentDef`; changing a definition, using it under a different key, or removing it changes the derived behavior. No extra award ledger, mutable bonus cache or RNG draw is involved. Rules serialization and snapshot fingerprints include the abilities.

Synthetic Technocracy modifies all selected city projects, including continuous yield processes and space projects, through the existing project Production pipeline. Its percentage adds to other project percentages before integer rounding. Unit/building/district/wonder production and purchase prices receive no Synthetic bonus. Switching governments preserves existing investments. The existing city power source remains separately classified from fuel, installations and demand; Biosphere still scales this source while retaining its existing Biosphere Tourism contribution as a separate government source. The derived `RenewableGeneration.synthetic_technocracy` query field is now named `government`, including for custom definitions; Game state is unchanged.

Digital Democracy uses the same operational specialty-district count as policy conditions and Culture effects: completed, unpillaged districts whose installed definition marks them specialty, including unique districts. Pillaged and unfinished districts do not count in this profile. Culture is in hundredths and enters the normal city yield, happiness and civic-research pipeline. Its combat adjustment affects ordinary land/naval/air combat classes; the public unit-abilities table excludes civilian/support/religious units, Giant Death Robots, Aircraft Carriers and Warrior Monks. City defense continues to use its existing base-unit-strength calculation, without this unit modifier.

Corporate Libertarianism counts each operational Commercial Hub and Encampment family in the owning city, including installed replacements. Their percentages add to normal city Production percentages and consequently feed all production orders and project processes. Science uses an installed player-scoped modifier in the [recurring empire Science calculation](babylon-traits.md); city-local Science remains separate. Strategic income uses the existing physical territory/deposit walk: +1 for each revealed, owned, unpillaged deposit connected by the correct improvement; duplicate resource types count once per deposit rather than once per type. Hidden deposits, wrong/pillaged improvements, imports, flat grants, luxury and bonus resources receive no extra income. The ordinary base income of deposits covered by a city/district/wonder remains available, but this profile gives them no improvement-specific bonus without an extracting improvement. This covered-site interpretation is explicit; public descriptions do not establish every native covered-site interaction. Income settles before unit resource upkeep and existing stockpile caps remain in force.

Own-government Tourism is combined additively with Computers and Environmentalism at the existing global-source step, with one integer rounding there, followed by existing rival-government, open-border and trade-route modifiers. Both ordinary and Kenzo Tange adjacency sources follow this flow. This stacking/rounding order, operational district filtering, and covered-deposit interpretation are the simulator's documented profile, not proof of native ordering or equivalence. [Government-return anarchy](government-switching.md) separately suppresses these active abilities while preserving chosen identity and earned legacy cards. Earlier-government and legacy details remain incomplete.

## Public references

Read 2026-11-11:

- [Synthetic Technocracy, GS Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/governments/government_synthetic_technocracy/)
- [Digital Democracy, GS Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/governments/government_digital_democracy/)
- [Corporate Libertarianism, GS Civilopedia (Spanish)](https://www.civilopedia.net/es/gathering-storm/governments/government_corporate_libertarianism/)
- [Corporate Libertarianism, Civilization Wiki](https://civilization.fandom.com/wiki/Corporate_Libertarianism_%28Civ6%29)
- [Resources, Civilization Wiki](https://civilization.fandom.com/wiki/Resource_%28Civ6%29): Gathering Storm accumulation is per physical source.
- [List of unit abilities, Civilization Wiki](https://civilization.fandom.com/wiki/List_of_unit_abilities_in_Civ6): Digital Democracy eligibility exceptions.
- [Gathering Storm official manual](https://cdn.2kgames.com/manuals/civilization-vi/gathering_storm/2KGMKT_CIV6_Gathering_Storm_PC_Online_Manual_V7_US.pdf): confirms the three civic unlocks and qualitative tradeoffs, but lists nine policy slots (one fewer economic/diplomatic/military slot respectively). This implementation follows the current ten-slot Civilopedia entries above; the discrepancy does not establish patch/platform equality or relative binary age.
