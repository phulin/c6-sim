# Conditional land readiness

This independent approximate simulator installs a `UnitDef.start_movement_bonus`
capability for the Maryannu Chariot Archer (OpenTerrain, +2) and Berserker
(EnemyTerritory, +2). Both retain base movement 2. Installed capabilities, rather
than names or civilization identity, control the behavior: custom definitions can
add/change/remove them. The optional serialized field defaults to no bonus when
absent and participates in the existing rules identity. This field was introduced at
schema/mechanics 22; the current [snapshot contract](api-contract.md) also carries
bankruptcy history. Older snapshots are not implicitly granted new readiness
on import. New rules definitions reject zero/negative bonuses,
base-plus-bonus integer overflow and capability installation on non-land units.
Removal uses `None`, rather than a zero-valued installed bonus.

A pure `readiness::movement_allowance` calculation assigns the budget on player
activation and fresh unit deployment. It combines continuous movement, installed
conditional readiness and the existing start-dependent policies, then applies
Escort Formation limits and mobility sharing. A formation uses its lowest
individual allowance or the highest allowance from an Escort Mobility provider. Assignment records `movement_start`, so
leaving the qualifying tile does not retract movement, and entering one does not
grant movement. Observation/legal-action generation sees the recorded budget;
continuous `unit_stats` does not acquire a terrain-dependent bonus. The helper
reads local tile and diplomatic state for the formation members and draws no RNG.

Public rule descriptions establish Maryannu movement four when beginning on open
terrain and Berserker movement four when beginning in enemy territory:

- [Maryannu Civilopedia (Rise and Fall)](https://www.civilopedia.net/en-US/rise-and-fall/units/unit_egyptian_chariot_archer/)
  gives base two and the conditional four. The Gathering Storm page returned 403
  during this investigation.
- [Berserker Civilopedia (Gathering Storm)](https://www.civilopedia.net/en-US/gathering-storm/units/unit_norwegian_berserker/)
  was identified by the prior public-rule review; direct retrieval returned 403.
  The [Berserker Wiki](https://civilization.fandom.com/wiki/Berserker_(Civ6))
  also describes the enemy-territory bonus.
- The [Heavy Chariot Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/units/unit_heavy_chariot/)
  describes flat tiles without Woods, Rainforest or Hills; this is context for
  interpreting open terrain, not proof that all chariot abilities share a predicate.
- The [Marsh Wiki](https://civilization.fandom.com/wiki/Marsh_(Civ6)) describes
  flat Grassland with additional movement cost; flatness alone does not settle
  whether Maryannu's open-terrain wording includes Marsh.

The following are explicit simulator choices where the available descriptions do
not fully establish the behavior:

- Open terrain means a land tile other than Mountain, without hills, Woods,
  Rainforest or Marsh. Flat Floodplains qualify; Oasis and Geothermal do too.
  Roads, districts and cities do not clear an underlying obstructing feature or
  hill for this test. Marsh exclusion is a conservative approximation, not a
  verified original-game predicate. Water and malformed water features on land
  receive no separate classification beyond these typed tile tests.
- Enemy territory means a tile with a different owner currently at war with the
  unit's owner. Neutral, own and peaceful foreign/open-border tiles do not qualify.
- Both capabilities are land-only: embarked units and units on water receive no
  conditional bonus. This avoids applying a tactical land allowance to transport
  and is not a verified original-game embarkation rule.
- Fresh production, purchase and granted deployment use the same readiness
  calculation at deployment. This preserves the simulator's prior initial-budget
  convention; the public descriptions do not establish original-game acquisition
  timing. Production that cannot deploy still follows existing deferral logic.
- Upgrading consumes movement and attacks under the existing upgrade contract;
  capture/ownership transfer with exhaustion remains exhausted. Neither operation
  reassigns readiness. At the next activation, the current definition, owner,
  territory and war state determine the new budget. Existing preserve/levy
  transfers keep their orders, and snapshots preserve their historical budgets.

[Ordinary chariots](chariot-readiness.md) now install their own open-terrain
bonuses; [Longships](longship-mobility.md) extend readiness to sea-only Coast
conditions. This remains an approximate profile, not native parity or complete
general movement/turn rules. Tests cover actual EndTurn
and successive Move commands, exclusions, entry/exit behavior, policy stacking,
custom capabilities/removal, escort limits/sharing, production/purchase,
upgrade/capture exhaustion, observation agreement, RNG purity and snapshots.
