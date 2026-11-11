# Charged worker operations

This independent simulator approximates Civilization VI: Gathering Storm using public descriptions. It does not claim original-engine parity or complete gameplay.

Ordinary construction uses `Command::ImproveTile { builder, plot, improvement }`. The explicit plot is the single canonical target: existing improvements require the worker's current plot; definitions may allow an adjacent target. Placement, charge, movement, civilization access, revealed resources and prerequisites are checked before mutation. Site ownership/protection applies to the target, so an adjacent worker may stand in a city. `ImprovementDef` owns target range, same-kind spacing, forbidden features, pillage/removal permission and workability.

`UnitDef.worker` separates repair, feature clearing, fallout cleanup and improvement removal from ordinary construction. Legion and Toa clear Woods, Rainforest and Marsh with one charge; Nau does not clear features. These military workers can repair while a charge remains without spending it, or spend a charge to clean fallout. Repairs spend the remaining movement allowance. Military workers survive their final charge; Builders and Military Engineers retain their existing exhaustion removal. Existing Roman Fort, Pā, Feitoria and improvement-removal commands remain separate. Military work capabilities and unspent charges survive upgrades, without granting ordinary construction or the former unit's unique infrastructure to the upgraded unit.

Worker preparation borrows the acting unit, player, target and bounded placement context. The same assessment consumes actor observations for menus, without cloning Game or filtering menus through authoritative validation. Observation projection exposes current constructibility permission for reachable targets, analogous to founding permission. A hidden spacing obstruction can deny permission without exposing its identity or plot record. Strategic resources remain redacted and cannot grant hidden resource placement exceptions. No worker validation consumes RNG.

The public references establish the broad abilities, while rewards and restrictions remain this simulator's profile. [Feature removal](feature-removal.md) now shares Mining/Woods, Bronze Working/Rainforest and Irrigation/Marsh gates between work and destructive placement. Its typed Food/Production credits reuse resource-harvest scaling and callbacks; base amounts, rounding, overflow, feature-requiring wonder sites and other limits remain documented approximations. Work remains restricted to owned, undeveloped, unprotected visible targets; neutral/city-state work and foreign Feitoria repair remain limited, and fallout cleanup retains its owned-plot rule. The three removable feature types are explicit. [Resource harvesting](resource-harvesting.md) uses current installed permission for Builders and Military Engineers independently of ordinary construction and earned maintenance. Upgrade inheritance is directly documented for Legion; applying earned maintenance retention to Toa/Nau is an analogous simulator rule rather than a native-parity claim. [Rainforest Lumber Mills](lumber-mills.md) retain the feature and additionally require Mercantilism.

Public sources consulted:

- [Legion](https://civilization.fandom.com/wiki/Legion_%28Civ6%29): construction charge, terrain clearing, repair and fallout achievement.
- [Toa](https://civilization.fandom.com/wiki/Toa_%28Civ6%29): free repair/removal and charged feature/fallout clearing.
- [Nau](https://civilization.fandom.com/wiki/Nau_%28Civ6%29): repair while charges remain and charged fallout clearing.
- [Zigzagzigal's Rome guide](https://steamsolo.com/guide/zigzagzigal-s-guides-rome-gs-sid-meier-s-civilization-vi/): Woods/Rainforest clearing, repair and retained charge on upgrade.


Repair preserves the activation activity fact. A worker repairing before
rest-breaking actions can recover on its next activation; repairing after moving
or attacking does not restore rest eligibility. Ordinary recovery and defensive
stance use the shared [activity model](activity.md).
