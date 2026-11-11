# Viking Longship coastal readiness

This independent simulator profile installs base movement 3 plus one whole
movement point when a Viking Longship receives readiness on Coast terrain.
The installed `UnitDef.start_movement_bonus` uses `CoastalWaters`; callers can
remove it or install another positive amount on a custom sea unit. Admission
requires Sea for this condition and Land for OpenTerrain/EnemyTerritory, and
rejects nonpositive or overflowing amounts.

Public references (consulted 2026-11-11):

- [Civilization Wiki: Viking Longship](https://civilization.fandom.com/wiki/Viking_Longship_(Civ6)) lists base movement 3 and a one-point coastal bonus.
- [Civilopedia: Viking Longship](https://www.civilopedia.net/en-US/rise-and-fall/units/unit_norwegian_longship/) lists base movement 3 and four movement in coastal waters.
- [Civilization Wiki: Movement](https://civilization.fandom.com/wiki/Movement_(Civ6)) explains that spendable movement boosts require starting under the boosting factor; entering its range midturn does not grant extra movement.

The start-Coast allowance is an inference combining the unit description with
the general movement explanation. The unit-specific description alone does not
specify timing. This is an explicit approximate public-reference profile, without
original-game inspection or native comparison. It does not claim full Civ VI
movement or UI-stat equivalence.

The shared readiness path assigns the bonus on owner activation and fresh
production/purchase deployment. It does not change the continuous movement stat
or entry prices. Leaving Coast retains the assigned allowance; entering Coast,
including repeated Coast/Ocean crossings, never refunds or grants points. A
spent ship waits for its next activation. Existing escort limits and policy
bonuses compose through the existing shared allowance calculation. Ownership
transfer and upgrades retain their existing exhaustion semantics.

Coast means the board's Coast terrain tag, irrespective of ownership or adjacent
land. Ocean and land city/Canal passages do not qualify. There is no separate
lake terrain tag here; any lake represented as Coast qualifies. City/Canal/lake
special cases and dynamic UI movement maxima are not established by these
references. Existing Norwegian healing and coastal raid code is unchanged.

`tests/longship_mobility.rs` exercises actual MoveUnit/EndTurn, exhausted-budget
rejection, mixed-water crossing, observed/direct options, snapshot continuation,
RNG stability, custom/removal controls and condition-specific rules admission.
