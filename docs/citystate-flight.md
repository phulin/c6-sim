# City-state improvement Flight tourism

This independent approximate simulator uses public descriptions; this feature is
not native parity or a claim of complete Civilization VI gameplay.

Installed Alcázars, Bateys and Moai convert their supported Culture tile bonuses
to secular Tourism after the current owner's Flight. Colossal Heads convert Faith.
An improvement must operate on a plot in its current owner's city territory,
within three hexes of that city. Citizen assignment and continuing suzerainty are
unnecessary. Pillage disables conversion; repair restores it. Transfer uses the
new owner's research and city context. Existing national, city and per-rival
Tourism modifiers and turn settlement apply through the ordinary tourism ledger.

`ImprovementDef.flight_tourism_source` is optional and authoritative. Custom
installed definitions can grant or remove it. Installers preserve existing custom
definitions. Missing definitions and absent capabilities do not infer a benefit
from the improvement's name. Other existing improvements retain their existing
profile; this change does not establish their range or conversion correctness.

The pure tile composition is shared with citizen yields. It includes conditional
improvement bonuses and supported external tile bonuses, including Nazca Lines
and religious beliefs. It excludes intrinsic terrain, resource, natural-wonder
and environmental fertility yields before composition, and does not apply
city-wide yield percentages to conversion. This avoids duplicating conditional
formulas or undoing already rounded modifiers. Moai's explicit volcanic-soil
improvement bonus still contributes. No new persistent state or RNG is needed.

Public references, checked 2026-11-11 using indexed page text (direct requests to
Civilopedia/Fandom were blocked):

- [Improvement table](https://civilization.fandom.com/wiki/List_of_improvements_in_Civ6):
  four conversion sources, adjacency and civic upgrades, and improvements persisting
  through territory changes.
- [Colossal Heads](https://civilization.fandom.com/wiki/Colossal_Heads_%28Civ6%29):
  Gathering Storm Faith conversion and additional Faith such as Nazca Lines.
- [Tourism](https://civilization.fandom.com/wiki/Tourism_%28Civ6%29):
  workable-area requirement, external yield bonuses, intrinsic-yield exclusions.
- [Ski Resort](https://civilization.fandom.com/wiki/Ski_Resort_%28Civ6%29):
  workable area means at most three hexes; cited only to resolve that radius.

These sources do not validate every interaction or native execution. Existing
profile approximations remain, including mixed Woods/Rainforest counting, Moai
coastal/lake representation and other external tile modifiers. Snapshots preserve
the derived result through authoritative game state and rules identity; they are
simulator snapshots, not Civ VI save files.
