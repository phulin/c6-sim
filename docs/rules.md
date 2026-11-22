# Stock rules catalog

This is an independently written, approximate Civilization VI-inspired catalog for
`c6-sim`. It is not extracted from the game, an exact reproduction of an official
rules database, or evidence of original-engine parity.
The assembled source is ordinary editable Rust data: `src/content.rs` installs
`standard_rules`, civilization/leader definitions and domain supplements. Callers
can replace or edit definitions before constructing a simulator.

Definitions use stable lowercase `snake_case` string IDs. Display names are
presentation strings, never identity. Research prerequisite lists require **all**
listed entries. Building definitions can additionally accept any one of a listed
set of prerequisites and declare mutually exclusive alternatives. Unlock
requirements are carried on the unlocked definition, so
consumers should inspect its technology and civic requirements rather than
maintaining a second unlock list.

Construct the catalog with `content::stock_ruleset()` or `Ruleset::stock()`.
Named rule tables use `BTreeMap<String, Definition>` and support direct lookup, for
example `rules.units.get("warrior")` and
`rules.projects.get("launch_exoplanet_expedition")`. Construction has no I/O or
random draws and returns owned definitions; callers can edit them before play.
The stock identity is `c6-sim-stock-v1`.

Use the definition's typed effects for domain-specific rules, such as tile
yields from wonders, unit support auras, or policies for particular build orders.
Custom definitions can also use the [supported legacy modifier targets and effects](query-model.md#legacy-modifier-admission).

Policy definitions store their slot, research requirements, eligibility and typed
effects in `Ruleset.policies`. Eligibility includes era and age limits, government
requirements, obsolescence links and government legacy unlocks. Change the installed
definition to customize either admission or behavior, including under an existing
stock key. Policy-aware queries take the supplied Ruleset. Serialized definitions
include their eligibility and effects, including unit upgrade discounts. Ruleset JSON
from before these fields must be updated before loading. Snapshots also fingerprint these definitions and require
the current policy mechanics revision.

The stock catalog registers 13 ordinary government identities, including all
three [tier-four governments](tier4-governments.md). Their immutable ability
records and generic modifiers feed existing gameplay calculations. These
now include [ordinary Tier 1–3 active clauses](ordinary-governments.md), current slots
and bounded legacy corrections. [Plaza lifecycle](government-plaza-lifecycle.md)
uses tier-matched adoption history and shared ownership-change teardown.
[Political configuration](policy-configuration.md) supplies complete eligible
loadouts, external repair and paid/free quotes. Its configurable progression price
is provisional; this is not complete official government support.
[Government-return anarchy](government-switching.md) has persistent adoption
history, benefit/income suppression and an explicit owner-settlement timing
profile; its repeat/speed formula remains approximate.

The current assembled profile includes 77 technologies and 61 civics. It registers
50 civilizations, 75 leader/persona definitions and 77 compatible selections;
the culture roster contains 202 named Great People with partial ability coverage,
and religion exposes 45 selectable effect-backed beliefs. These are catalog
counts, not completion or accuracy metrics. The original compact baseline's
55 technologies, 46 civics and associated definition counts are historical and
do not describe the assembled stock profile.

See [ordinary Gathering Storm definitions](standard-rules.md),
[civilizations and unique content](civilizations.md),
[contextual civilization/leader traits](civilization-traits.md),
[Great People and culture](culture.md), and [selectable religion beliefs](religion.md)
for current content and explicit unsupported branches.

Yields and monetary/research/production costs use hundredths: warrior production
cost `4000` means 40 production. Movement definitions use whole points; runtime
movement budgets and costs use exact quarters. Strength, housing, amenities,
population, charges and percentage modifiers use whole integers. City-center minimum tile
yields and freshwater housing are derived by the city query, so the city-center
district definition contributes zero additional base yield or housing.

The catalog supplies a progression across Ancient through Future eras. Ordinary
research, units, districts, building chains, improvements, resources, governments,
policies, wonders, beliefs and space projects coexist with civilization-specific
replacements and domain content. Public-source catalog facts and executable
mechanics have different coverage: a familiar name never establishes every
placement rule, passive modifier or special action.

The [standard-rules profile](standard-rules.md) documents sourced research costs,
direct prerequisites, building alternatives/exclusions, districts and ordinary
improvement research yields. [Future research](future-layout.md) uses a generated,
persisted per-game layout under the documented sampling profile.
[Research triggers](research-boosts.md) add typed, executable conditions and
persistent event history, including current geography and the
[ordinary alliance, casus-belli and Rock Band consumers](ordinary-boosts.md).
Each trigger still requires an implemented gameplay consumer; catalog metadata
alone does not establish support.
Policies, wonders and unique abilities still have partial modifier coverage.

The executable domain boundaries are described in [coverage](coverage.md), with
separate documentation for [city economy](city-economy.md), [tactics](tactics.md),
[air and nuclear operations](air.md), [diplomacy and loyalty](diplomacy.md),
[environment and eras](environment.md), [espionage](espionage.md) and
[Congress](congress.md). Their presence establishes supported simulator paths,
not complete official rules. Ordinary promotion trees have executable consumers,
with conditional effects bounded by the tactics profile. Official scenarios,
optional game modes and native save compatibility remain unsupported or incomplete.

## Public references

Public references were consulted on 2026-11-10 to check names and broad mechanic
relationships; no proprietary code, private reverse-engineering material or
original-engine runtime was used.

- [Civilization VI official manual](https://cdn.cloudflare.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf): research prerequisites, separate civic development, districts and policy governments.
- [Civilopedia: Rocketry](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_rocketry/): late research progression and space-era context.
- [Civilopedia: Science victory](https://www.civilopedia.net/en-US/standard-rules/concepts/victory_3/): space projects form an ordered victory progression. The simulator uses a single Mars colony followed by an exoplanet expedition rather than the base game's three Mars components.
- [Civilopedia: Policy types](https://www.civilopedia.net/en-US/standard-rules/concepts/govt_4/): military, economic, diplomatic and wildcard slots.
- [Civilization Wiki: technologies](https://civilization.fandom.com/wiki/List_of_technologies_in_Civ6), [projects](https://civilization.fandom.com/wiki/List_of_projects_in_Civ6), and [government](https://civilization.fandom.com/wiki/Government_%28Civ6%29): secondary cross-checks for catalog scope. Values here remain explicitly approximate.
