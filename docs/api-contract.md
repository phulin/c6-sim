# Foundation contract

Canonical schemas are public Rust fields in `src/model.rs` and `src/rules.rs`; all state derives Clone/Debug/Serialize/Deserialize. Definition records and most entities also implement Default. Engine owns command validation. Root owns exports after foundation handoff.

`Simulator` is the supported checked runtime interface. Submit player commands
through `Simulator::execute`; it checks the actor and command before mutation,
settles semantic consequences, and publishes the next decision. Use
`Simulator::validate` for admission without execution and `decision_frame` for
policy input. Public domain `apply` functions and mutable model fields are
trusted implementation/setup hooks: they require their callers to establish
preconditions and do not promise atomic rejection or settled decisions. Calling
them directly bypasses the runtime contract. This distinction does not add
whole-state validation to every command.

`new_game` and `new_game_with_roster` publish the first decision after setup,
including research boosts earned from initial visibility. `Simulator::new`
and snapshot loading preserve the supplied activation's spent readiness and
unanswered obligations.

* IDs: tuple structs `PlayerId`, `CityId`, `UnitId`, `DistrictId`, `TradeRouteId`, `ReligionId`, `PlotId` each wrapping `u32`; `Id::index/from_index`.
* `Store<I,T>`: `new`, `insert(T)->I`, checked `get/get_mut/remove`, `contains`, `iter/iter_mut` yielding `(I,&T)`, `ids`, `len/is_empty`. Removed IDs are never recycled. ID zero is valid.
* `Yields { food,production,gold,science,culture,faith: i32 }`: **hundredths**, ZERO, saturating `+`, `+=`, `-`, `scale_percent(i32)`.
* `Hex {q,r:i32}` axial: `neighbor(usize)`, `distance(Hex)->u32`. `Board {width,height:u32,wrap_x:bool,plots:Vec<Plot>,river_edges:BTreeSet<(PlotId,PlotId)>}`: `new`, `id_at(Hex)->Option<PlotId>`, `hex(PlotId)->Option<Hex>`, `get/get_mut`, `neighbors(PlotId)->Vec<PlotId>`, `distance(PlotId,PlotId)->Option<u32>`, `ids`, `set_river(a,b,present)->bool`, `has_river(id)`, `is_river_crossing(a,b)`. Shared river edges are canonical; set_river synchronizes Plot.river freshwater flags. Storage is odd-row offset, horizontal wrap only.
* `Rng {state:u64}`: `new(seed)`, `next_u64()`, unbiased `below(u32)->Option<u32>`; zero returns None without consuming a draw. `RngStreams {gameplay,map,policy:Rng}` initialized with `new(seed)`.
* `Game {research_layout:research::layout::Layout,map_size:MapSize,max_religions:Option<u32>,flow:engine::Flow,schema_version:u32,ruleset_id:String,seed:u64,turn:u32,active_player:PlayerId,phase:Phase,players:Store<PlayerId,Player>,cities:Store<CityId,City>,districts:Store<DistrictId,District>,units:Store<UnitId,Unit>,board:Board,diplomacy:Diplomacy,trade_routes:Store<TradeRouteId,TradeRoute>,world:World,rng:RngStreams,systems:systems::SystemsState}`. `Phase::Decisions/Finished`.
* `Production::Unit(UnitOrder)/Building(Key)/District{kind:Key,plot:PlotId,layout:DistrictLayout}/Wonder{kind:Key,plot:PlotId,layout:WonderLayout}/Project(Key)/Repair(tactics::RepairTarget)` is canonical in model. `CitizenFocus::Balanced/Food/Production/Gold/Science/Culture/Faith` is canonical in model. Engine may reexport. `UnitOrder {kind:Key,formation:UnitFormation}` preserves complete commitment identity; formation is `Single`, `CorpsOrFleet` or `ArmyOrArmada`.
* All content keys are `type Key = String`. Ruleset owns ordered maps `units,technologies,civics,districts,buildings,improvements,resources,governments,policies,wonders,projects,beliefs` and `id,name`. Read `rules.rs` for exact definition fields. Requirements have `technology,civic,resource:Option<Key>`.
* `Plot.wonder: Option<Key>` records physical wonder placement independently from improvements; `World.wonders: BTreeMap<Key,CityId>` indexes unique wonder ownership. Both must remain consistent through completion and capture.
* Core `Player` owns civilization/leader/kind/alive, money, technology and civic `ResearchTrack`s, acquired and boosted sets, government/policies/era, city/unit rosters, current capital and capital identity, discovered/visible/known_plots/met, resources/envoys/religion/pantheon/governors/great_people_points, diplomatic favor/victory points, space-race phase and modifiers. Tourism ledgers belong to culture state. `known_plots` stores last-seen copies of Plot.
* City owns territory, worked plots, selected production and `ProductionBank` with per-order investments/payments, focus, population/food, health/walls/loyalty, district IDs, housing/amenity bonuses, religious pressure/followers, occupation/founding state, project counts and modifiers. District owns city, kind, plot, construction state and cost, district-wide pillage, and a building inventory keyed by content with `Intact` and `Pillaged` statuses. Unit owns owner/kind/plot, hp, remaining movement and its activation grant, attacks, experience, permanent training experience/movement instruction, promotions/charges, activity, standing orders, defensive fortification, embarked state, religion and religious strength.
* `Diplomacy::relation(a,b)` and `relation_mut(a,b)` use canonical undirected packed u64 pair keys; directional extensions belong in SystemsState. World owns the religion Store, wonder ownership, camps, climate/co2, winner and turn_limit. Congress and Great Person claim state belong to their domain systems.

All yield/cost/progress/money fields use hundredths. Movement definitions and modifiers use whole values. Runtime budgets and costs use exact quarters and serialize as numeric movement points. Combat strength, health, population, housing, amenities, charges and religious pressure use whole values. Resource quantities use whole units. Definition costs must use `4000` for forty production, not `40`.

This contract is intentionally approximate and independently designed. It does not establish original-game parity. Extend shared structs only after notifying affected owners, then update callers together.


Ordinary `Command::Attack {attacker,target,mode}` requires an explicit
`engine::AttackMode::{Melee,Ranged,Bombard}`. `UnitDef.attack_modes` declares
permissions independently of defensive strength; duplicate modes reject during
rules validation. `AttackOptions` fixes one mode per family. Air and city
attacks use their separate commands. Read-only movement profiles distinguish
embark and disembark prices; they are projected from definitions and current
owner abilities, not stored on the unit.

Current simulator snapshots require schema 43, matching installed definitions
and mechanics revision 180. Older contracts reject explicitly. These JSON
snapshots are the simulator's own format, not official game saves.

Mechanics revision 60 saves the optional Game Difficulty level, selected human
seat, and pending or completed King Builder grants. A unit's standing order can
store a Move To destination. The route is derived from the owner's knowledge
when movement can resume.

Revision 61 changes owner settlement for [siege and inner recovery](fortifications.md)
and adds [repeatable district project economics](production.md#repeatable-district-projects)
to the installed rules. It adds no persistent Game fields.

Revision 62 applies [Holy Site Prayers](production.md#repeatable-district-projects)
to outgoing passive religious pressure. It samples the active project at the
round boundary after Production settlement.

Revision 63 adds the saved [Automate Exploration order](unit-orders.md#automate-exploration)
and uses current [Happiness levels](city-economy.md) for growth, yields, and
Loyalty. The Happiness level is recalculated from the city's Amenity balance.

Revision 64 assigns [luxury Amenities](city-economy.md) by city need and adds
the [Bread and Circuses projects](production.md#repeatable-district-projects).
The public `diplomacy::citizen_pressure` query takes `&Ruleset` to resolve active
project effects. The [City-State Picker](geography.md#city-state-picker) is a
setup option. Snapshots retain the selected identities in the existing roster.

Revision 65 runs ordinary decision publication during new-game setup. Initial
visibility and research triggers settle after setup has installed the
research layout and district pricing history.

Revision 66 applies [War Weariness](diplomacy-treaties.md) to city Amenities.
Diplomacy state can record the last battle that contributed to each owner's
balance. When the location is absent, City ID breaks the remaining ties.

Revision 67 resolves district and building replacement chains from the
installed rules for capture, construction, pricing, grants, and Great Person
activation. Named prerequisites follow ancestry. Duplicate checks use the
root family. The public `culture::transfer_person_destination` query now takes
`&Ruleset`.

Revision 68 tracks consecutive rounds of city Amenity Unrest or Revolt for
[rebel partisans](city-economy.md). City state retains the counter between
rounds. Recovery and ownership transfer reset it.

Revision 69 uses the five-citizen [Culture yield cycle](city-economy.md) in
recurring city yields. [Continents and Islands](geography.md#map-generation-profiles)
is a new-game option. Snapshots retain the resulting board and random streams.

Revision 70 uses the [World Era duration window](environment.md)
at round settlement. Research progress can advance the World Era after the
scaled minimum. The scaled maximum forces the transition.

Revision 71 includes [nuclear War Weariness](air.md) in the existing per-war
ledger. [Terra](geography.md#map-generation-profiles) is a new-game option.

Revision 72 saves the announced [World Era transition round](environment.md)
and publishes the countdown in environment observations.

Revision 73 applies [starvation and government infrastructure](governors-citystates.md)
to Loyalty and publishes their contributions in the breakdown.

Revision 74 settles [nuclear declarations](air.md) through the shared war
transition and records launch grievances in the directional ledger.

Revision 75 resolves [City-State district and trade quests](citystate-quest-lifecycle.md)
when construction finishes or a trade route opens.

Revision 76 forfeits assigned envoys on direct City-State declarations and locks
Loyalty in [cities protected by the Statue of Liberty](governors-citystates.md).

Revision 77 adds the [Government Plaza adjacency contribution](government-plaza-lifecycle.md)
to neighbouring districts through their current adjacency rules.

Revision 78 sets [opening Loyalty after military capture](military-capture.md)
when the city has a foreign founder.

Revision 79 settles [recurring Diplomatic Favor](congress.md) once in the
outgoing activation and records [City-State Historic Moments](governors-citystates.md),
including envoy dispatch during a suzerain-aligned war.

Revision 80 applies [founder Grievances to conquered-city Loyalty](military-capture.md)
and lets Grievances decay after a player is defeated.

Revision 81 defines [ordinary district adjacency](district-adjacency.md) as
typed rules, with each source rounded separately and unique district formulas
preserved.

Revision 82 grants [Suzerain sight](governors-citystates.md) from peaceful City-State
cities and settles first-contact Envoys and resulting sight before publication.

Revision 83 includes the Foreign Ministry, Diplomatic Quarter and Országház in
the owner's [recurring Diplomatic Favor settlement](congress.md).

Revision 84 resets ordinary revolts to 100 Loyalty and adds +10 Loyalty per
round for [Free Cities](governors-citystates.md).

Revision 85 gives [City-States](governors-citystates.md) territory from qualifying
Envoy grants and disables their ordinary Culture and Gold border expansion.

Revision 86 applies [excessive Grievance penalties](congress.md) to recurring
Diplomatic Favor and standard Aid Request scores.

Revision 87 permits [fighter patrols](air.md) over allied territory and recalls
fighters whose patrol tile becomes ineligible during reconciliation.

Revision 88 deploys up to two [Free City defenders](governors-citystates.md) on
ordinary revolt using the departing owner's completed research.

Revision 89 requires diplomatic wars for [Military Alliance bonuses](diplomacy-treaties.md)
and restricts their Production bonus to military units.

Revision 90 scores [district Historic Moments](environment.md) from starting
adjacency, first Neighborhoods and qualifying fully developed districts.

Revision 91 records [first military formations](environment.md) when created by
field merges, city production or purchase.

Revision 92 applies [diplomatic strength bonuses](air.md) once per eligible
side in air combat and includes Military Alliance strength.

Revision 93 makes [new military recruitment](unit-availability.md) give way to
eligible successors whose strategic resource cost the city can pay.

Revision 94 records [Historic Moments](environment.md) for the first Mountain
Tunnel and the first railroad that newly connects two owned cities.

Revision 95 expires [policies tied to Great Person races](policy-configuration.md)
when their required race closes or their owner loses Great Prophet eligibility
for Revelation. The existing free loadout repair resolves expired cards.

Revision 96 adds the [Manage Citizens tile swap](city-economy.md). It reassigns
an eligible plot to another city of the same player and updates both cities'
citizen assignments.

Revision 97 makes [founding territory](city-economy.md) exclusive to the new
city for claimed plots and updates donor cities' citizen assignments. Physical
sites and city-specific improvements keep their existing city when adjacent.

Revision 98 relocates units that lose territorial access on scheduled
[Open Borders or Alliance expiry](diplomacy-treaties.md).

Revision 99 [evacuates aircraft](air.md#city-ownership-transfers) when a city
transfer invalidates basing at its Aerodromes or Airstrips.

Revision 100 enforces a major civilization's borders when it completes
[Early Empire](diplomacy-treaties.md) and relocates units whose access ends.

Revision 101 applies [Military Organization](policy-configuration.md) to Great
General movement. Standalone Great People refresh their movement at the start
of their owner's activation. Nonstandard movement allowances are optional saved
fields within Game schema 35.

Revision 102 fills [gaps in founding territory](city-economy.md) with nearby
neutral plots when the first ring meets a foreign border or the map edge.

Revision 103 relocates units that lack access to territory transferred by a
[city deal](diplomacy-treaties.md), after both sides' terms take effect.

Revision 104 uses [Gathering Storm Aerodrome capacities](air.md), with two base
slots and one more per operating Hangar and Airport.

Revision 105 requires an operational Aerodrome for [aircraft recruitment](air.md)
and bases newly recruited aircraft there or at that city's City Center.

Revision 106 grants [Supply Convoy movement](tactics.md#supply-convoy-movement)
at the owner's activation start and saves it in the unit's movement allowance.

Revision 107 gives [Support units](tactics.md#surface-stacking) their own slot
alongside friendly combat units and Civilians for movement and deployment.

Revision 108 requires an operating local Armory for [Military Engineer
recruitment](production.md). An active order keeps its work during an
interruption and waits for the building to operate again before completing.

Revision 109 deploys land combat units recruited by a city at its operating
[Encampment](production.md), with City Center deployment as a fallback.

Revision 110 adds [three-unit Escort Formations](tactics.md#escort-formations).
Game schema 36 stores the companion IDs on the anchor and an anchor reference
on each companion.

Revision 111 expels eligible units of a [new aggressor](diplomacy-treaties.md)
from an established major border. Accepted Joint Wars apply the same placement
rule after both sides' terms settle.

Revision 112 checks surface unit placement after an accepted [Loyalty
flip](governors-citystates.md). It relocates units that cannot stay in the
recipient's territory.

Revision 113 evacuates aircraft from [occupied airfields](air.md#airfield-occupation)
and closes those sites to basing, deployment, and extended-range Paradrop.

Revision 114 separates [surface stacking](tactics.md#surface-stacking) for
land combat units, embarked combat units, naval units, and friendly aircraft.

Revision 115 applies [base-specific aircraft recovery](air.md) at activation
start and enables Ground Crews recovery for eligible idle patrols.

Revision 116 uses dedicated [Trader movement](trade.md) and City Center
deployment. Traders share tiles with other units, and an idle Trader can
transfer to an owned City Center.

Revision 117 grants [aircraft sight](air.md) from fighter patrols and from
Aircraft Carriers carrying aircraft.

Revision 118 uses [embarked defense](tactics.md) based on the owner's era,
checks attack eligibility against embarked units, and limits their recovery
to friendly waters and qualifying full-recovery effects.

Revision 119 resolves [city-state border access](governors-citystates.md)
after suzerainty changes and relocates surface units whose access ends.

Revision 120 allows standing routes to [pass through occupied tiles](movement.md#passing-through-occupied-tiles)
when the full formation can reach a legal stop in the same activation.

Revision 121 gives [Great People civilian occupancy](culture.md) and applies
that placement rule during movement, recruitment, transfer, and retreat.

Revision 122 applies [Flanking and Support](tactics.md)
only to eligible melee encounters, with distinct rules for neighboring units.

Revision 123 resolves [Alert](unit-orders.md) for based aircraft using local
sight from their home base and enemies already disclosed to their owner.

Revision 124 resolves [territorial access after peace](diplomacy-treaties.md)
for a committed deal and the city-state wars ended by its alignment.

Revision 125 applies Great Person civilian occupancy to [Airlift](air.md)
and [Spec Ops Paradrop](tactics.md#spec-ops-paradrop) landings.

Revision 126 checks [City-State liberation placement](military-capture.md)
after Envoys and peace settle, including the liberator's military in the City
Center and first ring.

Revision 127 deducts [visitors drawn by living rivals](culture.md) from
domestic tourist totals used for Culture Victory and cultural dominance.

Revision 128 checks [Diplomatic Victory](congress.md) at the start of the
eligible major civilization's own activation.

Revision 129 tracks [road and Railroad damage](tactics.md) separately from
improvement damage, district damage, flooding and fallout. The Rust model
field is `Plot.route_pillaged` and the JSON key remains `pillaged`.

Revision 130 gives newly generated [eligible continents volcanoes](environment.md)
using the Map Random Seed. Loaded boards and hazard records are retained.

Revision 131 uses the launch platform’s delivery strength and the strongest
eligible battery’s [Anti-Air Strength](air.md) to resolve missile interception.

Revision 132 requires [Condemn Heretic](religion.md) to target a visible foreign
religious unit on the same tile. Surface military and religious units can share
a tile under the ordinary movement and border rules.

Revision 133 generates [Coastal Lowlands](environment.md) on 45% of eligible
maritime shore tiles, rounded to the nearest whole plot. Saved hazard metadata
remains authoritative on load.

Revision 134 uses stepped [espionage success probabilities](espionage.md)
for public estimates and mission resolution. Hidden defenses affect resolution.

Revision 135 applies [drought damage](environment.md) to Food yields and
food-related improvements. Construction and repair permissions read the existing
per-plot drought deadline.

Revision 136 records [Natural Wonder discoveries](space-race.md) when
Launch Earth Satellite completes. Discovery uses the saved geography history.

Schema 37 and revision 137 save [Siphon Funds](espionage.md#siphon-funds)
income accrued by active missions and outstanding city losses from successful
missions. The previous duration field is removed. Older snapshot contracts
reject rather than reconstructing past city income.

Revision 138 checks [Domination Victory](capital-identity.md) against
established capital claims and living major civilizations.

Revision 139 requires [Theological Combat](religion.md) attackers to afford
the adjacent terrain edge and updates embarkation when they advance after a kill.

Revision 140 applies [immediate defeat](tactics.md) when hostile capture takes
an unfounded major civilization's last Settler. Decision publication checks for
surviving major civilizations after each automated movement step.

Schema 38 and revision 141 record each plot's river flood history for
[Great Bath Faith, river floods and Dams](environment.md). Policies see the
yield on currently visible tiles. Older snapshots omit the flood history that
determines this yield and are rejected.

Revision 142 finishes the game once the last major civilization is eliminated.
A winnerless extinction snapshot can retain an eliminated last actor. The saved
actor ID must still refer to an existing player.

Revision 143 gives [moving storms](environment.md) terrain-specific origins,
severity-dependent footprints and a continuous path over two movement rounds.
`DisasterKind::storm_name` reports the storm name for a given severity.

Revision 144 awards [exploration Historic Moments](geography.md#exploration-historic-moments)
for first sight contact with a major civilization, meeting all living rivals,
and revealing a plot in every map column through exploration.

Revision 145 awards [conquest Historic Moments](military-capture.md) for taking
the last city of a major civilization and for qualifying returns to the founder.
The founder's claim is keyed to the city-center plot.

Revision 146 tracks [disaster fertility](environment.md) that climate
desertification can remove. Snapshots retain the existing `weather_fertility`
key for the subtotal. Visible hazards report only the resulting yields.

Revision 147 applies [Foment Unrest](espionage.md#foment-unrest) at mission
completion. Ownership changes from Loyalty loss settle at the next round
boundary, using the city's ongoing Loyalty change.

Revision 148 models the three [Nuclear Accident](environment.md) severities.
Recommission Nuclear Reactor repairs the installed plant after cleanup and
resets its age. The owner can read Reactor Age in the city's power breakdown.

Revision 149 applies [ongoing fallout damage](air.md) once when the unit's
owner ends their turn. Weapon and reactor fallout retain their own lifetimes.

Schema 39 and revision 150 save the active deadlines of ordinary [volcanoes](environment.md).
Observers see the activity of visible sites. Each volcanic Natural Wonder can
produce one natural eruption per round across its entire footprint.

Revision 151 sets [Era Score targets](environment.md) using the World Era and
[Game Speed](game-speed.md). Targets stay fixed through the current World Era.

Revision 152 scales [border growth and tile purchase costs](city-economy.md)
by Game Speed. The Culture bank and the two acquisition counters keep their
existing units.

Schema 40 and revision 153 save the [Forest Fire](environment.md) phases.
Burning and burnt vegetation have separate deadlines. Units take fire damage
at their owner's turn settlement.

Revision 154 makes Chiefdom earn [Influence toward Envoys](governors-citystates.md)
and scales the award threshold by Game Speed. The owner sees the current
threshold, bank, rate, and award size.

Revision 155 scales the [Exoplanet Expedition destination](space-race.md) by
Game Speed. Progress stays in whole light-years. The owner sees the exact
destination in hundredths of a light-year after launch.

Revision 156 scales [City-State levy](governors-citystates.md) Gold prices and
durations by Game Speed. Active levies retain the recorded charge and expiry.

Revision 157 scales regular and Special Session [World Congress](congress.md)
vote prices by Game Speed. Ballot quotes and limits use the same price as
execution, and refunds use the Favor actually paid.

Revision 158 scales [strategic stockpile capacity and upfront unit resource
costs](unit-economy.md) by Game Speed. Production retains the committed payment
and the owner's observation carries the speed used to price upgrades.

Revision 159 scales [Research Alliance Eureka intervals](diplomacy-treaties.md)
by Game Speed. Participants see the current level and next threshold derived
from the existing saved progress.

Revision 160 scales strategic resource costs for [Lagrange Laser
Stations](space-race.md) and [device projects](air.md) by Game Speed. Lagrange
investments retain their committed payment. Device projects check the owner's
shared stock again before completion.

Revision 161 scales the proposal duration range for [negotiated diplomatic
agreements](diplomacy-treaties.md) by Game Speed. Committed offers retain their
duration in rounds. The accepted duration governs installments and expiry.

Revision 162 sets [Barbarian Raid](npc.md) rosters and spawn intervals from Game
Difficulty. Active raids retain their pending count and next due round.

Revision 163 applies variable [Flood Barrier upkeep](environment.md) to treasury
settlement and diplomatic installment budgets. Both use the current owner's
unsubmerged Coastal Lowlands and sea level.

Schema 41 and revision 164 add ordinary [Meteor Showers](environment.md). Live
Meteor Sites are saved on the affected plot's environment record. A successful
Heavy Cavalry grant consumes the site and records the unit's strategic resource
exemption through the existing unit lifecycle.

Revision 165 limits ordinary [Barbarian Outpost](npc.md) spawns to common
trainable units and preserves the dedicated mounted specialists.

Revision 166 scales the one-time Faith from [Initiation Rites and God of
War](religion.md) and the first-conversion [Science from Fez](shared-conversion-rules.md)
by Game Speed.

Schema 42 and revision 167 record the city owner on conversion events and use
the issuer's current religious majority for [City-State conversion
quests](citystate-quest-lifecycle.md). A queued event cannot resolve a quest for
a new owner after a city transfer.

Revision 168 scales Gold from the [Loot and Boarding promotions](tactics.md)
by Game Speed, including the Loot reward shared with eligible Enkidu allies.

Revision 169 scales [Pantheon founding](religion.md) by Game Speed using the
same Faith cost for action availability, validation, and payment.

Schema 43 and revision 170 add [Sea Ice](environment.md), including the climate
state's scheduled thaw phases for remaining tiles. The [Tilted Axis map
profile](geography.md) uses that terrain feature in its polar sea.

Revision 171 collects [Tribal Villages](npc.md) on neutral tiles claimed by
cities or Culture Bombs. Unit-specific rewards require a visiting unit, and
collecting a village grants the Historic Moment during the Ancient World Era.

Revision 172 scales [Alfred Nobel’s recruitment credit](great-people.md) by
Game Speed. Faith patronage charges the current candidate’s price before
advancing the race.

Revision 173 generates [polar Ice on ordinary ocean maps](geography.md)
according to the Map Random Seed and Temperature while preserving existing
naval connections and coastal approaches.

Revision 174 applies [unit modifiers to theological combat](query-model.md)
from current city ownership, operating buildings, completed wonders, and
the owner's founded religion through the shared unit modifier query.

Revision 175 applies [Level 3 Cultural Alliance sharing](diplomacy-treaties.md)
to recurring Civic income and Tourism pressure from the ally's current city
output. Both shares use the current alliance and city owners.

Revision 176 scales [military capture population loss](military-capture.md)
with the captured city's size and preserves the Great Turkish Bombard
exemption.

Revision 177 places [polar Ice](geography.md#polar-sea-ice) before ocean start
selection. Kupe's Settler and escorts deploy on reachable open Ocean without
changing Ice placement for the same map seed.

Revision 178 applies [Recruit Partisans](espionage.md#recruit-partisans) pillage
on success even when no units can deploy. A pillaged Neighborhood blocks new
Recruit Partisans operations across the city when reflected in spy intel.

Revision 179 rejects [unsupported legacy modifier target and effect pairs](query-model.md)
when constructing a simulator or importing a snapshot.

Revision 180 applies [Trader protection](trade.md) from nearby Mandekalu Cavalry
and Biremes according to the Trader's current route leg. It also aligns military
unit and visible Trader eligibility between plunder discovery and execution.

Mechanics revision 59 saves optional Map Random Seed provenance and a marker for
district reservations with a fixed Production cost. The saved RNG streams and
each reservation's recorded basis remain authoritative. The revision also
includes the shared Great Person point conversion, foreign city impact gate for
Nuclear Emergencies, and the public city yield percentage query fix.

Mechanics revision 58 saves an optional destination on each research track.
Policies receive the disclosed unfinished graph and can derive the route to an
eligible destination. The saved Start Era governs opening grants and founding
rules. Start Era fields are optional for Ancient. A resolved turn limit of zero
represents No Turn Limit and requires Score Victory to be disabled.

Mechanics revision 57 adds a saved list of waiting city Production orders in
`ProductionBank.queue`. An empty list can be omitted. The active item is still
stored in `City.production`. The revision also covers the ordinary Disaster
Intensity setting, Military Alliance sight sharing, and Airstrip admission.

Schema 24 adds `diplomacy::Quest::DestroyBarbarianOutpost(PlotId)` and
`diplomacy::State.quest_failed_era`, distinct from successful quest history.
Use the camp lifecycle API to remove targets; direct public-container edits are
trusted fixture construction. `ImprovementDef.automatic_fortification` and
`flight_tourism_source` are immutable capabilities included in rules identity.

`culture::culturally_dominates` derives current directed status; temporary
`DominanceFacts` batches tourist queries without storing another authoritative
counter. Owned ready spies expose defaultable `espionage::Observation.mission_turns`
estimates. Started missions retain their recorded due dates.

`environment::renewable_generation` reports source-specific current generation
before demand clipping. Power and Biosphère Tourism share installation eligibility;
conversion consumes the installed wonder capability and city-local generation.

Schema 25 requires every ordinary Archaeologist to have one valid, unique
source-city entry in `culture::State.archaeologist_museum`. Current operational
museum vacancies determine its charges. Unbound older/manual states reject;
loading never infers a recruiting city from present position. Checked acquisition
and source-city grants preflight capacity before the trusted unit factory.
Owned `CultureActionFacts.archaeologist_homes` restrict excavation destinations.
See [museum lifecycle](archaeology.md) for loss and pending-grant profiles.

Schema 26 requires `culture::Site.kind` (`Antiquity` or `Shipwreck`) and renames
the depletion ledger to `exhausted_sites`. No legacy alias/default reconstructs
site identity from current terrain. `site_kind_revealed` supplies actor-local
civic permission; visibility is separate. The culture-owned `exhaust_site`
transition couples removal and depletion for excavation and neutral destruction.
Only extraction grants rewards. See [shipwrecks](shipwrecks.md).

Schema 27 requires each promise's `source_occurrence`, a one-based ordinal in
its directed offender/victim/kind incident series. Incident history is append-only;
round timestamps are not occurrence identities. Missing or inconsistent bindings
reject on loading. The latest resolved undertaking enforces offenses without
reviving older rows after expiry. `MovementCapabilities.archaeologist_borders`
is a derived owned permission, defaulting false for sparse observations; it grants
neither a treaty nor friendly territory. See [foreign archaeology](foreign-archaeology.md).

`GovernmentDef.abilities` holds bounded immutable project, culture, power,
production, strategic-income, Tourism and unit-combat declarations. Missing
abilities default to none; queries never infer perks from a stock key. Generic
amenity and yield modifiers retain their existing owner. The derived power
breakdown field formerly named `synthetic_technocracy` is now `government`.
See [tier-four governments](tier4-governments.md).

Schema 28 requires each player's `government_history` adoption counts and
`government_phase` (`Stable` or `Anarchy { remaining_owner_settlements }`).
The chosen `government` remains its actual identity; `active_government` returns
no benefit-bearing government during anarchy. A zero counter remains suppressed
until the next own incoming activation. Missing history, unknown/zero-count
entries, impossible intervals and nonempty anarchy policy loadouts reject.
Generated national income is filtered at its existing credit paths; transfers,
refunds, upkeep and non-yield research grants retain separate semantics.
See [government switching](government-switching.md) for the timing profile.

Mechanics revision 32 connects Basil's typed land-cavalry city-damage permission
to existing wall and HP damage. It adds no snapshot fields or random draws;
the current majority is assessed during each attack.

Mechanics revision 33 applies Sultan Saladin's personal multiplier in ordinary
military flanking. Existing support and religious-combat consumers remain in
their domains. This adds no stored state or RNG draws; combined bonus arithmetic
follows the documented [combat profile](sultan-saladin-combat.md).

Mechanics revision 34 connects Bakuhan to recurring Tourism. One shared
rival-route modifier cancels the normal route bonus while retaining other
bonuses. After Flight, eligible capital-area cities contribute district Tourism
through the existing source collector. No extra Game fields or random draws are
introduced. See [Tokugawa Tourism](tokugawa-tourism.md) for the district and
capital lifecycle profile and direct-grant exemptions.

Mechanics revision 35 separates city-local Science from recurring empire
Science. `query::city_yields` exposes the local amount;
`query::player_recurring_science` is the current-state national preview.
Settlement sums frozen city/founder/pre-founding inputs, then applies the
additive empire rate once. One-time research credit, boosts and discoveries
retain their separate paths. Preview and settlement share arithmetic; previews
do not simulate future upkeep. See [Babylon/Hammurabi](babylon-traits.md).

`BuildingEffect::FreshwaterPlotFood(i32)` is an installed, operational plot
capability in hundredths. Stock Palgum supplies it and excludes the Water Mill's
farm-resource Food effect. Runtime queries do not infer it from a building name.
`WaterHousing` adds derived `Lake` and `Oasis` trace categories; no Game fields
are added. Free first-district building grants reuse construction eligibility,
including installed/pillaged replacement families, without an affordability gate.

Mechanics revision 36 uses `religion::empire_majority` for current owned-city
majority faith, shared by Tourism and El Escorial. `Player.religion` remains the
founded religion; a religious unit carries its own faith separately. El Escorial
uses its installed trait for full removal, including rival fractional pressure,
and compares nonempty empire majorities for its existing +5 combat bonus.
Charges, lifecycle and the general pressure model retain their existing owners.
No new Game fields are added. See [Philip II](philip-inquisition.md).

Mechanics revision 37 adds installed improvement context effects, district-family
adjacency, resource-free placement and pillage rewards. `Plunder` is a rules data
type reexported by tactics; explicit zero reward remains a supported pillage
transition, while a missing reward contract can reject. Resource checks use actor
knowledge and do not invalidate retained improvements after strategic revelation.
Unit definitions own nearby religious support and capture conversion capability.
Capture snapshots faith/war/holy-city facts before the shared transfer kernel,
then applies religion effects with actual converter credit and separate founder
consequences. The existing first-conversion dedication and base moment recorder
award once each. No Game fields or RNG draws are added. See [Spain](spain-content.md).


`Command::ImproveTile {builder,plot,improvement}` requires an explicit target.
`ImprovementDef.work_target` controls under-unit or adjacent work. Its spacing,
feature, pillage/removal and workability declarations govern the shared
assessment. Base `tourism` and `adjacency_effects` use hundredths.
`UnitDef.worker` owns nonconstruction work permissions; `Unit.inherited_worker`
preserves earned capabilities after upgrades. Observation's optional `worker`
field contains public `visibility::WorkerFacts`, including bounded local
construction permission. These are derived facts, not authoritative game state.


`Unit.activity` records Idle/Active/Attacked independently of movement and attack
budgets. `UnitDef.can_fortify` governs ordinary stance eligibility.
`territory::Territory` classifies the relation used by upgrades and recovery;
it does not change plot ownership. `air::base_info` now returns an optional
territorial owner as its tuple's first field, so an unowned Airstrip is a valid
base. Rules-aware observations publish optional `domains.air_rebase` permissions
for known bases and ready owned aircraft. Missing permission context grants no
rebase command.

`domains.tile_purchases` supplies current purchase permission and price for
known local lots adjacent to owned city territory. It is separate from remembered
tile records and exposes no hidden owner or blocking reason. Missing permission
facts omit purchase commands and mark the CityEconomy action domain incomplete.


`UnitDef.can_harvest_resources` declares current bonus-resource harvesting
permission independently of ordinary construction. Stock Builders and Military
Engineers enable it. It defaults to false when omitted from serialized definitions
and is not earned military-maintenance state. That permission adds no Game field; the current snapshot contract is stated above.


Schema 17 replaces `Unit.asleep` with `Unit.standing_order`, a
`StandingOrder::{None, Sleep, Alert, Fortify}` intent. Public `Unit::needs_orders()`
is policy attention; legal explicit commands remain available. Wake does not
restore budgets or mark activity. `UnitDef.can_alert` is independent of ordinary
fortification permission and defaults to false when omitted from definitions.

`Plot.original_vegetation` is `OriginalVegetation::{Absent, Intact, Removed}`;
the latter variants carry a restricted `VegetationKind`. `Plot.feature` remains
current terrain truth. History initializes only for fresh maps and is never
inferred during snapshot loading. Invalid intact/current-feature combinations
reject. Independent environment clearing counters are removed; climate derives
original/lost totals from plot history. `domains.derived_appeal` and
`domains.planting_sites` are optional bounded observation facts for visible owned
plots and owned Builders; absent context grants no dependent planting/park choice.
Raw `Plot.appeal` remains a modifier, not the derived total.

Religious state and observations use `pending_unit_grants`, replacing the
wonder-specific queue name. `PendingReligiousUnit.religion` optionally records a
committed district gift's completion-time faith. Referenced religions must exist;
blocked deployment preserves the commitment and later promotion decisions.


`DistrictLayout::{SinglePlot, NavalPassage{ports:[PlotId;2]}}` and
`WonderLayout::{SinglePlot, Canal(CanalPlan), Bridge{axis:u8}}` carry physical placement identity.
`World.wonder_sites` maps stable plots to `WonderSite {city,kind,layout,status,
admitted_feature}`; invested work remains in the city bank. Installed
`DistrictDef.naval_passage` and `WonderEffect::{Canals,PreserveFeature}` supply
the corresponding capabilities. [Site lifecycle](wonder-sites.md) and
[Canal geometry](canals.md) specify admission and state validation.


`TradeRoute.path_domains: Vec<trade::RouteDomain>` retains the selected Land/Sea
domain for each path tile; owned route views and previews carry the same domains.
Channel routes require complete itinerary domains. Legacy handcrafted nonchannel
fixtures can omit the vector and infer ordinary terrain domains. The runtime
records domains for every new route; schema 20 introduced these itinerary facts.
The current snapshot contract is stated above.
`trade::Preview.yields_complete` explicitly marks omitted foreign infrastructure
trait facts; established owners receive their actual income aggregate.


Schema 21 adds `WonderLayout::Bridge {axis}` and required
`Game.research_layout`. `Ruleset.future_layout` declares membership, entry
anchors, terminal sequence and layer cost increment; Game stores generated node
layers, base costs and prerequisites. Loading validates those facts without
regeneration. `query::{can_research,research_cost}` require rules, Game, owner,
key and civic/technology context. Hidden Future prices return `None`; there is
no partial player-only fallback. `domains.research_layout` projects only revealed
research facts for external policies. See [generated research](future-layout.md).


`Board.cliff_edges` stores canonical physical shoreline edges. Each player
retains observed present/absent edges in `known_cliff_edges`; absence from that
map means unknown. Observation projects that memory rather than hidden terrain.
Standalone `PersonLocation::OnMap` stores its `embarked` surface independently
of the underlying plot, so a bridge deck and its underpass remain distinct.
See [shoreline cliffs](cliffs.md) for movement and serialization contracts.


City transfer takes `Ruleset` explicitly: `engine::transfer_city(rules, game,
city, recipient)`. The structural ownership change and installed improvement
owner-change consequences complete together. The same operation serves conquest,
loyalty, liberation and diplomatic transfers. `ImprovementDef` owns optional
`destination_route_yields` and `owner_change` rules; absent fields mean no such
effect. See [Feitoria](feitoria.md).

`SystemsState.bankruptcy` retains the last unfunded budget and actual pending
installment cashflows. These are historical settlement facts; queries do not
recompute them from a surviving army or mutate them. See [bankruptcy](bankruptcy.md).


Schema 29 records `ReligionConverted` with `actor: Option<PlayerId>` and a
concrete `religion::ConversionSource`. Passive pressure has no invented actor;
founder-owned belief, dedication and quest effects remain independent of the
converter. The canonical Fez actor/city history now records qualifying conversions
before suzerainty as well as rewarded ones. Earlier snapshots reject rather than
reconstructing an event's cause or first-conversion history. Mechanics revision
38 routes existing sources through one majority-transition consequence kernel,
with repeat wartime moments and separate holy/war identities. See
[shared conversions](shared-conversion-rules.md) for the explicit source,
recurrence and Taj profiles.


Mechanics revision 39 adds bounded Tier 1–3 government clauses to
`GovernmentDef.abilities`; active-government resolution remains the suppression
boundary. Contextual city/housing, unit production, XP, Great Person points,
trade/alliance/influence/weariness, Favor and purchase calculations consume
installed facts without stock-name fallbacks. Currency discounts use the
existing advertised-price/admission/debit paths. `rock_bands::purchase_cost`
now takes `&Ruleset` before `&Game` and actor. No authoritative Game fields were
added. See [ordinary governments](ordinary-governments.md) for supported price
scope, explicit rounding/operationality profiles and deferred lifecycle rules.


Schema 30 requires installed `GovernmentDef.tier` (0–4), each player's
`last_adopted_government_by_tier`, and player/Plaza-slot lifetime title history
in the ordinary-content state. Adoption counts still determine return-anarchy;
the new map retains ordering that counts cannot recover. `legacy_cards` remains
the sole earned-card ledger. Invalid/missing tier identities and multiple physical
Plazas reject; old snapshots are not repaired by guessing past governments.
Mechanics revision 40 uses this same installed tier for envoy influence.

A shared district teardown removes physical references, dependent commitments
and district-owned auxiliary state; culture retains destroyed Work records via
its existing tombstones. Every ownership-change path removes Plaza-family
infrastructure before inherited benefits are queried. Trusted grant/production
helpers may queue completion callbacks, whose government choice is evaluated at
dispatch; standard checked commands settle before publishing the next decision.
See [Plaza lifecycle](government-plaza-lifecycle.md) for source/profile limits.


Schema 31 requires `Player.free_configuration`, one unconsumed configuration
opportunity. Rules own `political_configuration_pricing`; stock provisional
hundredth-Gold coefficients are 10,000 base and 500 per distinct completed civic,
speed-scaled upward. This chosen curve is not an official or calibrated equation.
Mechanics revision 41 covers opportunity triggers/expiry, paid configuration,
complete loadouts, mandatory external repair and fresh card eligibility.

Government and policy quotes distinguish command kind: card repair is free while
an invalid/empty loadout does not waive another government switch's price.
Prepared targets are disjoint Government/Policies variants carrying one validated
debit. `SetPolicies` requires a changed, distinct, eligible, fitting maximum-feasible
set; a changed empty repair is legal when maximum fill is zero. Owned policy views
provide both quotes, maximum cardinality, repair and effect-suspension facts.
Missing quote/world-policy context grants no permission or free price.

Pending invalid/obsolete/overcapacity cards remain serializable for external
repair. Fresh effects omit ineligible cards; structural overcapacity suspends
all card benefits until repair, while valid underfull cards retain eligible
benefits. Player-only pure kernels require caller-validated card identities;
Game/observation adapters provide those identities. See
[political configuration](policy-configuration.md) for timing, pricing and
suspension profiles. All major choices remain external and NPC policy is separate.

Schema 32 adds `diplomacy::State.quest_war_suspended`, an issuer/recipient
pair set cleared only for peaceful pairs at a shared World Era transition.
Quest success/failure consumes the matching pending objective before reward
callbacks. Final-city loss discards a city-state's pending requests at the
canonical city-loss boundary. Fresh-state defaults do not migrate previous
snapshots or reconstruct missing war history. See
[quest lifecycle](citystate-quest-lifecycle.md) for the supported profile and
remaining unit-availability limitations.

`UnitDef.obsolete_technology` and `obsolete_civic` are optional immutable research
keys. Either researched cutoff blocks new generic acquisition.
`unit_economy::availability` separates identity, unlock, cutoff and acquisition
mode; `UnitAcquisition::Specialized` requires the owning domain action.
Acquisition and TrainUnit offers share these facts, while affordability remains
separate. Production owns migration and retained payments; research/round
orchestration invokes it without transferring queue ownership to diplomacy.
Unit availability was added at mechanics43 with Game schema32 unchanged. The
current mechanics revision and installed rules identity reject older contracts. See [unit availability](unit-availability.md).

`UpgradeUnit` now prepares one field upgrade to the latest consecutively
researched actual-owner successor. Selection resolves each replacement before
checking its own unlock; locked later edges stop traversal, while invalid
references/cycles reject. Original-to-final funding is quoted once, without an
earlier affordable fallback. Existing execution and exact final-kind acquisition
callbacks run once. Mechanics44 keeps Game schema32. See
[field progression](unit-progression.md) for the inferred public-reference policy
and remaining acquisition/production limitations.

Compiled `PersonDef.activation_site` metadata separates retirement eligibility
from reward effects. Contextual Scientist options use culture-local facts for the
visible district physically under the owned person; foreign artifact inventories
are excluded. Authoritative and observation preflight share the typed predicate
and installed district-family metadata. Plot/District/City aliases must identify
that same site. Logical installed inventory survives temporary building pillage.
Reward-only retirement does not flush unrelated city production. These compiled
roster/transition changes require mechanics45; Game schema32 remains. See
[Scientist sites](scientist-activation-sites.md) for supported access and ownership
profiles and public-source limitations.

Mechanics46 retains Game schema32 and moves installed national city-state policy
income out of capital-local `query::city_yields`.
`ordinary_content::policy_recurring_yields` exposes fixed national income;
`query::player_recurring_culture` joins the existing Science preview. Recurring
Culture factors apply once before civic credit, without changing local border
growth or instant rewards. Settlement and installment budgets share the fixed
Gold query. See [city-state policy income](citystate-policy-income.md) for scope,
ordering and remaining modifier-composition limits.

Mechanics47 retains Game schema32 and uses installed
`BuildingEffect::CityTradeCapacity` for nonstacking ordinary city sources.
The initial slot requires installed, completed Foreign Trade. Ordinary new
trade-capable unit selection/resumption/purchase counts all owned trade-capable
units; route establishment continues to count active routes. Existing routes and
selected production follow the explicit continuation profile.
`ConstructionFacts.trader_capacity_available` is an optional owner-wide fact;
missing imported context omits affected choices and marks the primitive domain
incomplete. See [ordinary trade capacity](ordinary-trade-capacity.md).

Mechanics48 retains Game schema32 and gives specialist behavior explicit
definition authority: `DistrictDef.specialist_yields: Option<Yields>`,
`BuildingDef.specialist_slots`, and `specialist_yield_bonus`. Missing capability
fields default to no role/slots/bonus. The shared district capacity helper drives
assignment and observation choices; operational local bonuses reach ordinary
city yields once. Repair does not restore clamped assignments automatically.
See [city economy](city-economy.md) for current stock families and power/lifecycle
interpretations. Rules identity includes the installed fields and mechanics.

Schema33/mechanics49 adds required `systems.district_pricing` history. Fresh setup
initializes it; explicitly fresh typed `State::Uninitialized` fixtures can enter
through `Simulator::new`. Snapshot restore rejects missing/uninitialized history
and incomplete owner coverage, preserving valid zero/delayed totals. Prior
snapshot identities are incompatible; history is not reconstructed on restore.
`DistrictDef.research_scaling`, `discount_count`, and typed `discount` separate
pricing from population capacity. `District.construction_cost` remains the sole
existing-site price. Owner construction facts project fresh pricing context;
missing/invalid context marks choices incomplete and omits fresh purchases.
See [district pricing](district-pricing.md) for timing and purchase profiles.

Schema34/mechanics50 replaces `Work.location: Slot` with
`WorkLocation::Slotted(Slot) | Reserve { owner }`. Use its optional slot/current
owner accessors instead of inferring ownership from creator origin. Reserves are
owner-only, have no slot effects, and can be placed by a legal external MoveWork.
Art age constraints remain; reserve Artifact placement has no museum-fullness
requirement. Existing snapshots require the new version/rules identity.

Common city transfer preflights infrastructure families, inventory and commitment
rekeys before mutation. Surviving sites retain identity, damage, quote and complete
investment receipts; selections clear for external continuation. Actual removal
uses existing cleanup. Unsupported automatic Free Cities transfers reject at
state/admission boundaries, including due spy unrest. See
[ownership normalization](captured-infrastructure.md) for removal, research,
unfinished-site and reserve profiles; conversion is not construction.

Mechanics51 retains schema34 and adds optional
`Governor.established_departures: BTreeMap<CityId, u32>`. Departure timestamps
are the sole return-memory authority; current assignment/establishment and
neutralization recovery keep their existing deadlines. The immutable
`return_establishment_delay(city, turn)` derives the governor kind's threshold
and returns `None` for unknown kinds. Structural validation checks remembered
city identities and timestamps. Otherwise compatible values omitting history
default empty, without reconstructing past tenure; snapshot envelope identity
checks still apply. Filtered observations omit fogged foreign memory, so an
absent foreign entry is not an authoritative full-delay quote. See
[governor establishment](governor-establishment.md) for the numerical profile.

Schema35/mechanics52 replaces writable `City.walls` with required
`outer_defense: OuterDefense` injury/history and `outer_repair_remainder`.
Remaining HP and capacity are derived; `CityView.walls` remains a public bar.
`District.fortification` is present exactly for installed defensible roles;
missing restored components reject rather than being reconstructed. Rules declare
`DistrictDef.defensible` and typed `ProjectDef.recovery`. Ordinary and air
targets now include District, with externally selected DistrictRangedAttack.
`CombatContext.opponent` is one tagged target with derived unit/city/site accessors.
Old snapshot schemas are incompatible with the changed defense authority. See
[fortifications](fortifications.md) and [military capture](military-capture.md)
for supported participants, cooldowns, production accounting and explicit profiles.

## Turn settlement and decision publication

A legal End Turn settles the outgoing player's economy before transferring
control. Resource income and Power are settled first. City yields and
item-specific Production rates are then sampled for every city before any city
grows or completes an item. Completion events settle before player upkeep, so a
district completed this turn can contribute to the same turn's Great Person
points. Bankruptcy accounts for income and costs recorded through upkeep before
the outgoing government's settlement advances. [Economy and activation ordering](../src/engine/turn.rs) ·
[Completion and upkeep tests](../tests/activation_lifecycle.rs)

When the living roster wraps, the round counter advances and the ordered round
systems run. Religion and Loyalty read effects of Production already settled
during that round. Round effects can change the living roster, so the engine
selects the incoming player again after those effects and checks for the end of
the match before resetting readiness. Only the incoming activation resets
movement and attack allowances. [Round systems](../src/systems/upkeep.rs) ·
[Project timing tests](../tests/district_projects.rs) ·
[Revolt and readiness tests](../tests/activation_lifecycle.rs)

Decision publication drains semantic events, reconciles entities, refreshes
visibility and applies research triggers until there is no work left in those
passes. Standing movement orders can advance after the new activation is
published or after a mandatory decision is cleared. They pause when a decision
blocks movement and publish the consequences of each committed step.
[Publication](../src/engine/events.rs) · [Standing order interaction tests](../tests/unit_orders.rs)
