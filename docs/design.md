# Independent simulator architecture

This project is a clean-slate Civilization VI-inspired strategy simulation. Its first rules are approximate, based on memory and public descriptions. It does not use original engine code or reverse engineering and does not claim exactness. Its objective is a useful, broad, deterministic arena in which external policies make every major player's decision. The original c6 exactness project remains separate.

## Objects and ownership

`Simulator` owns a mutable `Game` and an `Arc<Ruleset>`. `Game` owns all authoritative state without references: board, players, cities, districts, units, routes, diplomacy, religions, world progress, turn flow and PRNG streams. `Ruleset` is immutable declarative content indexed by stable string keys. Keys support readable snapshots and rapid content extension; resolved numeric registries can replace repeated lookup on measured hot paths later.

The current entity/domain model remains the architectural baseline. Lifecycle
operations own identity and reference cleanup; bounded typed plans carry prepared
transitions; pure queries derive current permissions and effects. Recent feature
work has not established a need for ECS or a general scripting/event framework.
When changing a legacy domain, move duplicated option/admission predicates into
one borrowed assessment and prepare the operation from it. Movement, acquisition,
espionage and ordinary combat use this pattern. This is incremental domain work rather than
a prerequisite rewrite of every command. The checked runtime boundary and the
preconditions on low-level mutators are stated in [the API contract](api-contract.md).

Typed integer IDs distinguish players, cities, districts, units, routes, religions and plots. Entity stores are dense vectors with tombstones: IDs increase monotonically, never reuse a deleted identity, and iterate in numeric order. Districts have their own store and cities reference district IDs. Districts own installed building keys and their individual pillage statuses. Improvements live on plots. Wonders have a separate plot-local optional definition key; World.wonders indexes each unique wonder to its owning city. Units derive capabilities and baseline combat/movement from their definitions, while mutable damage, movement, promotions, charges and religion belong to the unit instance.

The rectangular board uses odd-row offset storage with axial coordinate operations and optional east-west wrap. Plot IDs are row-major. Terrain, feature, resource, hills, road and ownership are explicit. Rivers are canonical shared plot edges, with a synchronized plot freshwater flag for convenient queries. A board yields unique neighbors in fixed direction order even on tiny wrapped maps.

## Stored and derived state

Store facts and commitments: owners, territory, population, food and production stockpiles, selected production/research/civic, health, policies, progress, citizen assignment, diplomacy, religious followers and pressure, trade duration, envoys, congress votes, governors, great person progress, wonder claims and victory progress. Store explored and visible knowledge separately from omniscient truth so observations can retain stale information without leaking unseen changes.

Derive tile and city yields, adjacency, housing, amenities, movement cost, legal placements, combat strength, visibility reach and available actions through pure query functions. Do not cache derived answers until profiling justifies an explicit invalidation design. Yields, money, research and production use signed i32 hundredths; one unit of yield is 100. Population, housing and amenities are whole counts. Movement definitions and modifiers use whole points, and runtime costs and allowances use exact quarters. Percentage arithmetic widens to i64 and truncates toward zero; yield sums saturate rather than depend on debug/release overflow behavior.

## Modifiers

Recurring wonder modifiers live in the granting definition. A rule selects a recipient kind, checks all of its typed conditions once for each source and recipient, then contributes its typed additive amounts and percentages. A rule can combine the same-owner, source-city, radius, feature and context conditions. A city supplies its current owner and center. A plot supplies its own location and terrain, and it must belong to the city in whose yields it will participate. A radius uses the completed wonder's physical plot and the board's wrap-aware distance.

Stock city yield grants, including the Colossus's Gold, use a local city rule. Broadway, Kotoku-in, Oxford University and Ruhr Valley declare their local city yield percentages with typed additive percentage operations. These percentages combine with other city percentages before rounding, happiness and Loyalty adjustments; their other wonder effects remain separate. The Colosseum combines Culture, Amenities and Loyalty in one rule for qualifying cities. Petra contributes its desert yields through city-aware plot composition, including Flight where the existing tourism rules apply. Additive city yields enter before the city percentage, happiness and loyalty adjustments. An amenities modifier contributes before the yield calculation assesses happiness. Loyalty uses the same wonder component in the public breakdown and round settlement. Wonder construction and completion grants, including the Colossus's Trader, still use placement and typed events.

Operating buildings can also declare city rules. The Monument grants its additional Culture at full Loyalty through a typed condition and additive operation; replacement buildings inherit that rule at installation. Building contributions retain their building, district, city, owner and rule index.

The evaluator resolves completed wonder sources and recipient facts from the current Game and the installed Ruleset. Contributions follow wonder key and rule order and identify their source and rule index. This assessment is derived on demand. Legacy custom definitions can still declare flat city yields with `WonderDef.yields` or use their supported typed wonder effects, including legacy local `WonderEffect::CityYieldPercent`. The flat yield field enters the same assessment as a local additive city contribution.

Urban Planning and God King declare city yield rules on their policy definitions. Evaluation uses the current owner's active policies and checks capital status for God King. Contribution records identify the policy and effect index. Both cards enter the flat city yield stage alongside legacy city yield effects.

Colonial Taxes declares its +10% Production and +25% Gold as typed city yield percentage operations. Its recipient condition compares the city's continent with its current owner's original capital continent through shared geography, failing closed when either fact is unavailable. Moving the current capital does not move this card's reference continent. Legacy custom `CityYieldPercent` effects remain supported, including their existing current-seat `ForeignContinent` condition. Policy percentages combine with other city percentages before rounding, happiness, Loyalty and item-specific Production rates; policy source attribution and ordinary eligibility apply to flat and percentage rules alike. The public player-facing name is confirmed by [Civilopedia](https://www.civilopedia.net/en-US/rise-and-fall/governments/policy_colonial_taxes/); this remains an independent approximate profile.

Tagma support uses the same ownership and wrap-aware radius checks as wonder rules. The aura selects eligible units and takes the strongest source independently for combat and religious strength. Agoge declares an additive Production percentage on its policy definition. The unit production evaluator applies it to orders whose unit class and era qualify, before rounding the resulting rate.

## Decisions and lifecycle

Commands are explicit player decisions and validate ownership, eligibility, resources and placement before mutation. External policies receive observations and semantic legal decisions; a random placeholder policy is acceptable for exercising the arena and is separate from engine mechanics. Neutral and NPC policies are explicit systems, not hidden substitutes for a major player's choice. Research, civic and production commitments persist until resolved. Turn flow identifies the active player and finished state. Upkeep advances deterministic rules and then yields to the next external decision boundary.

The implementation can cover eight main eras and a Future extension, unit movement and combat/capture, founding and citizen growth, housing and amenities, production and purchases, technology/civics and boosts, governments/policies, improvements and resource access, trade/diplomacy, religion, city states/envoys, congress, governors/great people, wonders/projects and victory progression. Coverage and simplifications must be described by actual implementation and tests; this design is not a claim that every subsystem is complete.

## Determinism, persistence and performance

The gameplay, map generation and placeholder policy streams have independent explicit SplitMix64 states. All random outcomes specify their consuming stream. This algorithm is independent of any native game RNG. Ordered maps/sets and stable store traversal avoid hash iteration effects. Snapshots serialize the complete owned Game with schema/rules identity and PRNG state; reloading requires the matching rules identity and supported schema. Snapshots are the simulator's format, not Civilization VI save files.

A flat plot vector and dense entity stores favor locality; commands update only affected state and query helpers iterate narrowly where practical. Preflight command validation once before mutation; avoid per-action whole-game clones. String content lookup is an initial tradeoff to revisit with measured hot-path costs. Reuse shared Ruleset allocation. Keep observations separate from authoritative state and make information leaks testable. Before optimization, establish deterministic replay, save/load continuity and representative complete-game smoke coverage.

## Transition and observation boundary

Domain state lives in `SystemsState` or directly on the entity it describes. Culture owns great person claims and tourism ledgers. Unsupported legacy command aliases reject, and no duplicate proposal, governor timer or Congress ballot state remains in the shared systems layer.

Commands validate before mutation. Authoritative transitions emit concrete `GameEvent` facts into `Game.flow`; a small fixed resolver applies semantic consequences, reconciles entities, refreshes knowledge and resolves one-time research triggers before publishing the next decision. Human-readable report strings do not control rules. Pending capture and civilian disposition choices remain serialized external decisions. Snapshot schema 7 adds typed outposts, scout and raider assignments, and tribal villages. Snapshot schema 8 stores one typed space race phase per player, including expedition distance and the permanent orbital station count. Snapshot schema 9 adds repeatable research completions. Schema 10 stores each player’s first-settlement plot, domination claim and independent current seat. Schema 11 stores each district’s installed buildings in a content-key ordered map with intact or pillaged status. A district-wide pillage suspends operation without changing individual building statuses. Construction and grants treat pillaged buildings as installed. Ordinary building effects and slots require an operational district and intact building. Conditional ordinary building abilities live in serialized `BuildingDef.effects`; the stock installer resolves replacement inheritance once after declarations. Runtime queries use each actual operating building definition, so custom keys, modified values and removed effects remain authoritative. The snapshot rules digest includes those effects. Unknown effect variants and malformed payloads are rejected during rules decoding. Score counts all installed buildings. Maintenance and existing construction milestones use individual building status independently of district-wide pillage. Schema 13 links both directional treaty baskets to the accepted offer that created their agreement. The reader checks the current schema version and immutable rules identity before restoring a game. Earlier schemas are rejected.

`CityView` and `UnitView` contain visible public facts and an optional exact owned entity. `observe_with_rules` adds each domain's redacted view. Its optional domain fields distinguish an unrequested view from a known empty collection. `Simulator::decision_frame` bundles one actor observation with the action space derived from it. Both supplied policies consume that frame, and sampling advances only their private policy RNG. The compatibility `Decision` also exposes deterministic representatives from the same action space. The rule-free `observe` conservatively exposes owned units. `observe_with_rules` applies the shared concealment predicate for foreign units.

Movement admission uses the actor's known terrain, occupants and budgets. Linked escorts assess both units. An admitted attempt can encounter a hidden obstruction during execution, spend the remaining movement, reveal the attempted plot with strategic resources still redacted, and return a typed `MovementOutcome` with `MovementResult::Stopped`. The step cost uses the same terrain and route rules in action discovery and execution. Worker construction now projects bounded reachable-site permission from the shared placement kernel; unrevealed resources remain redacted.

Construction shares borrowed facts and placement predicates between the truth query and observation path. A city keeps its selected order and per-item investments in separate fields. Starting an order records any strategic payment with the investment. A placed district retains its identity and its original quote through completion. Technology and civic tracks each keep a selection, per-item investments, and overflow. A boost credits its own item even while the player is researching another.

Map-size rule metadata is explicit and independent of custom board dimensions or player count. `GameConfig.map_size` defaults to Standard; the CLI exposes `--map-size` and an optional positive `--max-religions` override. The canonical Game stores these settings, and religious capacity follows the configured map preset (2 through 7), rather than inferring a cap from the roster.

## Architecture after the production refactor

The original entity boundaries held up. The main problems emerged in the operations across entities. A city's selected order used to stand in for a continuing investment, so a scalar progress field could express neither work on a paused order nor a strategic resource payment already made. The production bank models both facts. The placed district owns its location, status and historical quote. Acquisition preparation can then distinguish a new commitment, a resumed one and a separately funded purchase before changing the city.

The unit production multiplier previously depended on a chain of policy, civilization, religion and other feature-specific queries. The ruleset now declares the applicable contributions to that one calculation. A small production context supplies the city, unit and active effect facts. The evaluator owns applicability, stacking and rounding. A mechanic with durable state or a triggered consequence still belongs in its domain. Additional calculations should adopt a shared evaluator when their contributors actually share those semantics.

Eligibility and cost are domain rules. An observation supplies the facts a player is allowed to use. An assessment evaluates those facts and can produce a quote or a prepared operation. Execution evaluates against authoritative facts and applies the resulting operation, including payments and identity changes. Unit upgrades and district purchases share the calculation across both paths. A district purchase assessment uses the actual site and its historical price if construction has begun. Levy offers project the payable price only for a player who can order the levy. The same assessment enumerates the units that execution transfers. When a rule deliberately accepts an order based on incomplete knowledge, resolution defines what gets spent, revealed or changed if hidden state prevents it from succeeding.

The turn lifecycle separates outgoing settlement, round advancement and incoming activation. Economic completion effects settle before dependent domain upkeep, and outgoing effects settle before round advancement. Round effects settle before the victory check and the next living player activates. Incoming grants resolve before units recover and movement, attack and city bombardment budgets refresh. Recovery consumes the previous activation's recorded activity before that history resets. The saved movement grant still supports allowance comparisons, but remaining budget no longer stands in for actions performed. Assigned Traders remain under route control. The simulator resolves consequences and refreshes knowledge before publishing the next decision frame. Typed events carry facts whose consequences cross domains. A direct domain transition owns local mutations and their invariants.

Economic settlement credits recurring strategic income to player stockpiles, pays unit upkeep, and spends remaining fuel for power. The stockpile owns the balance. Unit upkeep records the funded amounts and roster from the last settlement. Power dispatch records the generation already paid for and its source. The engine computes all cities' yields and production rates before applying growth and completions, so a new facility cannot make the same paid power serve two cities' income in one settlement. Current power queries combine live demand and renewable output with eligible paid generation. A separate forecast estimates what current stock could buy.

## Action preparation and rule definitions

An action assessment consumes the facts that the actor may use and distinguishes a confirmed order, an admissible attempt whose outcome can depend on hidden information, and an option that requires confirmation. Movement, production selection, purchase, upgrade, airlift, resource harvest and improvement removal consume a typed plan prepared in the same transition. District pillage and coastal raids share their target assessment with discovery. A domain that accepts an uncertain attempt defines its result and any spending or revelation. Test these boundaries with paired worlds that give the actor identical knowledge, and check that orders offered in a frame can be submitted from that state. Legacy adapters still require review.

The lifecycle module owns unit and city insertion, removal and reassignment. These operations update structural links and retire live references such as routes, escorts, governors and occupation decisions in a fixed order. Capture, levy and other callers choose their rule-specific outcomes. Air-base loss resolves during the rules-aware reconciliation checkpoint. District inventory distinguishes installation, building damage and whether the district can operate.

Installed policy definitions supply eligibility and effects from the validated ruleset. Installed building definitions own their operational effects. Stock installation resolves replacement inheritance once, while runtime queries borrow each installed definition. Installed wonder definitions supply placement, ordinary effects and completion grants. District definitions supply recovery, expenditure and tourism capabilities to their owning domain calculations. The snapshot fingerprint covers these definitions and a mechanics revision. Snapshot schema 12 introduced per-wonder builder charge grants. Schema 13 records accepted agreement identities. Schema 14 stores complete unit orders, including formation rank, in commitments, investments and deferred grants. The mechanics revision prevents resuming snapshots under changed transition rules. Unit production and housing accept typed, source-tagged contributions and own applicability, stacking and rounding. Housing uses the same evaluation for the whole display value, fractional growth calculation and optional source breakdown. Stateful abilities use their domain transitions.

Keep the typed stores and ordered iteration. Batch derived work within a decision frame or settlement when callers share inputs. Existing frame and power timings provide examples of this approach. Consider persistent indexes only when a representative measurement identifies a repeated scan and the owning transition can maintain its invariants.


Shared resource queries own physical connections, domestic luxury sources,
available copies and export capacity. Strategic stockpiles and explicit grants
remain stored balances. Luxury leases are commitments in the accepted agreement,
so source loss, imports, exports and expiry derive current availability without
transferring fictitious permanent stock. Both directional treaty baskets carry
their accepted offer identity. Interruption cancels that agreement, and supply
allocation follows actual acceptance order. Resource definitions own generation
eligibility through terrain, feature and hill alternatives.

Military defeat has a single transition that retains immutable killer and victim
facts, applies direct rewards, removes the defeated entity and dispatches semantic
consequences. Damage, encounter experience and battle accounting belong to the
encounter. Surviving-unit healing and capture eligibility remain distinct from
owner rewards. Attack method distinguishes ordinary ranged fire, bombardment,
air combat and city fire independently of the unit's promotion class.

Contextual movement adjusts the budget and granted allowance before paying the
prepared step's cost and applying stops. Emergency start and resolution reconcile
their grant changes, including deadline cleanup. Plot ownership changes use one
lifecycle operation that adjusts stationed units while callers retain the rules
for city territory membership. The operation covers conquest, razing, border
claims and culture bombs. These transitions maintain existing authoritative
movement facts without introducing a persistent query cache.
Permanent unit instruction records the bonus earned at creation on the unit.
Ordu movement and training experience therefore survive ownership changes and
upgrades. Formation merges retain a single inherited movement gift. The current
ruleset controls future training, while existing units retain what they already
earned.

Combat experience records the actual opponent category independently of attack
method. Air encounters own their damage, retaliation and experience, then use the
shared defeat transition. Automatic ground AA and fighter interceptions are separate
phases. Each phase selects its strongest eligible unit with support from that unit's
owner and category. Patrol status is public for visible aircraft, while home-base
state remains private. Automatic interception readiness follows patrol status
and surviving combat strength.

Schema 21 snapshots also require the current mechanics fingerprint, revision 20.
An older revision is rejected even when its schema number matches, because its
installed definitions or transition semantics differ.

Schema 18 replaces the defection map's bare recipient with `DefectionIntent`,
which owns recipient, previous owner and acquisition kind. Court of Love and
ordinary Free City offers share that single decision authority. Loyalty derives
work counts from surviving works and freezes round consequences before transfers;
it does not maintain parallel work-owner counters. Capture and invalidation use
the same ownership lifecycle and pending-decision cleanup.

An encounter's nominal XP award is distinct from its credited amount. Shared
combat XP passes the nominal award through the recipient's own modifiers once;
economic plunder shares the actual event reward. Recipient identity is captured
before damage, removal or transfer, with no reselection or recursive sharing.
Enkidu eligibility comes from installed traits and current war relations, and
filters the small player roster before scanning unit positions. These are
domain-owned calculations, not a generic reward engine or stored eligibility cache.

Infrastructure damage is shared by ground pillaging and strategic bombing;
each encounter owns its admission, movement spending and rewards. Capacity loss
evacuates excess aircraft before reconciliation can remove invalid base links.
Bombing plans retain typed infrastructure targets and resolve concealed blockers
after admission.

Escort capabilities live in unit definitions. A reciprocal link derives the
formation's movement and combat benefits. Link changes, upgrades, removals and
ownership transfers reconcile only the affected participants' movement grants.
Rules-aware lifecycle operations maintain these consequences without a scan of
all units after every command or additional stored copies of the escort bonus.
The current representation supports two members per escort formation.

Great Person expenditure captures its physical source city and qualifying
district capability before ability effects can change territory. A successful
charge spends and retires through one transition, then grants the border effect.
Recruitment, defeat and unrelated removal have different semantics. Free growth
and ordinary cultural growth share tile selection and ownership transitions,
while their investments and counters stay distinct.

City founding exposes a bounded `Observation.founding` permission assessment for each owned founding-capable unit at its current plot. Discovery and command preparation share the same policy, readiness, terrain, ownership, natural-wonder, fallout, Congress and city-spacing checks; names must be nonblank and at most 128 UTF-8 bytes. A spacing block can depend on a hidden city without exposing that city's identity, plot, owner or live state, and there is no arbitrary remote-plot query. This intentionally models the public Found City button's constructibility permission ([official manual](https://steamcdn-a.akamaihd.net/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf), [Civilopedia](https://www.civilopedia.net/en-US/standard-rules/concepts/cities_2/)); [public fogged-city examples](https://gaming.stackexchange.com/questions/394406/why-cant-i-build-a-city-here) support spacing permission remaining meaningful beyond visibility. Missing permission facts conservatively omit founding choices. Invalid commands remain atomic, preserve the Settler and movement, and consume no RNG; successful founding uses a prepared operation and consumes the Settler. Spacing requires four hexes on a connected landmass and three on separate landmasses ([public city rules](https://civilization.fandom.com/wiki/City_%28Civ6%29)); connectivity includes mountains, respects horizontal wrapping, and is independent of continent IDs, ownership and movement restrictions. The simulator's founding rules remain approximations, not native parity claims.

Incoming pending offers carry recipient-owned response grants. Receipt authorizes a reply independently of directional map discovery. Discovery and admission use the same live, unresolved, unexpired participant checks; accepting still rechecks the current exchange terms. These grants and founding permission are bounded rule facts exposed to a policy, while other hidden state stays outside its observation.


A `UnitOrder` separates an immutable unit design from the requested formation.
The complete order is the investment, payment and quote identity; callers that
need only a design explicitly select its `kind`. Formation facilities and civic
requirements use the same recruitment assessment for production, purchase and
observed choices. Deferred deployment grants retain the complete order.
Projection computes recruitment once per order and retains rejection facts,
but does not calculate purchase prices for blocked orders.

Naval instruction follows the same durable training boundary as cavalry
instruction. Creation source distinguishes paid training from a district's free
unit grant. District loyalty instead derives from the operating district and
its city's continent relative to the current capital; it is not a permanent
city grant.

Forced retreat prepares an immutable encounter plan before damage and shared
defeat effects. Retreat, surviving attacker advance and escort participation
use common entry and movement rules. Naval prizes resolve after ordinary defeat
consequences and require a legal water berth before drawing a capture chance.
These are independent simulator interpretations of public abilities.

Trade discovery and admission share a bounded current selection menu for owned
idle Traders. Candidate destination IDs come from owned or remembered cities;
a permission result does not expose hidden city records. Historical map memory
remains stale when appropriate, while removed endpoints no longer produce
unexecutable advertised orders. The menu batches known destinations and capacity
within one projection rather than retaining a persistent derived cache.


Movement's owner-known cost profile distinguishes embarkation from
disembarkation. Installed free-landing capability changes the disembark price;
it does not bypass entry restrictions, positive-budget admission, escort pricing
or stopping rules. Authoritative and observed steps use the same profile.
The profile is derived observation data rather than new authoritative unit state.

A bounded installed support aura declares recipient domain, radius and combat
and religious strength. Both encounter contexts use one query over the owner's
unit roster. Position and definitions determine support at the time of combat;
there is no persisted aura bonus or invalidation scheme. Overlapping sources use
the strongest contribution and exclude the source itself.


An ordinary attack command carries an explicit bounded `AttackMode`; each unit
installs its permitted modes independently of its defensive strength. A prepared
attack retains the chosen encounter method, and strength, retaliation, support,
wall interaction and capture consume that method. Action families preserve the
same choice through enumeration, membership and policy sampling. Ordinary
stock declarations select one mode, while hybrid declarations install both;
execution never chooses a method from whichever strength happens to be largest.
Dedicated air and city methods remain separate. Duplicate installed modes reject
when rules are validated.


Construction work distinguishes the acting unit from its explicit target plot.
`UnitDef.worker` declares repair, clearing and cleanup capabilities separately
from ordinary construction. An upgrade retains earned military work capability
in `Unit.inherited_worker`; remaining charges stay on the unit. Schema 15 adds
this durable inheritance. One charge-spending transition serves ordinary and
civilization work plus fallout cleanup, while religious and Great Person
expenditure keep their own semantics.

The worker assessment borrows one unit, its owner, target and local placement
facts. Commands prepare a typed operation once, then apply it. Frame projection
reuses its existing observation and limits placement permissions to reachable
work sites, rather than cloning the world or asking command validation to filter
candidate menus. A public constructibility result can reflect an unseen spacing
blocker without publishing its identity or tile record. Protection and ownership
apply to the target, so an adjacent construction action can originate in a city.

Improvement definitions own construction reach, same-kind spacing, forbidden
features, removal/pillage permissions and workability. Derived yields and tourism
consume bounded definition-owned neighbor contributions. Source improvements
must operate; route damage does not stand in for improvement damage. Base tourism
and feature/improvement adjacency are shared calculations, while an ability such
as Seaside Resort's appeal-derived value stays in its domain. Ordinary and
compatibility placement helpers delegate to one kernel. No persistent derived
cache or general scripting layer is introduced.


Known player identity is distinct from diplomatic contact and permission to
make a commitment. Joint-war offer options use participant-owned grants from
the same assessment as admission, including existing wars that arose without
map contact. Submission checks the proposer; consent rechecks both parties and
coupled justification. The projection publishes no recipient-private treaty or
civic state and does not infer diplomatic permission from `KnownPlayerView`.


Schema 16 records `UnitActivity::{Idle, Active, Attacked}`. It is monotone within
an activation and resets only after incoming recovery. Movement and other
rest-breaking work make a unit active; initiating combat retains the attacked
fact. Skip, defensive stance and repair do not themselves break rest. Budget
grants and carried-aircraft synchronization do not imply activity. Generic
recovery requires Idle; religious effects can separately test whether an attack
occurred. This preserves the narrower Monastery rule without an event journal.
Installed `can_fortify` controls ordinary defensive stance, while automatic
fortification from infrastructure remains a distinct derived effect.

Territory ownership, friendly territory and basing permission are separate
questions. One classification kernel supplies Home/Friendly/Neutral/Rival/Hostile
from ownership, active alliances, suzerainty and war. Upgrade assessment and
ordinary recovery share it; home-only policy and district effects keep their
own predicates. Neutral land is unowned, rather than all peaceful foreign land.
No diplomatic classification is stored back onto plots or units.

An air base can exist without a territorial owner. Neutral Airstrips retain their
stable plot identity, shared capacity and derived actor access; territorial bases
retain owner-only access. Known base identities and current rebase permission
are separate observation facts. Bounded grants can account for concealed
blockers without exposing those units or undiscovered airfields. No ready
owned aircraft means no base-permission traversal. Territory changes, pillage
and access loss reconcile aircraft through the existing lifecycle boundary.

Tile purchase uses the same separation between knowledge and current permission.
The city-economy domain prepares ownership, connection, range, price and available
gold together. Observation projects that assessment only for known local lots
adjacent to owned city territory; discovery consumes it instead of reconstructing
admission from stale ownership. A denied permission exposes no hidden identity or
reason. The projection neither refreshes map memory nor scans arbitrary unknown
sites, and order validation borrows authoritative inputs directly.

Air-command discovery checks for an intact strip before inspecting observed
occupants. Remembered base discovery is lazy within ready fighter patrol queries;
rebase choices consume the already projected permissions. Exhausted aircraft can
still return from patrol, and nuclear or cleanup orders do not require aircraft.
Rebase projection batches occupancy and destination access within its query.
Repeated access checks during global reconciliation remain a candidate for a
representative neutral-airfield benchmark, rather than a reason to introduce
persistent indexes or another state-management framework.


Resource harvesting is an installed unit capability, independent of ordinary
construction and earned military maintenance. `UnitDef.can_harvest_resources`
permits stock Builders and Military Engineers to use the same local harvest
assessment. Upgrades do not copy this definition-owned permission into unit
history. No serialized capability is added merely to be ignored at execution.

Feature removal owns its feature-to-prerequisite and typed Food/Production
profile. Worker choices and destructive construction consult that assessment;
Vietnam's preserved district feature requires no destruction permission. A
feature-required wonder still requires its placement feature and the ordinary
removal gate under the documented profile. District resource destruction checks
its installed harvest prerequisite; the existing wonder resource-retention gap
remains explicit. Lumber Mill placement preserves Rainforest after Construction
and Mercantilism, so keeping and improving a feature is a different commitment
from clearing it.

Chopping and resource harvesting share yield scaling, production overflow limits
and credit callbacks. Quote rewards before mutation; spend the charge and retire
an exhausted worker before growth or completion can grant new capabilities.
Then credit Food through population/religion effects and Production through its
bank and completion transition. The last-charge Pyramids regression tests this
ordering directly. Automatic construction destruction records its physical
clearing effect without granting chop rewards. These are local transitions and
pure shared calculations, with no new persistent derived cache.


Standing orders store policy intent on the unit, independently of activation
activity, budgets and earned defense. `needs_orders` is derived attention.
External policies can override waiting with an explicit legal action. Resuming
attention does not imply rest-breaking activity: repairs and explicit spy orders
clear intent without inventing movement, attack or recovery costs. NPC policy
honors waiting in its ordinary/tactical choices, while major policy remains the
random placeholder. Alert prepares borrowed sight facts once per observing unit
and applies them to hostile candidates after visibility refresh; no persistent
sight cache is maintained. Disband uses unit lifecycle removal and advances a
terminal actor through the existing turn sequence without dead-actor upkeep.

A plot's current feature and original vegetation history answer different
questions. The feature supplies current yields, movement and adjacency; history
supplies original versus planted Woods and once-only original loss. One restricted
history enum replaces independently mutable global clearing counts. Setup records
it after fresh map normalization; actual removal paths update it, ownership
changes preserve it, and snapshot import never guesses it. Second-growth removal
spends the action but grants no chop rewards. Shared planting assessment borrows
local facts, including the chosen revealed-resource policy. Park eligibility,
park Tourism, seaside Tourism and ordinary Appeal effects use the same derived
current value; raw appeal modifiers are never overwritten with calculated totals.

Religious unit grants are commitments independent of their source. Wonders and
Mvemba district rewards share one queue and the normal city-origin constructor.
A blocked district reward records its owner, source city and majority religion at
completion; future city conversion does not rewrite that faith. Construction owns
exactly-once completion delivery, so no second district-reward ledger is stored.
The eventual unit uses the existing deployment, charge and external promotion
paths. These explicit profiles and remaining source uncertainties are documented
in [orders](unit-orders.md), [forestry](forestry.md) and [Mvemba](mvemba.md).


Schema 19 carries typed `DistrictLayout` and `WonderLayout` in production
commitments. A physical `WonderSite` retains admitted placement facts, layout
and Placed/Complete status; the bank remains the sole work ledger. Districts
retain their own completed connection. Pausing preserves the physical site and
its commitment identity. Completion, capture, race loss and destruction use
these same lifecycle records. Neither a side-plan queue nor fake water terrain
is needed for Canal/Panama construction. Installed district passage capability
and wonder effects control navigation and vegetation retention.

Military conquest identifies its actual capturing unit for formation rewards.
Population policy runs before follower/citizen normalization; recurring
foreign-founded-city benefits derive from current ownership. Trade leader
contributions explicitly distinguish the origin and destination beneficiary.
Completion-specific favor credit owns its source multiplier and invokes generic
favor accounting once. These stay within their existing domains and share
semantic lifecycle events without a generic reward registry.


Schema 20 adds the route's chosen `RouteDomain` for each itinerary tile. A Canal
supports both land and maritime traversal; search carries that domain as part of
its state and the selected route retains it. Maritime traversal follows retained
ports without resetting its range at interior channel tiles. Land traversal can
still cross the banks. Progression, embarked state and transport rewards consume
the same itinerary. The underlying terrain remains unchanged; the retained
itinerary supplies each route consumer with its chosen travel domain.


Schema 21 retains a bridge axis in the existing wonder layout/site lifecycle.
Land deck and water underpass remain separate surfaces over unchanged Coast.
Movement, relevant combat callbacks and route itineraries consume the same
directional connection. [Golden Gate](golden-gate.md) documents surface and
destruction policies.

The Future Era adds genuine generated state rather than mutable per-game content
definitions. Immutable rules declare generation parameters; Game owns the actual
layout. A borrowed resolver supplies static or generated prerequisites and prices
to selection, investment, boosts, completion and NPC rewards. Public queries take
the necessary Game context, and observer projection redacts hidden nodes. Loading
validates the persisted graph and never resamples RNG. The [layout profile](future-layout.md)
states its uncertain native constraints and sampling choices.

[Ordinary boost consumers](ordinary-boosts.md) reuse existing alliance and
declaration history plus live Rock Band ownership. Correct raw declaration facts
are distinct from defensive participation and effective grievance penalties. No
new boost ledger or generic event framework is introduced.


Schema 22 stores ordinary physical shoreline cliffs on Board and each player's
remembered present/absent edges. Unknown, known-clear and known-blocked are
distinct facts. Only simultaneous endpoint visibility updates that memory.
Standalone on-map Great People retain their embarked surface just as units do;
underlying Coast terrain does not identify deck versus underpass occupancy.
[Cliff rules](cliffs.md) document the approximate map and Harbor profiles.

Dutch Harbor completion reuses the existing culture-bomb transition, and plot
ownership changes invalidate a partially lost park through its owning culture
domain. Dido capacity derives from completed/installed infrastructure rather than
a second award ledger. Gitarja supplies a zero shore price to the existing movement
profile without granting unrelated entry permissions. These changes keep
completion, current operation and permission as separate domain concepts.


Local traversal now shares borrowed bridge connections, explicit unknown versus
unrestricted Canal ports, and a pure cliff crossing assessment. Truth, actor
knowledge and observation remain distinct providers. Harbor bypass lookup stays
lazy and runs only for a known cliff surface transition. Great People and routes
retain their own movement rules and persistent surface/domain facts.

Espionage travel and mission starts consume prepared operations from the same
assessment used by discovery. Its observer adapter gathers remembered city
ownership once per option pass and projects only permitted facts. Mission
candidates follow the installed mission target shape before permission checks.
Hidden security remains a resolution input. No persistent query index, generic
event bus or whole-game copy is added.

Loaded-carrier Disband removes based aircraft through normal entity lifecycle
operations before checking terminal player state. It invokes no combat rewards
or evacuation policy. The documented cargo-loss profile and remaining public
source uncertainty belong to [unit orders](unit-orders.md).


Conditional starting movement belongs to readiness, rather than continuous unit
statistics. Installed unit definitions declare the local condition and bonus.
Activation and fresh deployment share the calculation; recorded movement and
`movement_start` retain the result after leaving the qualifying tile. Entering
that terrain does not refund movement. The calculation combines each member’s
start-dependent grants before resolving escort sharing. [Readiness](start-movement.md)
records its open-terrain, embarkation and acquisition profiles.

Qin’s [Masonry Canal route](qin-canals.md) is a scoped alternative in shared
district prerequisites. It preserves ordinary Steam Power eligibility and
unrelated custom requirements without changing the immutable Canal definition
for other players.


Stock ordinary units now have one construction owner: `standard_rules/units.rs`.
The superseded `content.rs` table/constructor is removed; religious units keep
existing ownership in their religion domain. A required unique template must
exist, and starting movement explicitly uses Set/Clear declarations instead of
implicit suppression during cloning. Other existing template fields retain their
current inheritance rules. The resolved stock catalog was byte-identical across
this ownership refactor. Runtime and caller-customized definitions remain
immutable inputs; no normalization runs during queries or snapshot loading.
See [unit definition ownership](unit-definitions.md). Trait ability and coverage
declarations remain a separate authoring cleanup.


Schema 23 retains bankruptcy settlement history. The outgoing activation records
its opening treasury, settles all economy/system income and semantic effects,
then resolves the unfunded current budget. Actual round-paid installments are
consumed once as cashflow history. Old debt alone does not trigger new losses.
Amenities read the resulting consequence in O(1) per player, and military losses
use the same cargo-aware structural deletion as voluntary Disband. Report text
does not control the loss quota.

Feitoria economics use ordinary improvement tile yields plus an installed typed
destination-route grant, evaluated for the current origin trait and destination
territory. Pillage, repair and city ownership derive current benefits without an
award ledger. City transfer now receives Ruleset so installed owner-change rules
resolve with ownership; physical capture effects are not hidden in an unchecked
legacy API. Capture and economic eligibility remain separate declarations.


The financial role belongs to PlayerKind: ordinary Gold budgets cover major
civilizations and city-states. Camp and Free City simulation keeps its existing
Gold income, strategic upkeep and power paths without imposing an unmodeled
sovereign treasury. This is an explicit simulator profile, not a verified native
exemption. Hanno’s naval gift resolves installed civilization availability
before either admission or expenditure; no default foreign unique is fabricated.
[Gift progression](hanno-grant.md) records the remaining era-selection inference.

Schema 24 records failed city-state quest history separately from successful
completion. A nearby-outpost request retains its physical target plot. Central
camp removal invalidates the request before plot reuse; successful clearing
preserves only the clearer until its semantic event grants the ordinary envoy.
The clearing producer owns removal, rewards and immediate callbacks, queuing its
fact last to preserve existing consequence order. Neither a second reward
registry nor camp generation IDs are needed for this lifecycle.

Improvement definitions independently declare automatic fortification and Flight
tourism sources. Automatic fortification does not derive from flat defense.
Flight conversion consumes shared pre-city-multiplier plot yields with intrinsic
map yields excluded; ordinary citizens and tourism retain their own eligibility
rules. See [fortification](alcazar-fortification.md), [Flight](citystate-flight.md)
and [outpost quests](outpost-quests.md) for the approximate rule profiles.

Ordinary combat shares staged admission between authoritative commands and
observed choices. Cheap attacker, mode and target checks precede protection and
traversal queries. Adapters supply permitted facts, while the common predicates
retain uncertainty and explicit attack methods. No full-game clone or persistent
index is needed. See [tactics](tactics.md).

Renewable generation distinguishes installation and city-level sources from
consumption. Power supply and [Biosphère Tourism](biosphere.md) consume that same
generation, with their own range and demand rules. [Cultural dominance](cultural-dominance.md)
is a directed derived relation used by trade, spy clocks and loyalty pressure.
Bulk loyalty borrows one temporary set of tourist facts and reuses each city's
pressure for its breakdown and revolt choice. No award ledger or stored status
is added; existing active mission commitments retain their deadlines.

Schema 25 makes an Archaeologist's recruiting museum a retained commitment,
independent of current unit location. Work locations remain the authoritative
occupancy; charges derive from its home vacancies. City-local recruitment prepares
capacity before insertion, while reconciliation batches occupancy for existing
deployments. No vacancy ledger is stored. Culture mutations, checked treaty
transactions, spy mission batches and the engine checkpoint reconcile collection
fills; city lifecycle retires deployments before removing their home reference.
The [archaeology profile](archaeology.md) documents exceptional loss and grant
policies and remaining site/diplomacy gaps.

Schema 26 retains an archaeological site's kind independently of its actor's
reveal permission and its current visibility. Generation classifies new physical
sites; loading never infers missing kind from terrain. Culture owns depletion
through one `exhaust_site` transition. Its single `exhausted_sites` ledger covers
extraction and neutral destruction; extraction alone owns artifact, era-score and
research rewards. This keeps permanent sea loss from generating a replacement
site or pretending that an excavation occurred. [Shipwrecks](shipwrecks.md)
documents the remaining generation and ocean-placement profiles.

Schema 27 binds a promise request to an incident occurrence within its directed
pair/kind series. Dates retain timing duties; they no longer identify an event.
Truth and victim-redacted observations share borrowed request assessment. History
is retained, while only the latest resolved undertaking enforces an offense;
new pending requests do not erase an active refusal. The stationary troop detector
batches latest rows and processes their original history order. No persistent
incident index or second enforcement ledger is stored.

Foreign excavation checks current border permission independently of artifact
origin and museum affiliation. Owned Terracotta permission is computed for the
movement facts batch and shared with excavation; it grants no unrelated treaty
or healing classification. Extraction snapshots the territorial victim before
retiring its unit and records a success-only political incident. Existing external
policies choose requests and responses. See [foreign archaeology](foreign-archaeology.md).

Installed government definitions own scoped abilities alongside generic modifiers.
The small government query module supplies current project, city, resource,
Tourism and bounded unit-class contributions to their existing calculations.
Specialty counting is shared with policy conditions; project bonuses stay outside
the unit-only rate evaluator. Generated government power has its own source field,
so a custom definition does not masquerade as a named stock government. No mutable
bonus ledger or new RNG stream is added. [Tier-four governments](tier4-governments.md)
records the current public-data and applicability profiles.

Schema 28 adds government adoption history and a government phase directly to
the player. Identity and benefit eligibility are separate: a returning government
retains its real key, while active-government queries suspend its abilities.
Anarchy is an owner-settlement interval, with expiry at the next own activation
after the final complete settlement. It never consumes time on another player's
settlement or resumes benefits before round callbacks finish.

Generated national income and existing-asset transfers have distinct credit
semantics. A small player filter suppresses new Gold/Science/Culture/Faith at
their existing producers; spending, maintenance, transfers and refunds preserve
their accounting. Reward producers still run their mutations, callbacks and RNG.
Research boosts and free discoveries retain their non-yield grant path. Policies
clear on adoption and cannot be installed during the interval, so direct card
consumers share the validated empty-loadout invariant. No treasury rollback,
second government field, generic reward dispatcher or derived income ledger is
introduced. [Government switching](government-switching.md) records the full
approximate duration and grant-boundary profile.

Recurring Science distinguishes a city's local output from the empire rate
applied to the owner's aggregate income. The settlement's existing frozen city
work supplies the inputs, alongside pure recurring founder/pre-founding facts.
The rate comes from installed player modifiers and scoped domain contributions;
it is applied once before research credit. One-time rewards keep their distinct
credit path. This fixes scope without adding a generic income dispatcher or a
stored derived total. Preview and settlement share the same arithmetic.

Replacement identity and building capabilities are separate contracts. Stock
Palgum has a declared freshwater Food effect and an explicit exception to the
Water Mill's farm-resource effect. Runtime evaluation reads the installed
operational definition, so capture, pillage and custom values use the same path.
Freshwater source facts also drive housing, and Mayab removes the evaluated
water premium rather than enumerating individual sources. Ninu's durable
first-construction history belongs to the player; the free building reuses
current construction eligibility rather than a parallel grant validator.
See [Babylon/Hammurabi](babylon-traits.md) for the arithmetic and capture profiles.

Religious identity is scoped to the rule that consumes it. The player's founded
faith is a durable fact; empire majority is derived from currently owned city
majorities; a religious unit carries its own faith. Tourism and El Escorial
share the pure empire-majority query. Purge uses unit faith and an installed
trait, while combat compares empires. This replaces a leader-name fallback and
an incorrect founded-faith comparison without storing another religion ledger.
See [Philip II](philip-inquisition.md).

Improvement identity does not supply hidden behavior. Installed effects own
contextual yields, district adjacency, city loyalty and plunder; shared placement
uses current actor knowledge. Unit capabilities similarly own nearby religious
support and military conversion. Capture prepares immutable pre-transfer facts
and applies domain consequences after the existing ownership kernel. Converter
credit, founder effects and first-conversion dedication are separate recipients
and responsibilities, with one historic-moment recorder rather than score
rollback. Colonial unit grants use the existing deferred acquisition path.
See [Spain](spain-content.md) for the public-source profiles.


## Shared conversion ownership

A city's genuine majority transition is the authority for conversion
consequences. Pressure producers supply concrete source facts and an optional
actual converter; ordinary passive pressure has none. Capture carries the
pre-acquisition majority and war relation into the same transition. The religion
domain settles founder belief/dedication effects and source-specific diplomacy;
typed events carry actor rewards and founded-faith quest facts to their existing
owners. The converter, carried faith and faith founder never substitute for one
another.

Existing per-faith/city first history and per-actor/city Fez history remain
separate because their recipients and recurrence differ. No derived conversion
cache, new reward ledger or generic effect dispatcher is needed. Era recording
owns independent holy and wartime moments; only genuine transitions request
those moments after the first-faith dedication hook. Schema 29/mechanics 38
reject older pending-event/history contracts. Public-source choices and tests
are documented in [shared conversion rules](shared-conversion-rules.md).


## Ordinary government clauses

Installed `GovernmentAbilities` provide bounded facts to the existing city,
housing, production, combat/experience, trade, diplomacy and purchase owners.
Active government resolution suppresses these facts during anarchy; legacy
cards remain earned/slotted policies with their own membership and eligibility.
Local building/wall/district predicates are shared where the clauses mean the
same thing. A government never synthesizes a policy deck, rewrites stored city
yields or introduces a second income ledger.

The production contribution evaluator owns unit rates, while wonder/district
production matches the actual order. Existing currency pricing owners apply the
installed discount to both observed affordability and actual debit. One Favor
settlement owns government base/walls and slotted-card income; the old global
flat grant is removed. Inactive clauses skip local scans, and unit queries add no
empire scan. Schema 29 remains, with mechanics revision 39 rejecting older rules
fingerprints. See [ordinary governments](ordinary-governments.md) for the
specific active clauses and remaining legacy-award/policy-economy gaps.


## Government Plaza history and physical lifecycle

Installed government tier is one fact shared by construction, legacy awards and
envoy influence. A player's latest successful adoption per tier retains ordering;
adoption counts separately retain return-anarchy duration. Lifetime title slots
and earned legacy policies have distinct owners because their eligibility and
recurrence differ. Neither inventory nor a title grant determines whether a card
has already been earned. Physical Plaza presence is derived from the district
store and projected own facts, including unfinished and pillaged sites.

All ownership changes use one district teardown before transferring Plaza
benefits. It removes physical references and delegates production, culture and
spy cleanup to their existing owners. Lost work slots use existing culture
tombstones with stable Work identities, rather than a second inventory. Immutable
completion actors remain unchanged through queued replay. Schema 30/mechanics 40
reject older contracts without inventing adoption/title history. The permanent
card, lifetime title, rebuild-spy and work-loss profiles are explicit in
[Government Plaza lifecycle](government-plaza-lifecycle.md).


## Political configuration decisions

Game retains one unconsumed free opportunity per player; Ruleset owns editable
political pricing data. Pure quotes distinguish government changes from card
repair. Disjoint prepared targets retain one validated debit, so application
cannot combine a government destination with a conflicting card payload or
charge for accompanying repair twice. Successful EndTurn expires old permission
before settlement, allowing new completion opportunities to survive normally.

Loadout readiness means eligible, fitting and maximum-feasible complete; structural
capacity is a separate predicate used for benefit suspension. The existing card
eligibility owner supplies active identities to effects and pure production/
upgrade adapters. Invalid cards remain facts pending external repair, without
being silently purged or continuing fresh effects. Overcapacity suspends benefits
rather than choosing a subset for the policy. Observations carry the same quotes
and card/slot facts; four-bin matching represents all complete alternatives
without a Cartesian catalog or persistent derived cache. Nominal-full admission
checks only slotted cards. Schema 31/mechanics 41 and the provisional pricing/
callback timing choices are described in [political configuration](policy-configuration.md).


## City-state quest outcomes and renewal

`CityState.quests` remains the single owner of pending objectives. Shared
resolution helpers require current living participants, remove the exact copied
objective before callbacks, and distinguish successful completion from failure.
The boost producer resolves matching requests after marking the boost and before
instant research; ordinary unboosted completion fails the request. No second
quest event queue or derived inventory is stored.

New war transitions suspend only the affected city-state/major pair. The World
Era owner clears peaceful pairs; peace and personal eras do not infer renewal.
A canonical city-loss hook discards requests immediately after the final city
membership is removed, before capital and downstream event callbacks. It uses
current ownership rather than capital history or queued future facts.
Schema 32/mechanics 42 preserves the new suspension set and rejects older
contracts. Unit obsolescence remains a separate shared availability dependency;
temporary shortages are not treated as permanent impossibility. See
[ordinary quest lifecycle](citystate-quest-lifecycle.md).


## Unit availability and acquisition boundaries

Installed unit definitions distinguish unlock research, explicit hard-stop
research, acquisition mode and upgrade lineage. Identity substitution remains
owned by civilization content availability; a template's stats do not establish
its unique replacement's hard stop. One pure unit-domain assessment supplies
these facts to construction and quest admission, independently of stock, funds,
formation facilities and deployment space. No mutable availability cache is kept.

Production preserves its existing deterministic successor migration and payment
accounting. When an unavailable order cannot migrate, only the selected commitment
is cleared; exact work and historical receipts remain in the bank. Production
reconciliation runs from research and the round orchestrator; diplomacy owns only
quest outcomes. Matching acquisition callbacks cover funded field upgrades and
dedicated Rock Band purchases as well as production, ordinary purchases and levy.
Specialized acquisition definitions prevent generic zero-cost construction or
purchase from bypassing a domain's dedicated action. Rules identity changes at
mechanics43 without adding a new Game schema. The 28 sourced ordinary cutoffs,
37 unconfirmed rows, unchanged direct field-upgrade semantics and soft successor
suppression limits are explicit in [unit availability](unit-availability.md).


## Atomic field upgrade endpoints

A private pure unit-domain resolver walks actual owner-resolved upgrade edges and
research prerequisites. It selects one endpoint before considering funding.
A locked first edge rejects; a later research gap stops at the previous unlocked
node, and invalid references or cycles reject explicitly. Training hard stops
and acquisition affordability remain separate questions.

The existing `UpgradePlan` holds the final target and one source-to-final quote.
The established engine action preserves unit identity and state, pays once and
dispatches the final-kind acquisition callback once. Traversal never performs
intermediate mutations, payments or rewards. Owned observations call the same
planner; failed final funding preserves Game and RNG. This adds no serialized
Game field or mutable graph cache. Mechanics44 retains schema32. The inferred
contiguous-unlock rule and remaining production/suppression limitations are
explicit in [field progression](unit-progression.md).


## Contextual Great Person retirement

Immutable compiled Person definitions own a typed site capability separately from
reward effects. Mead's friendly foreign Campus and Leakey's owned artifact-bearing
Theater Square use one pure current-site predicate. Authoritative and observation
adapters resolve that physical site from their available facts, with installed
district replacement metadata providing family identity. Culture-local query
facts cover only visible sites beneath the actor's contextual people; they do not
require a tactics view or expose foreign artifact counts. Contextual target
enumeration is the current Plot/District/City triple, without a world-site search.

Logical inventory capacity and currently operating yield slots share a canonical
capacity table but differ on temporary building pillage. Leakey's requirement and
science reward use the same valid current local artifact inventory, excluding
destroyed works and removed locations. The retirement pipeline distinguishes the
actor receiving a reward from the site owner. Production completion follows only
production-credit effects; a foreign research retirement cannot complete the
host's queued order. Queries derive eligibility afresh without persisting a cache.
The roster is compiled content outside serialized Ruleset/Game, so mechanics45
binds the changed semantics while schema32 remains. See
[Scientist activation sites](scientist-activation-sites.md).

## National recurring policy income

Installed policy effects derive national fixed Gold, Science, Culture and Faith
without a capital allocation or saved counter. Raj and Merchant Confederation
therefore share one pure income query across settlement and both installment
budget projections. Real assigned envoys and effective suzerainty have distinct
counting rules; the existing diplomacy domain remains their authority.

Settlement freezes policy, founder and pre-founding civilization Science/Culture
beside city output before growth and completion callbacks. Recurring national
Culture receives Collective Activism once, while borders retain city-local output.
Science retains its existing national factor, including ISA and Babylon. Instant
grants stay on their existing research-credit paths. This changes no Game fields;
mechanics46 retains schema32. Ordering, custom local channels and remaining
percent-composition limits are explicit in
[city-state policy income](citystate-policy-income.md).

## Trade capacity and acquisition

Ordinary building definitions declare a city trade-capacity capability. The
strongest operating source in each owned city contributes once, so Market and
Lighthouse do not stack. Current installed inventory and operational state supply
completion, pillage, repair and capture behavior without a second capacity ledger.
The existing civilization and global sources retain their separate semantics.

Owned unit membership supplies a shared trade-capable unit count for new ordinary
acquisition and NPC reward eligibility. Active routes remain the establishment
limit; losing capacity does not cancel routes or remove Traders. Observation
construction facts carry one optional owner-wide acquisition permission. Missing
facts stay explicit, and unrelated construction checks do not calculate capacity.
New selections and resumptions check the limit; already selected production may
finish without a reservation ledger. This documented continuation profile changes
no Game fields. Mechanics47 retains schema32; see
[ordinary trade capacity](ordinary-trade-capacity.md).

## Definition-owned specialists

District definitions explicitly declare an optional specialist baseline, while
buildings declare their operating slot count and local per-citizen bonus. One
stock finalizer installs the ordinary chains and replacement inheritance after
registration. Runtime reads the installed definitions without stock-name or
replacement fallbacks, arbitrary inventory counting or a global three-slot cap.

The existing assignment/capacity helper serves validation, observation choices,
tile allocation and deterministic normalization. Tier-three bonuses modify the
existing local specialist component before city modifiers and frozen settlement;
they are separate from powered flat building output and regional effects.
Capacity loss clamps assignments in the established lock/district order; repair
and growth leave reassignment to the external policy. No Game counter or cache is
added. Mechanics48 retains schema32; see [city economy](city-economy.md).

## District prices and historical eligibility

Population capacity and price progression are independent district capabilities.
Installed definitions declare research scaling, discount-count membership and
receipt type; unique definitions inherit these once. The pricing domain counts
actual owner-unlocked families and current physical copies through owned indexes.
Reservations count even when production switches away. Cyclic replacement graphs
reject at the rules boundary and cannot invent a price family.

The completed total at the last configured refresh is historical gameplay state,
stored once under Game systems. Research completion and the documented city
membership boundaries refresh affected owners; generic reconciliation does not.
New setup initializes history, while Ready zero/delayed values survive restore.
Missing or uninitialized current-version snapshot history rejects explicitly.

Truth and observed fresh purchase quotes share one owner context; imported
context is checked once before spatial expansion. Missing/invalid context stays
explicit. Existing physical sites keep `District.construction_cost`, including
suspended investment and placed purchases. No second price-lock ledger, permission
cache or production queue owner is added. Schema33/mechanics49 binds the required
history and new rules; community timing and first-purchase interpretations remain
explicit in [district pricing](district-pricing.md).

## City ownership and physical infrastructure

The common ownership transition owns one prepared district/building normalization
plan. It resolves the most-specific applicable installed family, rejects ambiguous
or invalid declarations and rekey collisions, then preserves surviving physical
IDs, status, layout, historical prices and complete production investments.
The common district-removal predicate defines both preflight and actual cleanup;
there is no independent interpretation that can merge or truncate paid work.
Conversion does not emit construction events or replay rewards. Existing earned
unit training stays durable while future capabilities use the final definitions.

Work location is one tagged value: a physical Slot or an owner-held reserve.
Compatible locations rekey; lost capacity on surviving conversion preserves
identity in a reserve without inventing a slot. Slot-based yields, theming and
museum occupancy ignore reserves; placement remains an external decision.
Existing actual district-removal tombstones and Palace succession remain separate.

Constructor and command preflight make unsupported automatic transfers explicit.
End-turn demand uses shared next-activation sequencing and due spy unrest, with
a conservative possible-owner-loss view; ordinary nonwrapping activations with
no due mission avoid a graph/world scan. No whole-Game clone or generic rollback
layer is added. Schema34/mechanics50 binds WorkLocation and transitions. The
specific removal and uncertain transfer/reserve profiles are documented in
[captured infrastructure](captured-infrastructure.md).

## Governor departure memory

A governor remembers completed stays with one city-to-departure-round map.
Return delay is a pure query of that history, its kind and the global round;
there is no second credit ledger or per-round decay update. One departure helper
serves moves, displacement and neutralization. Recovery eligibility remains
separate from return credit, and no destination is selected automatically.
Ownership changes/removal clear that city's history across all players.

Owner observations filter foreign memory through existing knowledge and current
actor visibility, avoiding inference from hidden capture/removal. Empty history
returns before scanning known plots. Assignment-based effects and established
abilities retain distinct gates. Mechanics51/schema34 and the approximate
numerical choices are documented in [governor establishment](governor-establishment.md).

## Shared fortified sites

`FortifiedSiteId` adapts City and defensive District storage to common combat,
shots and repair. A site stores absolute outer injury and incoming attack history;
capacity derives from current owner technology and physical wall definitions.
City inner HP stays on City, while an optional district component owns its inner
HP and independent shot use. Queries never create that component. Economic
pillage, combat bars and physical inventory have separate domain meanings.

One tagged combat opponent supplies unit/city/site facts. Ordinary, air and WMD
paths update the same site injury/clock authority, while City-only capture stays
behind its typed branch. Military capture freezes pre-transfer facts, uses common
ownership normalization once, then applies its own deterministic aftermath before
publication. Peaceful transfer preserves injury and uses role lifecycle hooks.

Outer-defense recovery is an installed finite production process. One real credit
spends once across current sites in stable order, retaining only an unspent
fraction. It shares the production credit path with overflow and grants, pauses
on incoming attacks, and completes once without creating wall inventory or
repairing economic pillage. Schema35/mechanics52 binds these authorities and
actions; [fortifications](fortifications.md) records the numerical profiles.
