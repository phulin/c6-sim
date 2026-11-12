# Atomic field upgrades

This independent, approximate Civilization VI-inspired simulator uses a bounded
public-reference progression policy. It does not claim native parity or a fully
established Civ VI upgrade algorithm.

`UpgradeUnit` selects the latest consecutively researched successor through
`UnitDef.upgrades_to`. Each edge first resolves the actual owner's replacement,
then checks that actual definition's technology and civic requirements. Traversal
continues through the actual replacement's own edge. A locked first destination
rejects the command. A later locked destination stops at the last unlocked unit;
a locked unique never falls back to its ordinary base or bypasses the gap.
Reachable cycles, missing definitions and unavailable owner identities reject
explicitly rather than yielding a partial upgrade. No graph cache is stored.

Selection is independent of gold and strategic stock. The existing quote evaluates
the original and final definitions once, applying formation, policy, levy and
resource exemption modifiers once. Source/final resource equality waives material;
intermediate material requirements neither debit nor credit stock. If the final
quote cannot be funded, the entire command fails without an earlier affordable
fallback. The observed action space and authoritative command use this same plan.

Execution retains the existing UnitId, owner, plot, health, experience, promotions,
formation, training bonuses, charges, embarkation, resource exemption and levy
membership. Its existing action effects consume movement and attacks, clear rest
and standing orders, and run the normal final-kind creation/acquisition hooks once.
Skipped kinds receive no acquisition hook, payment, event or quest completion.
Only an exact final-kind TrainUnit request completes; failed funding preserves all
state, RNG and pending requests. Snapshots need no additional serialized field.

Training hard stops remain separate. They do not remove existing field units or
block their traversal. This does not change predecessor training/purchase
availability, one-edge production migration, historical production receipts, quest
offer generation or any unique ability. Resource-sensitive successor suppression
for new acquisition remains unsupported.

## Evidence and limits

Public player reports describe Warrior upgrades offering a researched Musketman
without an affordable Swordsman fallback when Niter is absent: [December 2023
report](https://www.reddit.com/r/civ/comments/18efynl/is_upgrading_a_unit_to_the_nonlatest_technology/)
and [February 2024 report](https://www.reddit.com/r/CivVI/comments/1ahixjx/).
Reports of needing Iron Working before upgrading despite knowing Apprenticeship
motivate the contiguous research rule: [September 2021 discussion](https://www.reddit.com/r/CivVI/comments/pr8eqw/it_is_possible_to_study_apprenticeship_without/).
These are player observations, not a primary specification or universal test.
The chosen traversal policy is an inference from them.

[Endpoint price examples](https://www.reddit.com/r/civ/comments/hung7g/civilization_vi_unit_upgrade_chart_preview_link/)
support one original-to-final charge rather than summed edge fees. A [February
2025 resource report](https://www.reddit.com/r/CivVI/comments/1ifw1l2/)
distinguishes Warrior-to-Man-at-Arms material from Swordsman-to-Man-at-Arms,
consistent with comparing source/final resources. The existing [unit economy](unit-economy.md)
documents the approximate formula, resource costs, modifiers and rounding.

These reports do not establish all unique replacement, civic-gap, noncombat,
custom graph or hard-obsolete target cases. In this profile those cases use the
explicit shared policy above. They do not establish acquisition suppression stock
thresholds, city context, formation discounts or conversion timing. No native code,
proprietary rules data or original-engine comparison underlies this feature.

`tests/field_upgrade_progression.rs` exercises real commands, observed frames,
shared quotes, contiguous research gaps, owner replacements, invalid graphs,
endpoint materials, formation/discounts, final-only quest completion, atomic
funding failure and snapshot continuation. Existing direct-upgrade and production
lifecycle tests remain separate regressions.
