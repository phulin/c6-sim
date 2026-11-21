# Mechanical coverage and approximations

This is an independent, approximate Civilization VI-inspired simulator. It does not inspect, execute or validate against original game code. SplitMix64 streams, formulas, event order, balance and many prerequisites are simulator rules. No native parity or complete official gameplay claim is made.

## Rules and identities

The stock profile combines a Gathering Storm-oriented ordinary research/content catalog with executable domain supplements. `--profile gs` and `--profile standard` select this same approximate stock profile; they are not different official expansion rulesets. See [standard rules](standard-rules.md) for sourced catalog facts, per-game Future Era research layouts and remaining content limitations.

The catalog registers 50 civilizations, 75 leader/persona definitions and 77 compatible civilization–leader selections. Registration is separate from implemented abilities. `--list-civilizations` and `--list-leaders` show selectable keys, declared ability/modifier entry counts and explicit unsupported descriptions. Entry counts do not establish execution coverage or coverage percentages. Some unsupported-description strings predate installed consumers; use the linked identity inventory for current executable subsets and gaps. [Civilizations and unique content](civilizations.md) lists every identity's status; [contextual traits](civilization-traits.md) records additional executable yield, adjacency, production, slot and leader hooks alongside their remaining gaps. Unique content uses the simulator's generic mechanics plus the documented hooks, rather than every official special ability. Select a compatible roster with `--civilizations` and optionally `--leaders`; invalid combinations reject before play.

## Gameplay boundaries

Known local tile-purchase choices use current permission from the same assessment
as admission. Unseen ownership changes can block a purchase without refreshing
historical tile records or exposing the current owner; absent permission context
omits those choices explicitly. See [city economy](city-economy.md).

All major-player choices are external commands. Mandatory research, civic, era dedication, Congress ballot, policy-loadout repair, spy escape, pending defection responses and idle-city production choices take priority in the supplied policies. Domain actions are enumerated and validated, but an optional legal choice is not automatically mandatory. Ending a turn is explicit. Major self-play remains a placeholder random policy, with a bounded number of optional actions. City-state, barbarian and free-city policies use actor observations and legal decisions; they do not receive unrestricted world state. Their strategies are simple development, local defense, exploration or raiding heuristics, not replicas of native AI.

| Domain | Executable simulator behavior | Remaining limitations |
|---|---|---|
| Map and cities | Seeded hex [map profiles and terrain options](geography.md), [later Start Eras](start-era.md), [Game Difficulty](game-difficulty.md), the [City-State Picker](geography.md#city-state-picker), visibility and remembered [shoreline cliff edges](cliffs.md), [continents and natural wonders](geography.md), [ordinary resources and placement eligibility](ordinary-content.md#ordinary-map-resources), founding, [Production Queue and per-item investment](production.md), [repeatable district projects](production.md#repeatable-district-projects), purchases, district development with [ordinary adjacency](district-adjacency.md), [persistent wonder construction sites](wonder-sites.md) and [navigable Canals/Panama](canals.md), including [Qin’s Masonry unlock](qin-canals.md) and [directional Golden Gate crossing](golden-gate.md), targeted [charged worker operations](workers.md), [feature-specific removal and destructive-placement prerequisites](feature-removal.md), [retained Rainforest Lumber Mills](lumber-mills.md), [Plant Woods and original/planted history](forestry.md), permanent mountain [Ski Resorts](ski-resorts.md) and [Seasteads with marine adjacency](seasteads.md). [City economy](city-economy.md) covers growth, housing, amenities, tile assignment, specialists, cultural borders and district scaling; [bankruptcy](bankruptcy.md) settles unfunded budgets into amenities and military losses. | Independent map generation, citizen assignment and border desirability. Approximate prices, district scaling, clearing base values/rounding and natural-wonder placement. Wonder clearance/retention, planting, original-loss climate accounting and source-conflicting chop amounts follow explicit profiles. |
| Research and governments | 77 technologies and 61 civics, prerequisites, governments, installed policy/building effects and modifiers. [Research tracks](research-progress.md) support Technology and Civics Tree destinations and preserve item investment, era prices, boost credit and ordinary overflow. [Typed triggers](research-boosts.md), including [alliance, casus-belli and Rock Band consumers](ordinary-boosts.md), consume current state and persistent events. [Future layouts](future-layout.md) supply per-game prerequisites, prices and revealed choices. Future Tech and Future Civic repeat with a new external selection and award their completion benefits. | Unpublished Future layout sampling, entry constraints and reveal details follow the documented profile; exceptional external-credit eligibility remains uncertain. Partial policy modifiers. |
| Civilizations and leaders | Selectable ordinary identities and unique replacements, with executable founding, tile, adjacency, production, research, government-slot, combat and trade hooks documented in [identity coverage](civilizations.md) and [trait coverage](civilization-traits.md) | Every current identity has bounded executable effects or leader-gated content; leader/persona presence does not imply complete abilities, placement restrictions or balance |
| Units and tactics | [Activation activity and recovery](activity.md), [persistent Move To, Automate Exploration and defensive orders, local Alert and voluntary Disband](unit-orders.md), eligible defensive stance, land/sea movement, embarking, explicit melee/ranged/bombard choices, including dual-capable Immortals/GDRs, and [unit acquisition and upgrades](unit-economy.md), with shared [unit availability](unit-availability.md) for research, identity and 28 explicit ordinary hard stops, and [atomic field progression](unit-progression.md) through consecutively researched actual-owner successors. [Tactics](tactics.md) covers ordinary promotion trees, pillage/repair, city ranged fire, coastal raids, civilian capture, charged military clearing/repair/fallout cleanup with upgrade inheritance, direct Corps/Army/Fleet/Armada recruitment, Ikanda formation training, [Isibongo capture upgrades](zulu-capture.md), Royal Navy Dockyard naval instruction, Sea Dog prizes, Winged Hussar retreat, directional Redcoat disembarkation, [Gitarja religious shore transitions](gitarja-shore.md), shared Tagma land-unit support, definition-driven Keshig/Jong escorts, Domrey movement/fire and domain-aware ZOC, Cothon naval recovery, [definition-driven starting movement](start-movement.md), including [ordinary chariots](chariot-readiness.md) and [Longship coastal readiness](longship-mobility.md), shared military defeat consequences, typed XP opponent rules and mountain tunnel traversal. [Fortifications](fortifications.md#siege-and-inner-recovery) cover siege-dependent recovery for City Centers and defensible districts. [Resource harvesting](resource-harvesting.md) gives Builders and Military Engineers explicit permission for typed bonus-resource yields, independently of ordinary construction, alongside charge-free improvement removal. | Approximate pathing, damage, stacking and some promotion conditions. Loaded-carrier Disband removes its cargo through the shared lifecycle; cargo-loss, order timing and several subtype rules follow the documented profile. Harvest production uses the current selected item and food credits grow at most one citizen. Tunnel connectivity follows the documented connected mountain component profile. Hidden information can still affect admission of some offered orders. |
| Air and nuclear operations | [Air module](air.md) covers city/aerodrome/airstrip/carrier basing, rebase, patrol, strikes, land-unit airlifts between Airports, direct patrol combat, [usable neutral airfields](neutral-infrastructure.md), strategic improvement/building/district bombing, capacity-loss evacuation, separate repeated fighter/anti-air interception, nuclear projects/inventory/launches and fallout cleanup. | Approximate combat damage, support and phase ordering, ranges and blast effects. Airlifts use owned Airports and visible owned or neutral landing tiles. Neutral Airstrip access follows an explicit shared-capacity profile; allied basing remains open. Bombing health admission, standalone mission XP and forced evacuation follow explicit profile interpretations. |
| Trade | [Trade](trade.md) covers live Trader traversal, capacity, domestic and international yields, trading posts, plunder, cancellation and return. Discovery and admission share bounded current route-selection permissions while retaining stale map memory. | Simulator routing, transport range and duration conventions. Sukiennice origin bonuses use installed building effects. Some civilization and Congress effects remain partial. |
| Religion | [Religion](religion.md) covers 59 pantheons and beliefs, founding, religious purchases, spreading, inquisitions, evangelizing, gurus, Apostle promotion offers, [Mvemba district Apostle grants](mvemba.md), Martyr relics, military condemnation, theological combat with contextual Tagma support and trade-route pressure. | Simulator pressure, follower and combat formulas, including rounding and promotion-pool cycling. |
| Great people and culture | [Culture](culture.md) covers nine class races, 202 named candidates, movement and targeted activations, including shared [Scientist retirement-site checks](scientist-activation-sites.md) for Mead and Leakey, Lavra expenditure growth, Great Works and theming, archaeology, naturalists, parks and seaside Tourism using current derived Appeal, Rock Bands, live building tourism, Thành Flight conversion, Nkisi work yields and per-rival tourism. | Individual ability details, archaeological history and some tourism modifiers remain approximate or incomplete. |
| Diplomacy | [Treaties and war](diplomacy-treaties.md) cover explicit offers and responses, participant-owned joint-war commitment grants, [friendly territory for upgrades/recovery](friendly-territory.md), connected luxury supply, accepted agreement identities, luxury leases, directional grievances, five progressing alliance types with shared Military Alliance sight, advanced casus belli, joint war and [Enkidu common-war benefits](enkidu.md). | Simulator durations, grievance formulas and some alliance and treaty effects. |
| City-states | [City-state rules](governors-citystates.md) cover envoys with replacement-family building bonuses, suzerainty, quests, unique abilities, army levies, war alignment, conquest and liberation. | [Shared quest lifecycle](citystate-quest-lifecycle.md) covers war cancellation, boost success/failure, peaceful World Era renewal and final-city discard. TrainUnit cancellation uses shared explicit hard stops; unconfirmed cutoffs, soft successor suppression and other impossible-objective detection remain incomplete; ability, conquest and NPC behavior remain approximate. |
| Governors and loyalty | [Governors and loyalty](governors-citystates.md) cover assignment, establishment, promotions, loyalty penalties, foreign-continent Dockyard loyalty, rebellion and typed external defection decisions, including [Court of Love](eleanor.md). | Approximate establishment, pressure, recovery and some individual effects. |
| Environment and eras | [Environment](environment.md) covers fuel and renewable power, emissions, climate and sea rise, reactor aging, configurable Disaster Intensity and disaster immunity effects, era score, ages and ordinary dedications including Heroic choices. | Simulator event distributions, dispatch timing, and some historic-moment and disaster effects. |
| Espionage | [Espionage](espionage.md) covers the ordinary mission roster, city source networks, security, promotion offers, escapes, and capture. [Treaties](diplomacy-treaties.md) can exchange captive spies. | Simulator probabilities, detection, travel and some mission effects. Mode-specific operations remain unsupported. |
| Congress | [Congress](congress.md) covers the ordinary resolution roster, required ballots, Modern diplomatic victory votes, favor costs/ties/refunds, explicit emergency invitations, aid contributions and every ordinary emergency kind with active effects and permanent rewards. All seven [ordinary scored competitions](congress_competitions.md) have proposals, enrollment, clocks, scores and gameplay prizes; [Canadian completion favor](canada-rewards.md) applies at the award boundary. | Approximate scheduling, eligibility, rewards and ties. World’s Fair recruitment credit, ISS victory points and Physics extraction follow documented profile interpretations. Emergency eligibility, contribution magnitudes, simultaneous stacking and several reward magnitudes follow documented simulator policies. Optional-mode competitions remain unavailable. |
| [Outposts and tribal villages](npc.md) | Scout reports, camp raids and naval deployment, standard camp clearing, barbarian city razing with original-capital protection, one-shot village rewards and coastal collection, [rebel partisans during sustained Unrest or Revolt](city-economy.md) | Approximate placement, schedules, unit rosters, reward eligibility and NPC routing. Barbarian Clans and Secret Societies are outside the profile. |
| Victories | [Domination capital claims and Palace succession](capital-identity.md), [science expedition](space-race.md), religion, tourism, diplomacy and [turn-limit score](score-victory.md) | Deterministic simultaneous-result ordering and Gathering Storm-inspired score weights; territory and beliefs are diagnostic, and team scoring is unavailable |

Gameplay, map and policy random streams are persisted separately. Read-only queries do not consume them. Snapshots are versioned simulator JSON with rules identity checks, including expanded domain state; they are not Civilization VI saves. Snapshot round trips and legal-action tests establish internal consistency, not native equivalence. External policy private history is outside the game snapshot; callers must persist it themselves for a mid-activation continuation.

Official scenarios, scenario scripting, multiplayer networking, mods, official maps, proprietary assets and binary save import/export are unsupported. Optional modes are incomplete. Full Civilization VI gameplay remains incomplete.

## Public references

- [Civilopedia: tourism](https://www.civilopedia.net/en-US/gathering-storm/concepts/tourism_1/) describes tourism and boosts from borders, routes and great people.
- [Civilopedia: Exoplanet Expedition](https://www.civilopedia.net/en-US/gathering-storm/wonders/project_launch_exoplanet_expedition/) describes the expedition arrival victory.
- [Civilization Wiki: victory](https://civilization.fandom.com/wiki/Victory_(Civ6)) describes all six victory categories and 50-light-year travel.
- [Civilization Wiki: trade routes](https://civilization.fandom.com/wiki/Trade_Route_(Civ6)), [envoys](https://civilization.fandom.com/wiki/Envoy_(Civ6)), [religion](https://civilization.fandom.com/wiki/Religion_(Civ6)), and [World Congress](https://civilization.fandom.com/wiki/World_Congress_(Civ6)) informed these broad domain relationships.
- [Official base-game manual](https://cdn.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) states the three-envoy unique-leader suzerain condition.

References were consulted on 2026-11-10; tests verify this simulator's documented behavior, not equivalence with Civilization VI.


[Feitoria infrastructure](feitoria.md) now supplies host tile income, stacking
Portuguese route grants, construction access, no-reward pillage, repair,
permanence and capture/Free City removal. [Bankruptcy](bankruptcy.md) includes
current cashflow, savings, installments, downstream religious income, cargo and
levy cleanup and snapshot continuation. Selection/timing and several public-rule
edge cases follow their documented profiles. These additions do not establish
complete standard-game or optional-mode coverage.


Financial roles are explicit in [bankruptcy](bankruptcy.md): major civilizations
and city-states use the modeled ordinary budget; official Barbarian/Free City
financial behavior remains unresolved. [Hanno’s naval grant](hanno-grant.md) now
respects installed civilization availability/replacements; era-based progression
and deterministic equal-era ties remain documented simulator choices.

[City-state improvement Flight tourism](citystate-flight.md) includes Alcázar,
Batey, Colossal Head and Moai through shared conditional plot yields.
[Alcázar fortification](alcazar-fortification.md) uses a declared automatic stance
independent of its flat defense. [Nearby-outpost quests](outpost-quests.md) have
real entry/coastal-raid completion, ordinary envoy consequences, competing or
neutral removal failure, and next-era replacement eligibility. Their radius,
disclosure and other uncertain public-rule details follow the linked profiles.

[Biosphère](biosphere.md) converts renewable generation, including documented
city-level sources, into city-local Tourism. [Cultural dominance](cultural-dominance.md)
now changes outgoing route Gold, offensive spy clocks and foreign citizen loyalty
pressure. Threshold, stacking and community-reported edge cases follow explicit
profiles. [Archaeologist home collections](archaeology.md) now cover acquisition,
vacancy charges, home-only excavation, external fills and retirement/replacement.
[Typed shipwrecks](shipwrecks.md) now have actor-specific civic reveal, ordinary
museum extraction, first rewards and Aquarium/Stave Church consumers, including
neutral submergence cleanup. [Foreign excavation](foreign-archaeology.md) now uses
current directional border access, Terracotta's Archaeologist permission and
territorial StopDigging incidents with external request/response choices.
Historical site generation and political detector/timing profiles remain approximate.

[Tier-four governments](tier4-governments.md) now have their three ordinary
ability/penalty sets, corrected civic requirements and policy slots, including
Corporate Libertarianism. Installed definitions drive project completion,
specialty Culture, unit strength, power, strategic income and Tourism settlement.
[Government-return anarchy](government-switching.md) now retains adoption history,
suppresses government/card benefits and generated national income, preserves
asset-transfer accounting, and expires at the next own activation after its
complete owner-settlement interval. Repeat/speed timing and grant distinctions
follow an explicit approximate profile. [Ordinary Tier 1–3 governments](ordinary-governments.md)
now have their bounded active city, production, combat/experience, trade,
diplomacy and purchase clauses, plus current slots. Installed definitions replace
broad placeholders and stock-name fallbacks. Government/card Favor settles once;
tier-four governments use the same base-Favor owner. [Government Plaza lifecycle](government-plaza-lifecycle.md)
now uses installed tiers, latest adoption identities and independent title/card
eligibility. It enforces empire uniqueness and shared ownership-change teardown,
including Dido capacity and explicit Great Work loss. Rebuild/card retention and
work-loss choices remain approximate. [Political configuration](policy-configuration.md)
now models free opportunities, paid quotes and mandatory external loadout repair;
its configurable progression price is explicitly provisional, with no verified
official equation.

[Colonial policies](colonial-policies.md) now include Offices' loyalty and Taxes'
whole-city production alongside their existing growth and Gold. Shared installed
city-effect consumers own queries and settlement. Current-seat continent behavior
follows the documented Palace profile; conflicting public capital wording and
production stacking interpretations remain explicit.

The stock catalog retains Meritocracy as an inspectable removed-card declaration
with an explicit unavailable reason and no substitute Culture effect. The current
GS-oriented profile rejects selecting it; retained cards yield to external repair.
This does not implement its base-game rules or a separate base-game profile. See
[GS policy catalog](gs-policy-catalog.md).

[National city-state policy income](citystate-policy-income.md) now gives Raj and
Merchant Confederation a capital-independent recurring income path shared with
installment budgets. Collective Activism applies once to recurring national
Culture, including founder and pre-founding Kupe income, without increasing city
borders. ISA retains its national Science path and instant rewards retain their
separate credits. Real/virtual envoy distinctions, settlement order and remaining
Pericles/Kilwa composition follow explicit simulator profiles.

[Ordinary trade capacity](ordinary-trade-capacity.md) now comes from operational
Market/Lighthouse-family buildings, with one ordinary source per city and the
initial slot gated by Foreign Trade. New Trader acquisition counts idle and active
owned trade-capable units; route starts retain their active-route limit. Capacity
loss preserves existing Traders/routes and snapshots. Mixed pillage and selected
production continuation retain explicit public-source interpretations.

[Ordinary specialists](city-economy.md) now use installed district roles,
building slots and per-citizen bonuses across the seven ordinary families and
registered replacements. Tier-three additions reach city modifiers and actual
turn sinks separately from power and regional flat output. Operational loss,
deterministic assignment clamps and repairs preserve external reassignment.
Public power clauses and prerequisite-pillage behavior follow the documented
profile; this does not establish complete city-economy equivalence.

[District pricing](district-pricing.md) now separates scaling from population
capacity, adds underrepresentation discounts and preserves existing placement
locks across suspension, research and ownership changes. Engineering/Neighborhood
and Thành scale independently; Spaceport remains flat. Required research-refreshed
history and owner construction context support consistent production/purchase
quotes and snapshots. Refresh timing, first-copy purchase and research rounding
remain explicit community-source interpretations; capture conversion is separate.

[Ownership normalization](captured-infrastructure.md) now handles district/building
families at common combat, trade, liberation, loyalty and Great Person transfers.
Surviving sites preserve identity, damage, historical cost and paid work; conversion
does not replay completion rewards. A specific foreign-unique removal exception
uses existing cleanup. Compatible Great Works rekey and capacity loss on surviving
conversion uses an explicit owner-only reserve with legal placement and no slot
income. Research-independent conversion, unfinished sites, reserve custody and
the community removal exception remain documented profiles. This does not add
military-only capture damage or establish complete capture equivalence.

[Basil's cavalry city damage](basil-city-damage.md) now reaches ordinary melee
combat: matching-current-majority cities take normal wall and HP damage from
qualifying land cavalry. It retains the shared combat/RNG/capture pipeline;
the underlying damage formula remains approximate.

[Sultan Saladin's combat bonuses](sultan-saladin-combat.md) now include ordinary
military flanking alongside existing support and religious adjacency. Shared
combat owns contributor eligibility and damage; combined promotion/leader/empire
stacking remains an explicit approximate profile.

[Tokugawa Tourism](tokugawa-tourism.md) cancels the ordinary rival-specific
route bonus and adds post-Flight district Tourism in capital-area cities through
the shared source collector. It preserves other route/global bonuses and direct
concert/project grants. District eligibility and capital lifecycle follow the
linked profile; this is not complete Japan coverage.

[Babylon/Hammurabi](babylon-traits.md) separates recurring empire Science from
city-local output and instant research grants. First-district rewards use
current construction eligibility and durable family history across all ordinary
reward families. Palgum has its sourced cost and definition-owned freshwater
Food, including lake/Oasis sources, with operationality and capture handling.
Arithmetic, frozen founder timing and capture-history choices remain explicit
profiles; these paths do not certify complete official-game equivalence.

[Philip II](philip-inquisition.md) uses the installed El Escorial trait for
full removal of other religious presence and a shared current-empire-majority
query for combat. Founded faith, majority faith and a unit's carried faith have
distinct roles. Rival fractional pressure is cleared by full removal; existing
charges, action costs, retirement and RNG ordering remain in their domains.
General religious and combat arithmetic remains approximate.

[Spain content](spain-content.md) uses definition-owned Mission yields,
adjacency, loyalty, placement and pillage rewards, plus Conquistador support and
military-conversion capabilities. Capture keeps immutable faith/war facts,
credits the converter separately from the faith founder, and shares ordinary
grant/deferred-unit and historic-moment kernels. Ordinary-source uncertainties
and shared simulation limits remain explicit. Further work prioritizes shared
rules and ordinary content available to all civilizations.


[Shared conversion rules](shared-conversion-rules.md) distinguish actual
converters from faith founders across ordinary religious actions, theological
combat, passive rounds and existing ability/capture sources. Founder rewards
and founded-faith quests remain independent of Fez actor history; explicit
Spread alone invokes the documented promise/emergency profile. Wartime moments
recur on genuine transitions and stack with a separate first-only holy moment.
Fez source/history, passive base moments, holy recurrence and component-wise
Taj eligibility retain explicit public-source interpretations. Shared government
content is documented above; these additions do not certify complete religion
or government coverage.

[Governor return memory](governor-establishment.md) now preserves fully
established departure history, derives decaying return delays and shares
displacement/neutralization/ownership cleanup. Major decisions remain external;
fogged foreign history is withheld. The numerical decay law is an explicit
approximate profile because the public description supplies no formula.

[Fortified sites](fortifications.md) now include independently attackable City
Centers, Encampments and their replacements, and Oppida: defense capacity/Steel,
ordinary/air/WMD damage, independent external ranged shots, protected occupants,
foreign-entry blocking, district defeat and inner recovery. Real joint Repair
Outer Defenses spends finite city production after the shared incoming-attack
wait. [Military aftermath](military-capture.md) distinguishes peaceful ownership
changes from conquest-only wall/center-building damage. Strength, finishing,
capture residual and recovery allocation remain explicit approximate profiles.
