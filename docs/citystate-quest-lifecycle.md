# Ordinary city-state quest lifecycle

This standalone simulator implements an approximate public-reference profile, not
native Civ VI parity. The [Civilization Wiki city-state quest description](https://civilization.fandom.com/wiki/City-state_%28Civ6%29#City-state_quests)
describes incomplete requests persisting across World Eras, cancellation on war,
failure when an unboosted requested technology or civic is researched, and renewal
in the next World Era after peace. The [World Era description](https://civilization.fandom.com/wiki/Era_%28Civ6%29#World_Era)
uses the shared era rather than a major's personal research era.

The authoritative pending request remains `CityState.quests`. Success removes
exactly the matching objective, records `quest_completed_era`, then grants one base
envoy through the existing reward owner, retaining its multipliers and callbacks.
Issuance, offers and resolution require a living city-state issuer with an owned
city; success also requires a living major recipient. The canonical city-loss
boundary discards pending requests immediately on final-city loss, before later
callbacks. No capital-history inference or future-event inspection is needed.
Failure removes only the matching objective, records `quest_failed_era`, and grants
no quest reward. Either resolution blocks replacement for that pair in that World
Era. Stable copied objective facts prevent downstream callbacks from consuming a
different newly created request. Repeated callbacks find no matching request.

The central research boost producer completes matching technology/civic requests
synchronously after marking the boost and before any instant research completion.
`ResearchCompleted` fails a still-pending unboosted request; the simulator-specific
direct `Research` request succeeds independently. Round reconciliation uses the same
resolution helpers, checking success before impossibility. The ordinary semantic
event queue settles before another external decision.

Construct a District resolves when a matching district finishes for the
recipient. Production, outright purchase and completion grants such as Panama
Canal's side districts all qualify. A replacement fulfills a pending request for
its base district. Placing a site, repairing a district and transferring a city
leave the request pending. New offers use the recipient's district definitions,
including unique replacements, and exclude the City Center, which founding
supplies automatically. Leader-specific restrictions apply at construction. An
already finished district of the same family in a currently owned city prevents
an offer, including pillaged and captured districts. A placed site remains
eligible. These acquisition and offer rules are the simulator's interpretation of
the publicly described construction objective. [City-state quests](https://civilization.fandom.com/wiki/City-state_%28Civ6%29#City-state_quests) ·
[District construction and replacements](https://civilization.fandom.com/wiki/District_%28Civ6%29)

Send a Trade Route resolves at establishment by the quest recipient to a city
owned by the issuer. An active route to the issuer continues to prevent a new
offer. Subsequent cancellation, plunder or destination capture leaves the reward
intact. Missing research, the search for a legal construction site and full trade
route capacity still allow issuance for these objectives.
[City-state quests](https://civilization.fandom.com/wiki/City-state_%28Civ6%29#City-state_quests) ·
[Gathering Storm Civilopedia — Trade Routes](https://www.civilopedia.net/en-US/gathering-storm/concepts/trade_1/)

Convert the City-State to Your Religion is available to a living major with a
founded religion when the issuer follows another faith or has no religious
majority. For an issuer with one city, that city follows a religion when more than
half its citizens follow it. For a multi-city issuer, the simulator uses its
existing empire majority rule and requires more than half of the currently owned
cities to follow the religion. [City-state quests](https://civilization.fandom.com/wiki/City-state_%28Civ6%29#City-state_quests) ·
[Gathering Storm Civilopedia — Religious Units and Pressure](https://www.civilopedia.net/en-US/gathering-storm/concepts/faith_6/) ·
[Gathering Storm Civilopedia — Religious Victory](https://www.civilopedia.net/en-US/gathering-storm/concepts/victory_5/)

A qualifying conversion credits the religion's founder, including conversions
through passive pressure or another player's action. When the conversion event
resolves, the converted city must still belong to the issuer recorded at
conversion, and both the city and the issuer must follow the converted faith.
A majority gained through city transfer alone leaves a pending quest open.

An actual new war cancels the involved city-state/major request before subsequent
war effects, in either declaration direction and for suzerain-aligned wars.
Unrelated requests and peaceful suzerain changes survive. War also inserts the
serialized `(issuer, recipient)` pair in `quest_war_suspended`, even if no request
was pending. Peace alone does not clear that barrier. Each actual World Era change
clears only currently peaceful pairs; a war continuing into a new era followed by
peace therefore waits until the following era. No failed history is invented for
wartime eras without an outstanding request. Personal era changes never clear it.
The empty set initializes fresh state only. Schema 32/mechanics 42 reject previous
snapshot versions: missing past war/peace history cannot be inferred or safely
resumed. Container deserialization defaults do not provide a snapshot migration.

The same admission predicate controls issuer-owned offers and checked issuance.
First contact and renewal make semantic offers available to the issuer's explicit
NPC policy. No quest is automatically selected, and recipients have no claim
command. Foreign observations receive no recipient inventories or issuer grants.
Stale issuance rejects before mutation or random draws. Resolution itself consumes
no random draws; the existing reward callbacks retain their own documented effects.

The explicit simulator elimination profile discards requests on final-city loss,
without quest rewards or invented success/failure. Historical outcomes remain.
Liberation grants its separate envoys, but neither restores old requests nor clears
a war suspension. A peaceful era boundary can clear a historical dead issuer's
barrier; dead issuers still cannot offer quests. Outpost requests retain their typed
plot identity and central removal/queued clearing contract; a war before the queued
clear prevents its reward, and stale callbacks cannot consume a different objective.

[Unit availability](unit-availability.md) now filters TrainUnit offers to actual
owner-available, unlocked, trainable and non-obsolete kinds, without demanding
current funds, strategic stock or deployment space. Requests use exact kind keys.
ResearchCompleted and round reconciliation fail requests only for an explicit
hard cutoff or identity exclusion, through the canonical matching failure path.
Missing unlocks and temporary acquisition failures never cancel a request. Stock
coverage remains partial and resource-sensitive successor suppression is
unsupported.

Recruit a Great Person requests follow the simulator's shared class races.
An active candidate can outlast its era. If it is gone, the race stays open only
while its era-eligible pool has an unclaimed and unskipped candidate. The Great
Prophet race also uses the existing recruitment and religion limits. A player
who previously recruited a Great Prophet or founded a religion cannot receive
another Great Prophet request. Permanent civilization and leader restrictions
apply to their respective classes. [City-state quests](https://civilization.fandom.com/wiki/City-state_%28Civ6%29#City-state_quests) ·
[Gathering Storm Civilopedia — Earning Great People](https://www.civilopedia.net/en-US/gathering-storm/concepts/greatpeople_2/)

Points, patronage funds, deployment space, and personal passes on a candidate
have no effect on quest feasibility. Every queued recruitment completes eligible
matching requests before exhaustion fails remaining requests at the decision
boundary. Round reconciliation also covers stale requests. Both outcomes use
the usual World Era reissue rules, and other impossible objectives still need
their own availability rules.
