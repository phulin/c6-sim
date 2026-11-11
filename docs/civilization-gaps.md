# Concrete civilization feature gaps

Reviewed public simulator commit `8f0830dbda722d4e591646b148297efdf32813d3` against public descriptions on 2026-11-11. This is feature selection for the independently authored, approximate Gathering Storm-inspired simulator, not native parity or a full-roster completion audit. No c6, reverse-engineering material or proprietary inputs were consulted. Trait registration and `unsupported` strings are not used as proof of executable coverage: the consumers below were inspected.

The baseline findings below have subsequent implementation updates at the end.
Cyrus, Domrey, Cothon, Lavra, Keshig/Jong, Thành tourism and Nkisi work Faith now
have consumers and focused tests. Royal Navy Dockyard instruction/loyalty,
Ikanda formation production, Sea Dog captures and Winged Hussar retreat have also
been implemented. Current concrete candidates are listed below; this document
still does not certify the rest of the roster.

## Implemented clauses hidden by stale documentation

The opening coverage tables in `civilizations.md` predate many consumers. They must not be treated as a current exhaustive gap inventory. In particular, the remaining-gap sentence in `civilization-traits.md` is stale for these clauses:

| Stale gap | Actual source boundary |
|---|---|
| Wu mission reward snapshots | `espionage/turns.rs::resolve_offense` snapshots city yields before `op.effect`; `civilization/complete_espionage.rs::spy_mission_succeeded_yields` consumes that snapshot. |
| Palgum river eligibility | `civilization/complete_economy.rs::building_placement` rejects non-river city centers; `tests/civilizations_complete.rs::palgum_city_placement_requires_a_river_in_addition_to_its_research` exercises it. |
| Maori initial research | `civilization/complete_history.rs::starting_technologies` supplies Sailing and Shipbuilding through `setup.rs`; `civilization_starting_research_is_available_before_any_city_is_founded` tests the grants. Kupe ocean placement and first-city rewards also have consumers and dedicated tests. |
| Generic claims that Babylon, Scythia, Ramses, Hammurabi, Sejong or Comandantes are only registered | `civilization/complete_history.rs::on_event` and `complete_generals.rs` execute their concrete research, training, completion and retirement effects. This does not certify every surrounding clause. |

Other implemented examples include Hippodrome free cavalry on district/building completion (`complete_history.rs::on_event`), Lavra conditional Writer/Artist/Musician points (`complete_people.rs::gp_city_points`), Cothon naval/Settler production (`production_rules/catalog.rs::compile`), Ordu cavalry training (`tactics/experience.rs::training_movement_bonus`), and Mandekalu/Bireme Trader protection (`complete_combat.rs::trader_protected`). Their district/unit registration is not the evidence; those consumers are.

## Confirmed absent clauses

Paths below are relative to `src/`. “Absent” means no consumer for the named clause was found at the reviewed commit, including shared construction, combat, training, turn, culture and event paths. It does not mean the entire identity is unsupported.

| Identity / public clause | Implemented boundary and concrete missing behavior |
|---|---|
| [Cyrus](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_cyrus/) Surprise Wars use Formal War penalties | `complete_diplomacy.rs::effective_war_penalties` exists but has no callers. `diplomacy/treaties.rs::begin_war` passes raw `casus_belli` to `war_declaration_grievances`, and `record_city_capture` applies the stored raw Surprise multipliers. The old remaining-gap sentence is still correct for this integration, despite the helper being present. |
| [Domrey](https://www.civilopedia.net/en-US/gathering-storm/units/unit_khmer_domrey/) can move and fire and projects zone of control | `civilization/catalog.rs` clones the siege template and installs its statistics. `tactics/combat.rs::attack_after_movement` still requires full movement, Expert Crew or a convoy for every Siege unit; `query/movement.rs::projects_zone_of_control` excludes every Siege unit. Neither has a Domrey exception. |
| [Cothon](https://www.civilopedia.net/en-US/gathering-storm/districts/district_cothon/) fully heals wounded naval units in city borders | Its +50% naval/Settler production is installed. `engine/turn.rs::recover_unit` uses ordinary rest/fortification eligibility and territory healing plus generic bonuses; `tactics/combat.rs::heal_bonus` only adds support-unit healing. Neither inspects the city's operating Cothon. |
| [Lavra](https://www.civilopedia.net/en-US/gathering-storm/districts/district_lavra/) expands city borders when a Great Person is expended there | Its conditional Great Person points are installed. `culture/people.rs::activate` performs the activation and diplomacy callback; `complete_people.rs::gp_recruit` handles recruitment rewards. Neither claims a border tile for expenditure. Recruitment and expenditure are different triggers. |
| [Keshig](https://www.civilopedia.net/en-US/gathering-storm/units/unit_mongolian_keshig/) and [Jong](https://www.civilopedia.net/en-US/gathering-storm/units/unit_indonesian_jong/) lend escort movement; Jong gains formation strength | `query.rs::unit_stats` chooses the slower escort allowance unless a unit has the `escort_mobility` promotion. `tactics/combat.rs::escort_movement` also recognizes only that promotion. Neither unique has this behavior installed; `complete_combat.rs::strength` has no Jong formation bonus. **Assigned to the escort-mobility feature owner during this review; do not duplicate.** |
| [Thanh](https://www.civilopedia.net/en-US/gathering-storm/districts/district_thanh) produces tourism equal to its culture after Flight | `complete_economy.rs::district_adjacency` adds its culture and `catalog.rs` removes specialty/population requirements. `culture/tourism.rs` has no Thanh Flight conversion; its `adjacency_tourism` only processes an independently granted Kenzo Tange city bonus. |
| [Royal Navy Dockyard](https://www.civilopedia.net/en-US/rise-and-fall/districts/district_royal_navy_dockyard/) trains naval units with +1 movement and adds foreign-continent loyalty | Foreign-continent gold, Admiral points and Victoria's completion unit exist. `tactics/experience.rs::training_movement_bonus` rejects sea units and only reads cavalry building instruction. No Dockyard movement instruction or +4 district loyalty consumer exists. Reference retrieved from the public Rise and Fall page; Gathering Storm page fetch failed, so reconfirm the selected-profile description before implementation. |
| [Ikanda](https://www.civilopedia.net/en-US/gathering-storm/districts/district_ikanda/) directly produces Corps/Armies, speeds formation creation, and improves its buildings' yields | `catalog.rs` installs an Encampment replacement with housing. `Production::Unit` has no formation-size choice; `tactics.rs` merges existing units and uses Shaka's civic exceptions instead. There is no Ikanda-specific formation production or building-yield consumer. Direct production is a missing player choice, not just a cost approximation. |
| [Sea Dog](https://www.civilopedia.net/en-US/gathering-storm/units/unit_english_seadog/) can capture defeated ships | `complete_history.rs::on_event` handles Eagle Warrior Builder captures and Mongol cavalry captures but has no Sea Dog branch. The unit otherwise inherits Naval Raider behavior. Public description establishes a chance, not its undisclosed probability formula; an implementation must document its independent probability interpretation. |
| [Winged Hussar](https://civilization.fandom.com/wiki/Winged_Hussar_%28Civ6%29) pushes surviving defenders back, with additional damage when retreat is blocked | `catalog.rs` installs its heavy-cavalry statistics. `engine/actions.rs` resolves ordinary attack damage, defeat and occupation; no forced-retreat consumer exists anywhere for `winged_hussar`. Legal retreat destinations and any selection rule need an explicit simulator contract. |

These are specific absent rules or action choices, rather than a list of broad numerical approximations. They are not an assertion that all unlisted traits work.

## Relic and natural-wonder checks

Do not reopen entire relic or natural-wonder systems as if they were missing. Jadwiga's ordinary relic gold/culture/faith bonuses and Kongo's work food/production/gold already run in `culture/tourism.rs::city_yields`; Kongo's people-point modifier runs in `complete_people.rs::gp_points_percent`, and its Palace slots are handled in `culture.rs::slots`. The [current public Kongo description](https://www.civilopedia.net/en-US/gathering-storm/civilizations/civilization_kongo/) also specifies +1 Faith per eligible ordinary work, which the Nkisi work-yield branch omits. Heroic Relics belong to an optional mode and are excluded from this standard-game feature list.

[Kandy's discovery relic](https://www.civilopedia.net/en-US/gathering-storm/citystates/civilization_kandy/) is implemented: `geography.rs` dispatches newly discovered wonders to `diplomacy/citystates.rs::on_natural_wonder_discovered`, which finds available relic storage. Its current creation path and flat per-relic Faith bonus are bounded independently authored behavior; their existence does not prove all relic-pool and multiplier interactions. Bull Moose's natural-wonder adjacency alternative exists in `civilization/traits.rs::contextual_plot_yields`. Marae natural-feature/tourism integration and Polish culture-bomb/conversion work have other owners and are excluded from new task selection here.

## Three tasks selected from the baseline

1. **Domrey tactical behavior.** Implement both move-and-fire and projected zone of control in authoritative and observed legality. Exercise move then bombard through normal commands, enemy movement stopped by the unit, ordinary Trebuchet controls, promotion/convoy interactions and snapshot continuation. Keep the shared approximate damage and movement model explicit. This is the smallest complete unowned unit-special feature identified.
2. **Cothon naval healing.** Connect an operating Cothon to the owning city's physical borders and naval turn health settlement. Specify active-versus-rested eligibility from public rules, then cover wounded ships away from the district tile, city ownership, pillaged/incomplete Cothons, foreign ships, capture, land-unit controls and snapshots. Reuse the existing health settlement; do not add a second health counter or an identity-only bonus.
3. **Lavra expenditure border growth.** Hook actual Great Person expenditure, including multi-charge/work-creating activation semantics and military/religious expenditure paths, to a city with an operational Lavra. Reuse territorial claiming and choose eligible tiles deterministically under the simulator's published border-order approximation. Cover one eligible tile, no available tile, another city's activation, capture/pillage, repeated charges, exhausted person and snapshot continuation. Do not trigger on recruitment or decide a player activation internally.

These three tasks and the Thành Flight tourism alternative were subsequently
implemented. Reconcile the stale coverage rows as each feature lands; a separate
documentation or admission framework is unnecessary.

This report changes documentation only. It records source inspection and public-rule comparison; no gameplay tests were run and no new behavior is certified.

## Subsequent implementation

The table above records the reviewed baseline. Cyrus's penalty consumers were
connected in `6dd5004`; Surprise remains the recorded declaration and trigger.
Keshig/Jong escort capabilities, movement sharing and Jong formation strength
were implemented in `1109a42`, retaining the two-member escort representation.
Polish culture bombs and conversion callbacks landed in `e3b7c86`.
Marae's installed effects and live ordinary building tourism landed in
`9f1c0b5`; natural-wonder bonuses already existed before that integration.
Each feature has focused regression tests. Full official gameplay remains
incomplete, including the other concrete unit/district clauses listed above.

Domrey's movement/fire and domain-aware ZOC capabilities landed in `f37680a`.
Thành Flight tourism landed in `9d52e56`, inside the existing district tourism
pass. Nkisi Faith, theme scaling and Reliquaries interaction landed in `f87f9cd`.
Cothon recovery landed in `29ff383`. Lavra expenditure growth landed in
`6fc653d`, covering charge activation, Prophet founding, corporation creation and
Comandante retirement. Installed district definitions control these capabilities;
common combat, health, territorial growth and culture formulas remain approximate.


Dockyard instruction and current-capital continent loyalty landed in `0dab215`;
Winged Hussar retreat and legal escort advance in `cb76f0c`; Sea Dog prizes
through shared defeat and legal water placement in `3d13cd0`; complete unit
orders, direct formation recruitment and Ikanda effects in `664fb30`.
Probability, retreat selection and formation prices remain documented independent
profiles, not reconstructed original algorithms.

## Attack, landing and support findings

Reviewed implementation `8b26f0721ca488ecfd8e853cece431276fc652e3` against
public descriptions. These were feature candidates, not an exhaustive remaining inventory.
All three have subsequent implementations noted below.

| Clause | Current boundary and missing behavior |
|---|---|
| [Immortal melee/ranged choice](https://civilization.fandom.com/wiki/Immortal_%28Civ6%29) and [GDR dual attacks](https://civilization.fandom.com/wiki/Combat_%28Civ6%29) | `Command::Attack` and `AttackOptions` omit method selection; validation and `AttackMethod::unit_attack` choose ranged whenever ranged statistics exist. The external policy cannot choose melee city capture. Installed attack capabilities must distinguish permitted methods and carry the selected method through admission and resolution. |
| [Redcoat free disembarkation](https://www.civilopedia.net/en-US/gathering-storm/units/unit_english_redcoat/) | Foreign-continent strength already exists. Movement uses one symmetric embark/disembark price, with no Redcoat capability. Directional transition pricing must be shared by truth and observed movement, including escorts and destination terrain. |
| [Tagma land and religious aura](https://www.civilopedia.net/fr/gathering-storm/units/unit_byzantine_tagma/) | The military strength consumer exists but does not restrict recipient domain to Land; theological strength does not consume the aura. Recipient eligibility should be shared across combat contexts, with explicit nonstacking semantics. |

Varu/Toa adjacency penalties, Carolean remaining-movement strength and GDR Jump
already have consumers and are not newly absent features. These findings do not
establish correctness of every surrounding condition. Optional modes and other
standard-game clauses remain incomplete.


Directional movement profiles and installed Redcoat free disembark landed in
`113a3ae`. Shared installed land-support eligibility for ordinary and theological
combat landed in `9da4036`; distinct colocated recipients qualify, the source is
excluded and overlapping support does not stack. Explicit installed attack
modes, external choices and prepared encounter methods landed in `45426a1`.
The selected method also controls siege support and GDR ranged-only city bonuses.
Focused command, observation, atomic rejection, query-purity and snapshot tests
cover these branches. These changes do not establish full official rules.

## Worker and improvement findings

Read-only review at `9673e6226339095a6b3078b58dfdf39c1a328bb0` inspected
actual construction, charge, upkeep and yield consumers. The subsequent attack,
landing and aura changes do not implement the missing work below.

| Feature | Existing consumer and missing complete behavior |
|---|---|
| [Legion forestry](https://civilization.fandom.com/wiki/Legion_%28Civ6%29) and [charged military maintenance](https://civilization.fandom.com/wiki/Nau_%28Civ6%29) | Roman Fort, Pa, Feitoria and charged-unit improvement removal already exist. Ordinary repair/feature clearing require `can_improve`; fallout cleanup hardcodes Builder/Engineer. Legion Woods clearing, applicable repair/cleanup and survival after spending a military unit's last charge need explicit worker-operation capabilities and shared preparation. Do not grant every improvement or resource harvest by enabling a broad Builder flag. Toa's precise repair/cleanup set needs further public confirmation. |
| [Ski Resort](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_ski_resort/) | Tourism and amenity machinery exist, but there is no installed definition or mountain-target construction action. Implement adjacent Builder work, Professional Sports, spacing, charge spending, permanence, unworkability and pillage rejection together. Merely registering the key cannot let an ordinary Builder reach a mountain. |
| [Seastead](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_seastead/) | Research exists, but no installed improvement, construction choice or reciprocal marine adjacency consumer. Implement water/spacing assessment, food/housing, production from Fishing Boats and their reciprocal production, and Reef culture/tourism. State the profile's lake/terrain representation explicitly. |

These findings exposed a bounded architecture need: improvement definitions
then could not express target reach, spacing, workability and permanence,
while a unit's broad construction flag also gated repair and clearing. The worker
implementation below now shares fact-based assessments and prepared operations
for admission and spending, with declarations for these actual cases. They do not justify
an arbitrary scripting system. Own-territory requirements remain the existing
profile until public evidence establishes additional exceptions. Optional modes
and other standard-game clauses also remain incomplete.


Shared borrowed worker assessments, explicit targets, military work capabilities
and upgrade inheritance landed in `c74a21e`; the free-removal fixture now retains
a charge in `a129f2d`. Seasteads and definition-owned adjacency/base tourism
landed in `14e38fd`, and Ski Resorts in `304b0ff`. These add the missing choices;
[worker profile limits](workers.md), [resort limits](ski-resorts.md) and
[marine limits](seasteads.md) remain explicit. They do not close general activity,
foreign work, technology-gated clearing or all terrain/placement behavior.

## Activity and territory findings

The following source-backed tasks used actual consumers at `1f43aac` and were
open after that worker batch:

| Feature | Concrete missing behavior and complete scope |
|---|---|
| Rest/activity and defensive stance | `SkipUnit` spends movement, so an untouched skipped unit fails the full-budget recovery test. `FortifyUnit` instead makes recovery/defense possible after prior movement and for ineligible classes. Store activation activity separately from remaining budget and use it for stance, recovery and worker-first repair. The [official manual](https://downloads.2kgames.com/civilization/vi/manuals/eu/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) distinguishes fortifiable classes; the [Rome GS guide](https://steamcommunity.com/sharedfiles/filedetails/?id=2244514508) confirms repair-first recovery. Fortification timing needs an explicit public-reference profile. |
| Forward Forts and usable neutral Airstrips | Engineer construction requires owned land, while [GS Territory](https://www.civilopedia.net/en-US/gathering-storm/concepts/diplo_15/) permits these in neutral territory. Air-base ownership currently comes from plot ownership, so merely allowing construction would produce an unusable neutral airfield. Implement construction, base access/control, observed rebase choices, persistence, capacity, pillage and later territorial changes together. Resolve Bath through the Aqueduct replacement family for engineer contribution. Neutral airfield access needs further public confirmation. |
| Friendly foreign territory for upgrades/recovery | Upgrade assessment and observed discovery accept only owned plots; recovery treats allied/suzerain land as neutral. The same [GS Territory description](https://www.civilopedia.net/en-US/gathering-storm/concepts/diplo_15/) includes allied and suzerain city-state territory. Share this classification for these consumers, including alliance expiry and lost/tied suzerainty; ordinary Open Borders and friendship do not imply the same privilege. Other ownership predicates retain their own scopes. |

Voluntary unit disband is also absent, but current eligibility/refund rules need
stronger public confirmation before implementation. These tasks are not a claim
that the remaining standard game or optional modes are complete.


These activity and territory findings have subsequent implementations:
`9bd4baa` shares territory classification, upgrades and recovery;
`dfec072` supplies usable neutral infrastructure, rebase permissions and Bath
assistance; `1e85c52` records activity independently from budgets and enforces
ordinary fortification capability. Automatic fortification also reaches
religious defenders. Their public-reference interpretations and remaining limits
are in [activity](activity.md), [friendly territory](friendly-territory.md) and
[neutral infrastructure](neutral-infrastructure.md). Known identity, diplomatic
contact, ownership, friendly classification and base access remain separate facts.

## Worker development findings

Read-only review at `b18bc85` identified the following development gaps before
their subsequent implementations.

| Feature | Actual missing behavior and whole implementation scope |
|---|---|
| Feature-specific clearing and destructive placement prerequisites | Worker clearing always credits 20 Production and has no technology gates. [The manual](https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf?t=1740607040) establishes Mining/Woods, Bronze Working/Rainforest and Irrigation/Marsh. [Marsh](https://civilization.fandom.com/wiki/Marsh_%28Civ6%29) yields Food and [Rainforest](https://civilization.fandom.com/wiki/Rainforest_%28Civ6%29) yields Food plus Production. Share feature-removal assessment and typed credits with harvest consumers, including progression/speed/governor/Congress effects, growth/completion callbacks and overflow. Apply removal prerequisites to destructive district/wonder placement without free chop rewards; retain Vietnam's feature preservation and special placement exceptions. Numeric scaling needs a documented public-reference profile. |
| Military Engineer resource harvesting | `engine/harvest.rs` explicitly accepts only Builder identity/ordinary construction capability. [Military Engineer abilities](https://civilization.fandom.com/wiki/Military_Engineer_%28Civ6%29) include bonus-resource harvesting separately from its specialized construction. Declare harvesting capability independently, reuse existing resource/visibility/beneficiary rules and all credits, and test exhaustion and persistence. Ordinary Engineer farm/mine construction is already correctly denied and must remain so. |
| Rainforest Lumber Mills | The worker assessment unconditionally requires Woods. [GS Lumber Mill](https://www.civilopedia.net/es/gathering-storm/improvements/improvement_lumber_mill/) permits Rainforest after Mercantilism while retaining Construction. Implement that conditional placement, preserve the feature and its other effects, and cover keep-and-improve versus chop, prerequisites, observed choices, charges, pillage/repair and snapshots. |

Voluntary disband remains a confirmed missing decision with unresolved current
eligibility/refund details. Sleep and Alert also need explicit standing-order
contracts. These findings do not certify all remaining standard rules, civs or
optional modes.


These worker development findings have implementations: `64a76fd` adds retained
Rainforest Lumber Mills; `55a8cef` declares Engineer harvesting separately from
ordinary construction; `329f531` shares feature-removal gates and typed credits
with harvest callbacks and destructive placement. Their exact source-backed
scope and approximate numerical/lifecycle profiles are in
[lumber mills](lumber-mills.md), [harvesting](resource-harvesting.md) and
[feature removal](feature-removal.md). Registered civs, modes and all standard
rules remain incomplete.

## Unit-order and forestry findings

Read-only review at `2b6b645` confirmed the policy-facing unit-order gap. Sleep,
Alert, Wake and Disband commands were absent; `Unit.asleep` was cleared in a few
paths but never drove readiness. Fortify spent that activation's
budget without representing a persistent waiting order. A small standing-order
domain should own serialized intent and derived readiness, keeping budgets,
activation activity and defensive accumulation separate. Alert must use the
unit's permitted sight and concealment facts and yield to the external policy;
it must not choose combat actions or end turns.

The [official Winter 2016 update](https://store.steampowered.com/news/posts/?appids=289070&enddate=1484862490&feed=steam_community_announcements)
establishes Alert waking on enemy sighting. The
[official Fall 2016 update](https://store.steampowered.com/news/posts/?appids=289070&enddate=1481727726&feed=steam_community_announcements)
removed damaged-unit deletion and gold refunds. Public descriptions also prohibit
levied-unit deletion and report active Traders cannot be deleted. Voluntary
Disband must use the shared removal lifecycle without defeat, religious-loss,
Great Person expenditure or plunder rewards. Exact current movement/wake timing,
Alert class eligibility (including based aircraft), loaded-carrier deletion and
cargo consequences still need explicit public-source contracts before claiming
complete unit-order coverage.

The forestry review found an existing `civilization::actions::Command::PlantWoods`;
it needed completion rather than a duplicate command. The prior `Plot.feature`
could not distinguish original and planted Woods, so planting received old-growth
Appeal and later full chop rewards. [Conservation's Civilopedia entry](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_conservation/)
distinguishes old growth, and the [Woods reference](https://civilization.fandom.com/wiki/Woods_%28Civ6%29)
states that clearing second-growth Woods gives no Production. Complete shared
planting eligibility, durable origin/history, snapshot continuation, and all
feature-removal paths. Existing parks and seaside Tourism read raw plot Appeal
in several consumers instead of the derived current value, so their behavior
must participate in this feature. Replanting and original-loss climate semantics
need a documented profile rather than an inferred counter reset.

The existing wonder completion path also retains resource objects while clearing
its feature. These are concrete remaining development boundaries, not evidence
that this batch completes construction, optional modes or all civilizations.


These findings have implementations: `00a7d1c` introduces original vegetation
history and connected Appeal consumers; `707810b` introduces persistent orders,
Alert and lifecycle Disband; `a5f941e` separates attention resumption from activity
for repair and spy orders. Their unresolved timing, loaded-carrier deletion,
planting eligibility and climate interpretations remain in [orders](unit-orders.md)
and [forestry](forestry.md). `1c71f70` also implements Mvemba's district Apostle
grant through source-neutral religious unit commitments; remaining religion/leader
coverage is explicit in [Mvemba](mvemba.md).

## Eleanor and Gilgamesh baseline findings

Read-only actual-consumer review at `c38e4df` confirms two substantial leader
gaps. Neither registration nor a `Rule` entry establishes an executed ability.

| Leader | Complete missing gameplay outcome |
|---|---|
| Eleanor, Court of Love | No Great Work loyalty contribution or peaceful accession consumer exists. Derive current work pressure from surviving works and their cities' current owners within nine tiles; feed the shared loyalty breakdown/settlement. At zero loyalty, use one resolver for ordinary settlement and Foment Unrest, preserving transfer lifecycle and external acquisition decisions while skipping Free City status when appropriate. Pressure ties, cultural alliances and refusal need explicit profiles. |
| Gilgamesh, Adventures with Enkidu | Existing common-war alliance growth does not supply shared combat XP or plunder. Add one allied/common-enemy assessment and source-event recipient selection for real combat and pillage routes, plus the declaration-grievance exception. Preserve later conquest grievances, current unit ownership, promotion/research callbacks and no recursive reward copying; resolve healing, multiple allies and nearest-unit ties explicitly. |

Public sources: [Eleanor Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_eleanor_france/),
[official Gathering Storm manual](https://cdn.2kgames.com/manuals/civilization-vi/gathering_storm/2KGMKT_CIV6_Gathering_Storm_PC_Online_Manual_V7_US.pdf),
[Gilgamesh reference](https://civilization.fandom.com/wiki/Gilgamesh_%28Civ6%29)
and [GS Sumeria guide](https://steamcommunity.com/sharedfiles/filedetails/?id=1905022232).
These baseline targets were subsequently implemented: Court of Love in
`398d528` and Enkidu in `7e816cb`. [Court of Love](eleanor.md) records its typed
external acquisition and loyalty profile; [Enkidu](enkidu.md) records co-belligerent
sharing, recipient credit and declaration semantics. Formal alliance is required
for its strength/declaration benefits, but not XP/plunder sharing.
This does not establish completion of other standard rules, civilizations or
optional modes. Lijia already had installed projects and executable conversion;
`68ec655` corrects stale gap descriptions rather than adding duplicate mechanics.


## Subsequent conquest, trade and completion rewards

Actual-consumer review at `51e5603` found the next clauses; they now have
implementations and focused command-path tests:

- `6f2d2d9`: [Zulu military captor formation upgrades](zulu-capture.md), using
  installed Isibongo and the existing formation/civic transition.
- `0d7f95d`: [Ottoman population and recurring city benefits](ottoman-conquest.md),
  removing stored capture grants and unrelated occupation clearing.
- `b96aac5`: [bilateral leader trade contributions](bilateral-trade.md) for
  Cleopatra, Poundmaker and Wilhelmina, with explicit endpoint beneficiaries.
- `43a2557`: [Canadian completion favor](canada-rewards.md), with source-specific
  rewards and ordinary favor accounting preserved.

`b84c126` introduces [physical wonder sites](wonder-sites.md) and typed Canal
construction; `19996c1` closes ambiguous-port, route-domain and related naval
consumers in [Canal/Panama transport](canals.md). These are feature outcomes, not
a full-roster completion audit. Golden Gate transport, randomized Future Era
graphs, loaded-carrier voluntary deletion and other standard/mode rules remain
known work. The approximate formulas and source ambiguities stay documented.


## Bridge, generated research and remaining next outcomes

`3cf2299` implements [Golden Gate directional Unit/trade crossing](golden-gate.md);
`3a92249` implements [per-game Future research facts](future-layout.md), and
`0fbfb24` connects [three ordinary boost consumers](ordinary-boosts.md). The
preceding known-work list describes the older checkpoint. Sampling/reveal rules,
the reported Smart Materials prerequisite and special-source Future Inspiration
eligibility remain explicit uncertainties. Standalone on-map Great Person surface
state is being extended with the next cliff feature.

A fresh actual-consumer review at `4ba8401` confirmed the next trait outcomes:
Netherlands Harbor culture bombs/Flood Barrier production; Dido Plaza-building
trade capacity with correct completion timing; and Gitarja religious zero-price
shore transitions. Great Nusantara amenities, Mali faith purchases and Kublai
foreign-post boosts already run and were excluded as stale-label candidates.
These findings do not certify the rest of the roster or complete standard/mode
coverage.


## Shoreline, leader infrastructure and shared action follow-through

The [cliff feature](cliffs.md) now retains standalone Great Person surface state,
and [loaded-carrier Disband](unit-orders.md) uses explicit cargo-loss and cleanup
rules. [Dutch Harbor/Flood Barrier outcomes](dutch-rivers.md),
[Dido infrastructure capacity](dido-capacity.md), [Gitarja shore costs](gitarja-shore.md)
and [Qin’s early Canals](qin-canals.md) have executable consumers and focused
command regressions. Earlier pending lists above describe their historical pins.
Traversal facts and espionage assessments now share rule evaluation while
preserving knowledge boundaries. None of these deliveries establishes complete
standard-game or optional-mode coverage.
