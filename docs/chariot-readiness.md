# Chariot activation movement

This independent approximate simulator now installs `OpenTerrain` +1 readiness
on Heavy Chariot (base 2, eligible budget 3) and War-Cart (base 3, eligible budget
4). Neither capability was installed in baseline `1eef6f3`. Maryannu retains its
separate +2 capability. Unique template construction explicitly assigns bonuses,
so ordinary Heavy Chariot readiness does not leak to unrelated uniques.

Public descriptions checked 2026-11-11:

- [Heavy Chariot Civilopedia, Rise and Fall](https://www.civilopedia.net/en-US/rise-and-fall/units/unit_heavy_chariot/)
  lists base movement 2 and one extra movement when beginning on flat land without
  Woods, Rainforest or Hills. The Gathering Storm URL returned 403 during review.
- [War-Cart Civilopedia, Gathering Storm](https://www.civilopedia.net/en-US/gathering-storm/units/unit_sumerian_war_cart/)
  lists base movement 3 and total movement 4 when beginning on open terrain.

Both use the existing [conditional land readiness profile](start-movement.md).
In particular, Marsh exclusion remains a conservative simulator approximation;
the available wording does not resolve every feature interaction. Floodplains,
Oasis and Geothermal remain eligible, hills/Woods/Rainforest/Marsh ineligible,
and embarked units or water/Mountain plots receive no conditional bonus.
No original-game/native parity is claimed.

Definitions are authoritative: changing or removing `start_movement_bonus`
changes the behavior; names and civilizations do not grant it independently.
The existing helper assigns player activation and fresh deployment budgets,
combines policy effects and reciprocal escort limits/sharing, and records the
historical `movement_start`. Leaving a qualifying start does not retract movement;
entering qualifying terrain does not refund it. Continuous unit statistics retain
base movement. Snapshots retain the assigned budget and rules identity.

Horse-camp Heavy Chariots already use `engine::create_unit`, which reaches the
same deployment helper; no NPC or readiness implementation changes were needed.
Focused tests cover actual EndTurn and Move spending/exhaustion, closed-to-open
entry and next activation, snapshot continuation, RNG preservation, custom/removal
authority, policy/escort behavior, terrain exclusions and generated camp units.
Existing deployment, upgrade and transfer conventions in start-movement.md apply.
This small catalog change does not complete general movement or turn rules.
