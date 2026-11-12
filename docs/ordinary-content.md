# Ordinary content rules

This module is an independently authored, approximate Gathering Storm simulation.
It uses public Civilopedia and Civilization Wiki descriptions. It does not use
original game code, reproduce its ordering or RNG, or establish native parity.

`ordinary_content::install_rules` runs after the ordinary base catalog and before
civilization replacements are derived. World wonder placement, ongoing effects
and completion grants are authored once and installed in the serializable
`Ruleset.wonders` definitions. Production, legality, and ordinary effect consumers
borrow the installed definition, including for stock identities. Religion and
Great People keep their existing state machines for queued religious units,
promotions, and engineer charges. Player choices remain external commands.
Authored wonder JSON uses `placement` for terrain, feature and coastal
requirements. The loader rejects the former standalone placement fields.

[National recurring city-state policy income](citystate-policy-income.md) documents
Raj, Merchant Confederation, Collective Activism and ISA allocation boundaries.

## Sources and profile

Sources were consulted on 2026-11-10 and 2026-11-11. Production, purchase costs, and yields use
Standard speed base numbers; simulator yield/currency amounts are hundredths.

- [Public GS Civilopedia policy roster](https://www.civilopedia.net/en-US/gathering-storm/governments/policy_raid/)
- [Public GS Civilopedia wonder roster](https://www.civilopedia.net/en-US/gathering-storm/wonders/building_pyramids/)
- [Public GS Civilopedia building roster](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_consulate/)
- [Policy list and expansion/mode distinctions](https://civilization.fandom.com/wiki/List_of_policy_cards_in_Civ6)
- [Wonder list and placement notes](https://civilization.fandom.com/wiki/List_of_wonders_in_Civ6)

Individual policy pages use `/en-US/gathering-storm/governments/policy_ID/`;
wonders use `/wonders/building_ID/`, and buildings use `/buildings/building_ID/`.
Display-name aliases in this simulator include `mausoleum_at_halicarnassus`
(`halicarnassus_mausoleum`), `statue_of_liberty` (`statue_liberty`),
`temple_of_artemis` (`temple_artemis`), and `university_of_sankore`
(`university_sankore`). The Civilopedia internal `nobel_prize` policy is displayed
as Science Foundations. `future_*` and `gov_*` policy keys preserve that site's
internal IDs; names show their public titles.

Civilopedia's current GS policy pages include Dramatic Ages descriptions even
when the ability differs from ordinary play. Ordinary dark-card definitions use
the Wiki's explicitly separated normal effects. In particular:

- [Monasticism](https://civilization.fandom.com/wiki/Monasticism_%28Civ6%29): culture penalty applies to every city.
- [Inquisition](https://civilization.fandom.com/wiki/Inquisition_%28Civ6%29): ordinary science penalty is 25%.
- [Isolationism](https://civilization.fandom.com/wiki/Isolationism_%28Civ6%29): domestic routes gain two food and production, without the Dramatic Ages gold.
- [Collectivism](https://civilization.fandom.com/wiki/Collectivism_%28Civ6%29): farm food and Industrial Zone adjacency, without the Dramatic Ages conversion.
- [Robber Barons](https://civilization.fandom.com/wiki/Robber_Barons_%28Civ6%29): Stock Exchange gold and Factory production are separate conditions.
- [Elite Forces](https://civilization.fandom.com/wiki/Elite_Forces_%28Civ6%29): Industrial through Future in GS, with two gold military upkeep.
- [Twilight Valor](https://civilization.fandom.com/wiki/Twilight_Valor_%28Civ6%29) and [Letters of Marque](https://civilization.fandom.com/wiki/Letters_of_Marque_%28Civ6%29) remain ordinary dark cards; Dramatic Ages removes them.

Dramatic Ages golden cards and its four extra dark cards remain inspectable
metadata. `policy_allowed` explicitly rejects them because this simulator has no
Dramatic Ages mode. They are not ordinary playable cards or completion evidence.


`PolicyRule::unsupported_reason` can reject a card with an incomplete runtime
effect or one unavailable in the stock profile. [Meritocracy catalog handling](gs-policy-catalog.md)
records the retained, ineligible base-game card. Eligible standard card definitions
have consumers in the simulator's implemented domains. Optional-mode admission is
tracked separately.

`policy_loadout`, `policy_slots`, and `policy_loadout_allowed` share one eligibility
and capacity rules. The owned `PolicyLoadoutView` contains current cards, slots,
card eligibility, maximum feasible fill, repair/effect-suspension state and distinct
government/policy quotes. Its action-space consumer represents changed complete
eligible loadouts. Dark-card ranges use the public world era. Unavailable cards
remain serialized pending external repair and stop producing fresh effects.
Structural overcapacity suspends all card benefits; valid underfull cards retain
eligible benefits. See [political configuration](policy-configuration.md) for the
complete-loadout, opportunity timing and provisional pricing profile.
Capital effects use the player's current capital identity.

[Colonial Offices and Colonial Taxes](colonial-policies.md) include their expansion
loyalty and whole-city production clauses alongside growth and gold. Both use the
current-seat continent profile; the linked profile documents conflicting public
capital wording and existing production composition.

The [Rationalism](https://civilization.fandom.com/wiki/Rationalism_%28Civ6%29)
family receives separate 50% bonuses for population 15 and effective district
adjacency four. These affect the relevant building yields. The Wiki policy list
also identifies After Action Reports' actual 50% experience effect as mislabeled
25% in the game text; this implementation uses 50%.

## Late-game policy effects

- Flower Power is a Dark Age wildcard from Atomic through Future. Its cost penalty
  doubles production and purchase prices for land units other than Rock Bands.
  Production investment and per-turn output use the existing production rules.
  Generic purchases apply the cost multiplier after price discounts, then round
  down to whole hundredths. Naturalist and religious-unit purchases apply it to
  their normal faith quote. A concert gives an extra copy of its base award to
  each living major at peace with the performer, including a peaceful host.
  [Gathering Storm June 2019 update](https://civilization.fandom.com/wiki/Civilization_VI_June_2019_Update)
- Twilight Valor is a Dark Age wildcard from Classical through Renaissance. It
  boosts melee attacks and recon attacks, with Warrior Monks excluded. The
  simulator applies its territory restriction to passive turn recovery.
  Immediate rewards such as promotion healing keep their own rules.
  [Twilight Valor](https://civilization.fandom.com/wiki/Twilight_Valor_%28Civ6%29)
- Native Conquest compares the two units' catalog eras. Victories over earlier-era
  units pay half the defender's strongest base combat strength in gold on Standard
  speed. The simulator scales that reward by game speed and credits it in
  hundredths.
  [Native Conquest](https://www.civilopedia.net/en-US/rise-and-fall/governments/policy_native_conquest/)
- Defense of the Motherland requires Communism and Class Struggle. Its production
  bonus covers support units from Modern through Information. Its home-territory
  immunity prevents new weariness from those battles. Propaganda, Martial Law
  and Fascist Legacy reduce new weariness in the ordinary combat model.
  [Defense of the Motherland](https://civilization.fandom.com/wiki/Defense_of_the_Motherland_%28Civ6%29)

## Runtime boundaries

Pure query helpers add city, building, plot, housing, amenity, growth, adjacency,
production, purchase and movement effects to the existing formulas. Policies have
empty legacy generic modifier lists, preventing route, production and adjacency
abilities from also becoming unconditional city bonuses. Building-yield policies
scale building output; citywide modifiers act at the city layer. Kilwa's
Industrial and Militaristic bonuses select construction and military-unit
production separately.

Regional effects measure from the actual wonder or district tile. Persistent
wonder effects follow the current city owner. Capture does not replay construction
grants. Destroyed-wonder historical claims remain separate from their live map
locations, so razing a wonder does not make it buildable again.

Canonical production facts resolve grants once: units, envoys, governor titles,
population/housing, treasury bonuses, research, and free promotion **choices**.
Free units retain `Grant` acquisition origin. Venetian Arsenal rewards production
rather than purchases or grants. If deployment is blocked, `PendingUnitGrant`
retains the reward in authoritative state and exposes it to its owner; activation
retries deployment. No reward disappears because a tile is occupied. Promotion,
research and policy choices are not silently filled by an AI.

Pyramids adds one charge to existing builders and to subsequent builders through
the unit factory. Per-unit grant provenance prevents repeating the existing-unit
grant. See [Pyramids](https://civilization.fandom.com/wiki/Pyramids_%28Civ6%29).
[Kotoku-in](https://www.civilopedia.net/en-US/gathering-storm/wonders/building_kotoku_in/)
adds 20% faith in its city and grants four Warrior Monks through the origin-aware
unit factory. Its monk grant requires a founded religion, an empire majority
religion, or a city majority religion at completion; the faith bonus is independent
of that condition.

The Great Library's foreign-scientist callback uses the canonical recruitment
fact; its random boost uses gameplay RNG, leaving policy/map RNG independent.
See [Great Library](https://civilization.fandom.com/wiki/Great_Library_%28Civ6%29).

All nine ordinary Government Plaza buildings have tier gates, alternative lower
building prerequisites and exclusions. Queen's Bibliotheque is an additional
Swedish tier-two option owned by the civilization catalog. It shares tier/exclusion
and one-title completion handling; it does not inherit Intelligence Agency spies.
The [public Queen entry](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_queens_bibliotheque/)
lists 217 production and one governor title.

Ordinary building abilities include Monument's full-loyalty culture, Water Mill
farm-resource food and river gate, Lighthouse's coast food/conditional housing,
Shipyard adjacency production/unimproved coast production, Seaport coast gold,
Zoo/Aquarium plot science and nonstacking regional amenities, population/coastal
wonder tourism, and strategic stockpile capacity. These read active buildings,
including individual building pillage state. Preserve buildings use effective
appeal and require unimproved adjacent tiles. Base building yields, powered
bonuses, training experience, great-person points, and Great Work slots remain
with their respective existing consumers.

Great Work slot and tourism rules still include identity-specific wonder hooks
in the culture subsystem. Appeal and environmental hooks for Eiffel Tower,
Golden Gate Bridge, Great Bath, Biosphère, and Taj Mahal retain their existing
identity-specific behavior. These hooks are migration gaps for same-key
customization. The typed effect catalog also contains metadata whose mechanics
remain bounded by the existing simulator coverage.

## Simulator parameters and limits

Public text does not specify engine callback order, random technology selection
ordering, or blocked free-unit deployment search order. This implementation uses
sorted stable keys, its explicit gameplay PRNG, and nearest owned legal deployment
within three tiles. These are simulator choices. A reward whose source city is
lost remains pending; it is not silently reassigned to a foreign owner.

`INFRASTRUCTURE_PARAMETERS` explicitly holds the Chapel pillage defaults: 15 faith
for an improvement and 30 for a district, before the tactics system's scaling.
The allowed public Civilopedia/Wiki descriptions say only “bonus Faith”; those
two numeric defaults are simulation parameters, **not verified public facts**.

The connected domain systems own military combat/experience, trade routes,
espionage, diplomacy, religion, power/disasters, tourism and Great People.
An immutable effect declaration is not proof that a downstream branch is complete.
[Canal/Panama construction and naval passage](canals.md) now have physical
footprints, shared movement consumers and retained multimodal trade itineraries. [Wonder construction sites](wonder-sites.md)
connect reservation, clearance and destruction. [Golden Gate transport](golden-gate.md)
now uses a retained axis, completion roads and shared surface-aware consumers.
Completion reports must identify remaining
consumer gaps rather than infer completeness from roster size or empty modifiers.

The ordinary-content tests exercise closed references, policy eligibility without
RNG mutation, scoped selectors, threshold effects, placement, failed-wonder-race
investment preservation, one-time grants, pending-reward serialization, government
chains, capture ownership, and active building effects. They do not claim parity
with the original game or complete all-game coverage.

## Ordinary map resources

The stock catalog includes 11 bonus, 7 strategic and 28 luxury map resources
from ordinary Gathering Storm with New Frontier content. Maize and Honey are
ordinary resources; their Maya/Gran Colombia release does not require an
optional game mode. The former `gold` deposit was removed from the ordinary
catalog: Gold Ore belongs to the Outback Tycoon scenario. Currency gold is
unchanged. Granted luxuries from Great People and Zanzibar remain separate
`ResourceAcquisition::Granted` definitions and are never generated on the map.

New ordinary entries use the following public base tile yields (before their
improvement), in addition to the existing catalog. All are visible initially.

| Resource | Class | Base yield | Improvement |
| --- | --- | --- | --- |
| Maize | Bonus | 2 Gold | Farm |
| Honey | Luxury | 2 Food | Camp |
| Amber | Luxury | 1 Culture | Mine on land; Fishing Boats on water |
| Citrus | Luxury | 2 Food | Plantation |
| Cocoa | Luxury | 3 Gold | Plantation |
| Dyes | Luxury | 1 Faith | Plantation |
| Jade | Luxury | 1 Culture | Mine |
| Mercury | Luxury | 1 Science | Mine |
| Olives | Luxury | 1 Production, 1 Gold | Plantation |
| Salt | Luxury | 1 Food, 1 Gold | Mine |
| Tobacco | Luxury | 1 Faith | Plantation |
| Truffles | Luxury | 3 Gold | Camp |
| Turtles | Luxury | 1 Science | Fishing Boats |
| Wine | Luxury | 1 Food, 1 Gold | Plantation |

Maize's Pottery harvest gives 40 base Gold, using the common research/speed
scaling in [resource harvesting](resource-harvesting.md). Farms and the Water
Mill's generic improved-bonus-resource effect apply normally. Honey and the
other luxuries supply the existing four-city amenity capacity and luxury class
for diplomacy; they have no ordinary harvest action.

`ResourceDef.placement` contains optional alternatives of terrain, feature and
hill conditions, evaluated by `can_generate_on`. Empty alternatives preserve
legacy custom definitions' terrain-only generation; empty feature lists permit
any feature, while `[null]` explicitly requires clear terrain. Alternatives
must have nonempty terrain lists contained in the resource's `valid_terrains`.
Definitions remain authoritative: generation does not use a resource-name
whitelist. Start balancing rechecks eligibility after changing the terrain.
New feature-dependent placements include Cocoa in Rainforest, Dyes in Woods or
Rainforest, Truffles in Woods/Rainforest/Marsh and Turtles on coastal Reef.
Amber has separate wooded land and clear coast alternatives. Ordinary reefs
now generate on 12% of coastal plots within approximately 55 degrees of the
equator. These percentages, uniform eligible-resource sampling, continent
allocation, terrain/feature distribution and absence of lake terrain remain
independently authored simulator approximations. Existing resources without
placement alternatives retain their earlier coarse terrain-only distribution.

Catalog and placement metadata participate in the rules fingerprint. Snapshots
require the current simulator schema and the same installed definitions.
Custom serialized definitions without `placement` deserialize with the legacy
behavior.

Public sources consulted 2026-11-11:

- [Public resource roster](https://civilization.fandom.com/wiki/List_of_resources_in_Civ6)
- [Maize](https://www.civilopedia.net/en-US/standard-rules/resources/resource_maize/)
- [Honey](https://www.civilopedia.net/en-US/gathering-storm/resources/resource_honey/)
- [Amber](https://www.civilopedia.net/en-US/rise-and-fall/resources/resource_amber/)
- [Cocoa](https://www.civilopedia.net/en-US/gathering-storm/resources/resource_cocoa/)
- [Dyes](https://www.civilopedia.net/en-US/gathering-storm/resources/resource_dyes/)
- [Olives](https://www.civilopedia.net/en-US/gathering-storm/resources/resource_olives/)
- [Turtles](https://www.civilopedia.net/en-US/rise-and-fall/resources/resource_turtles/)
- [Truffles](https://www.civilopedia.net/en-US/rise-and-fall/resources/resource_truffles/)
- [Gold Ore scenario distinction](https://civilization.fandom.com/wiki/Gold_Ore_%28Civ6%29)

The remaining individual Civilopedia resource pages use the same URL pattern
`/en-US/gathering-storm/resources/resource_ID/`. Current Civilopedia pages also
list Industry/Corporation improvements; those optional-mode systems are outside
this ordinary resource catalog work.
