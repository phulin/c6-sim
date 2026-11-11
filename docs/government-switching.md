# Government adoption and anarchy

This standalone simulator implements an approximate government-return profile from public descriptions. It does not reproduce the original game engine or establish native parity; complete official gameplay remains unimplemented.

The [Gathering Storm Civilopedia anarchy entry](https://www.civilopedia.net/en-US/gathering-storm/concepts/govt_5/) describes anarchy when returning to an already adopted government, at least three turns, longer repeated returns, no government/policy benefits, no government changes or card slotting, and suppression of Gold, Science, Culture and Faith. It does not supply the complete repeat/speed formula or activation ordering used here.

Each player stores authoritative `government_history` adoption counts, `last_adopted_government_by_tier` identities and a `government_phase`. Counts own return duration; the tier map records successful adoption order, including the destination on entering return-anarchy. Setup records Chiefdom once for majors and city states. Governmentless Barbarian/Free Cities factions have empty histories and stable phases, including factions created by rebellion. New destinations activate immediately; returning selects that destination immediately, clears the policy loadout and enters serialized anarchy. The chosen government remains its real catalog identity for requirements, historical criteria, government-building legacy association and diplomatic classification. There is no synthetic anarchy government or duplicated active-government field.

The simulator duration is `max(3, ceil(3 * prior_destination_adoptions * effective_speed_percent / 100))` owner settlements. Speed zero means the existing effective Standard speed of 100. Arithmetic widens, saturates and rounds upward. Initial Chiefdom counts as one adoption. Linear repeats, speed scaling and rounding are explicit simulator choices, not verified Civ VI formulas. Every existing speed and ordinary repeat remains supported.

An owner's complete settlement, including city production/growth, all recurring systems, completion callbacks and bankruptcy, runs while effects remain suppressed. Only its settlement decrements the counter. Zero remaining stays in anarchy through intervening foreign activations and round callbacks. The next incoming owner activation clears the phase before deferred grants/readiness and publishing external choices. Snapshot restoration preserves the interval and all three RNG streams; missing or inconsistent history, an invalid phase/card combination, or an interval beyond its adoption profile rejects. This state was introduced in snapshot schema 28 and mechanics revision 31; loading also requires the current mechanics fingerprint. Older snapshots reject explicitly.

During anarchy:

- Newly generated Gold, Science, Culture and Faith are zero, including city yields, border Culture, continuous production processes, recurring founder/alliance/trade rewards and instantaneous harvest, pillage, combat, camp/village, Great Person, wonder, civilization and project rewards. Route previews use the same filter. Query composition still evaluates ordinary Food/Production after removing government/card benefits.
- Government definition modifiers, installed government abilities, direct government bonuses and slotted policies confer no benefits. The enforced empty serialized policy loadout also covers consumers that scan cards directly (housing, production, upgrades and religious actions). Slot counts are zero, every card is unavailable, and even an empty `SetPolicies` command rejects. No policy-repair obligation blocks the interval. Slots and externally chosen card loadouts reopen after expiry; the simulator does not pick cards for players.
- Existing balances, strategic stocks, production/research investments, earned legacy cards, trained units, already awarded builder charges and permanent instructions survive. Base strategic extraction/upkeep, maintenance, Food/Production, Great Person points, Tourism, era score, resource grants and ordinary callbacks continue. Government/card contributions to those systems stop.
- Spending remains possible using stored funds under ordinary prerequisites. Movement, combat, production, research selections and diplomacy remain external choices. Loss of a government purchase permission may remove that purchase. Only switching government and slotting policies acquire a direct anarchy ban.
- Bilateral existing-asset transfers remain conserved: deal payments, per-turn treaty receipts, emergency aid and spy theft retain ordinary debit/credit accounting. Refunds also retain their accounting. Fresh emergency prizes and analogous created income are filtered. No treasury rollback is used.
- Eureka/Inspiration credits and outright free technology/civic discoveries remain non-yield grants. Selected research may consume existing banked overflow at zero new income. Project Great Person points and completion callbacks remain; government-building completion selects the latest adopted identity at its matching tier, including a recorded anarchy destination when the selected tier permits it. These are explicit simulator boundary choices where public descriptions leave details unresolved.

Income suppression never skips a reward producer, action cost, callback or random draw. Rewards can be zero while the action still removes a resource, pillages an improvement, clears an outpost, retires a Great Person or completes a project. Generated Gold/Faith credit helpers preserve each caller’s existing additive or saturating arithmetic; transfer paths retain their original accounting.

[Ordinary government effects](ordinary-governments.md) now use installed active definitions,
including tier Favor, wall Favor and supported purchase discounts. These benefits
stop throughout anarchy. [Plaza lifecycle](government-plaza-lifecycle.md) defines tier-matched awards and physical destruction on ownership change.

Political adoption now uses the actor's paid/free government configuration quote;
card repair alone does not waive that quote. Adoption still clears cards, and the
accompanying maximum-feasible complete `SetPolicies` is free external repair.
See [political configuration](policy-configuration.md) for provisional pricing,
opportunity timing and rejection purity.
