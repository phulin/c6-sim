# Unit availability

This is an independently authored approximate public-reference profile, not an
official game database or native Civ VI parity claim. `UnitDef.obsolete_technology`
and `obsolete_civic` are editable optional registry keys. Researching either is a
permanent stop for new training and currency purchase. Registry validation checks
the respective research registries; snapshots retain the rules identity and
production bank, with no persistent availability cache.

`unit_economy::availability` separates owned content identity, the actual unit's
technology/civic unlock, explicit permanent obsolescence and acquisition mode.
`civilization::content_available` still owns identity: an owned unique hides its
ordinary base even while the unique is locked. Unique templates do not inherit
ordinary hard stops. Custom definitions and all civilizations use the same kernel.
Upgrade lineage alone establishes no hard stop. Existing field units survive;
upgrades continue using their separate owner-resolved target and funding checks.
Field upgrades intentionally do not apply training hard stops to their targets.
They select the latest consecutively researched actual owner successor before
checking final funding; see [field progression](unit-progression.md).

Training, purchasing and observed construction queries share this kernel. A
fresh military order gives way to any later same-domain kind in its owner's
consecutively researched upgrade chain that can be recruited in the same rank
with current strategic stock. The check uses actual owner replacements, the
city's resource discount and the full formation charge. It considers each
researched tier, including through hard-stopped or strategically unaffordable
intermediates, and stops at a missing, unowned or unresearched edge. A cyclic
custom chain leaves the older option eligible for the regular checks. The
successor must pass its own recruitment, hard-stop and purchase-currency gates.
Current currency balances and deployment space remain separate acquisition
checks. This approximation follows reports that Gathering Storm makes an older
unit available when stock needed for its successor runs low. [Warrior and
Swordsman purchase and production reports](https://steamcommunity.com/app/289070/discussions/0/6760518612027541798/),
[fallback across strategic resources](https://steamcommunity.com/app/289070/discussions/0/1638675549014174291/).

The stock check applies to new selections, purchases and unfunded queue
appends, and again when an unfunded order reaches the queue head. A suppressed
order stays queued and can be retried when stock drops. An existing investment
for the same kind and formation can resume subject to hard availability and
city constraints. A second copy needs its own admission. Waiting directives
defer their own strategic payment until they start.

TrainUnit offers require an actual owned, unlocked, trainable and non-obsolete
kind. They exclude foreign uniques, replaced bases, PurchaseOnly, GrantedOnly
and Specialized kinds, while requiring neither current currency, strategic stock
nor spawn space.
Requests match exact kinds. Production, purchases, upgrades and levy resolve
through the same once-only acquisition completion owner. No historical base quest is
remapped to a unique or successor.

ResearchCompleted immediately fails matching requests made irreversibly impossible
by an explicit cutoff or identity exclusion. Round reconciliation handles imported
or manually edited state. Missing unlocks, strategic stock, currency and deployment
space never cancel a pending request. Canonical failure retains living-issuer and
recipient guards, removes only the matching request, grants no envoy and blocks
same-World-Era reissue. Identity changes in invalid/imported pending requests use
the same narrow failure rule.

The existing deterministic one-edge production migration remains an approximate
profile. It resolves the owner's direct successor, checks its acquisition
eligibility, refuses to overwrite an independently invested successor and pays
only any additional strategic material over the historical receipt. Formation and
work transfer with that receipt; it never refunds prior material. If the old kind
is unavailable and migration cannot proceed, only the selection is cleared. Exact
banked work and historical payment survive for external reselection, including
snapshot round trips. Research callbacks and round reconciliation consider only
unavailable orders, so repeated callbacks cannot migrate a still-available result
again. Normal turn settlement retains its existing opportunistic migration of
available orders. New production credit reconciles unavailable selections first.
Native conversion timing and payment rules, and special cases in successor
suppression, remain outside this profile.

## Installed ordinary cutoff coverage

Public per-unit infoboxes reviewed 2026-11-12 establish the following 28 rows.
The other 37 ordinary rows omit the field in the reviewed infobox; missing metadata
means unconfirmed, never a positive claim that the unit can never become obsolete.
Unique-specific cutoff coverage remains unconfirmed. The generic Wiki Obsolete
page's Warrior example conflicts with the per-unit infobox, so this profile uses
the latter. [Warrior](https://civilization.fandom.com/wiki/Warrior_%28Civ6%29),
[unit rules and conversion](https://civilization.fandom.com/wiki/Unit_%28Civ6%29),
[city-state quest cancellation](https://civilization.fandom.com/wiki/City-state_%28Civ6%29).

| Unit | Technology stop | Civic stop | Public reference |
| --- | --- | --- | --- |
| slinger | machinery | — | [Slinger](https://civilization.fandom.com/wiki/Slinger_%28Civ6%29) |
| warrior | gunpowder | — | [Warrior](https://civilization.fandom.com/wiki/Warrior_%28Civ6%29) |
| spearman | metal_casting | — | [Spearman](https://civilization.fandom.com/wiki/Spearman_%28Civ6%29) |
| swordsman | replaceable_parts | — | [Swordsman](https://civilization.fandom.com/wiki/Swordsman_%28Civ6%29) |
| horseman | synthetic_materials | — | [Horseman](https://civilization.fandom.com/wiki/Horseman_%28Civ6%29) |
| heavy_chariot | combustion | — | [Heavy Chariot](https://civilization.fandom.com/wiki/Heavy_Chariot_%28Civ6%29) |
| archer | ballistics | — | [Archer](https://civilization.fandom.com/wiki/Archer_%28Civ6%29) |
| catapult | steel | — | [Catapult](https://civilization.fandom.com/wiki/Catapult_%28Civ6%29) |
| crossbowman | advanced_ballistics | — | [Crossbowman](https://civilization.fandom.com/wiki/Crossbowman_%28Civ6%29) |
| knight | composites | — | [Knight](https://civilization.fandom.com/wiki/Knight_%28Civ6%29) |
| pikeman | composites | — | [Pikeman](https://civilization.fandom.com/wiki/Pikeman_%28Civ6%29) |
| musketman | advanced_ballistics | — | [Musketman](https://civilization.fandom.com/wiki/Musketman_%28Civ6%29) |
| bombard | guidance_systems | — | [Bombard](https://civilization.fandom.com/wiki/Bombard_%28Civ6%29) |
| field_cannon | telecommunications | — | [Field Cannon](https://civilization.fandom.com/wiki/Field_Cannon_%28Civ6%29) |
| infantry | satellites | — | [Infantry](https://civilization.fandom.com/wiki/Infantry_%28Civ6%29) |
| galley | steam_power | — | [Galley](https://civilization.fandom.com/wiki/Galley_%28Civ6%29) |
| quadrireme | steel | — | [Quadrireme](https://civilization.fandom.com/wiki/Quadrireme_%28Civ6%29) |
| caravel | combined_arms | — | [Caravel](https://civilization.fandom.com/wiki/Caravel_%28Civ6%29) |
| frigate | lasers | — | [Frigate](https://civilization.fandom.com/wiki/Frigate_%28Civ6%29) |
| privateer | lasers | — | [Privateer](https://civilization.fandom.com/wiki/Privateer_%28Civ6%29) |
| battering_ram | — | civil_engineering | [Battering Ram](https://civilization.fandom.com/wiki/Battering_Ram_%28Civ6%29) |
| siege_tower | — | civil_engineering | [Siege Tower](https://civilization.fandom.com/wiki/Siege_Tower_%28Civ6%29) |
| courser | synthetic_materials | — | [Courser](https://civilization.fandom.com/wiki/Courser_%28Civ6%29) |
| cuirassier | combustion | — | [Cuirassier](https://civilization.fandom.com/wiki/Cuirassier_%28Civ6%29) |
| pike_and_shot | combined_arms | — | [Pike and Shot](https://civilization.fandom.com/wiki/Pike_and_Shot_%28Civ6%29) |
| man_at_arms | gunpowder | — | [Man-At-Arms](https://civilization.fandom.com/wiki/Man-At-Arms_%28Civ6%29) |
| trebuchet | steel | — | [Trebuchet](https://civilization.fandom.com/wiki/Trebuchet_%28Civ6%29) |
| line_infantry | replaceable_parts | — | [Line Infantry](https://civilization.fandom.com/wiki/Line_Infantry_%28Civ6%29) |

Unconfirmed ordinary rows: `settler`, `builder`, `trader`, `scout`, `cavalry`, `ranger`, `tank`, `artillery`, `anti_tank_crew`, `modern_at`, `machine_gun`, `helicopter`, `mechanized_infantry`, `modern_armor`, `rocket_artillery`, `ironclad`, `battleship`, `submarine`, `destroyer`, `nuclear_submarine`, `missile_cruiser`, `aircraft_carrier`, `biplane`, `fighter`, `bomber`, `jet_fighter`, `jet_bomber`, `observation_balloon`, `drone`, `military_engineer`, `medic`, `supply_convoy`, `anti_air_gun`, `mobile_sam`, `skirmisher`, `spec_ops`, `giant_death_robot`.

Specialized acquisition definitions reject generic training and both currency
purchase forms, retaining their dedicated domain actions. Rock Bands use this
mode. Religious purchases use PurchaseOnly; Great Prophets use GrantedOnly.
These metadata corrections prevent specialized units leaking into training offers.
Actual field upgrades and dedicated Rock Band purchases now invoke the existing
matching acquisition quest hook; production/purchase events and levy retain their
existing completion paths. Duplicate callbacks still find no matching request.
