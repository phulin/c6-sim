# Archaeologist home collections

This independent simulator approximates ordinary Gathering Storm Archaeologists
from public descriptions. It does not claim native parity or complete Civ VI
state, actions, or turns.

An operational Archaeological Museum has three artifact slots and supports one
active Archaeologist. England uses this same Gathering Storm rule: the earlier
British Museum's six slots and two units are not implemented. Ordinary production
and purchase require Natural History, a working museum, a vacancy, and no active
home binding. Selection, purchase and production completion share recruitment
admission. A paused order remains invested when a purchase occupies its museum;
it cannot complete another unit until the binding is released and capacity exists.

The shared constructor binds the actual source city, including deployment on an
adjacent plot. Its trusted precondition requires an eligible explicit home.
Standard stock grants do not supply Archaeologists. Generic source-city building
grants retain their existing pending commitment while a museum is unavailable;
the public optional civilization spawn helper rejects a no-home or ineligible
Archaeologist with `None` before mutation. That helper uses the creation city
center as the source; it never reconstructs a deployed unit's home. Custom internal
grants must preflight this constructor contract. No-home grants are unsupported.

Authoritative work locations and operational slots determine charges. Destroyed
works do not occupy slots. Charges synchronize after culture mutations and at the
engine's common reconciliation checkpoint, which also covers trades, heists and
other work creation. A completed collection retires its unit immediately before
the next decision. Removing an artifact from a previously completed collection
allows replacement recruitment sized to the current vacancies. There is no
persistent vacancy counter.

An excavation may fill only an empty artifact slot in its bound home museum.
Palaces and other cities are excluded. The external policy still selects the
artifact's origin and home slot. A successful dig exhausts its site, records its
historic moment and research event once, and retires the unit on its final vacancy.
The existing full-source requirement on moving artifacts is unchanged.

Museum ownership loss, city razing, museum removal and pillage retire the deployed
unit; repairs allow a replacement. Exceptional unit ownership transfers reject
before mutation. These are deterministic simulator policies: public sources do
not establish all these exceptional cases. Ordinary hostile entry continues to
destroy Archaeologists, with no capture/rebinding mechanic. Unit destruction or
voluntary deletion releases the binding. Old or manually assembled snapshots with
unbound Archaeologists are rejected explicitly; present position never supplies a
missing home. Owner-safe observations disclose bindings only for the observing
player's units and owned operational homes.

[Typed shipwrecks](shipwrecks.md) add civic revelation and extraction rewards;
[foreign archaeology](foreign-archaeology.md) supplies current access, Terracotta
and political consequences. Historical artifact generation and Heroes mode remain
incomplete. Artifact placement never falls back to universal storage when its
home becomes unusable.

Public basis: [Archaeologist (Rise and Fall Civilopedia)](https://www.civilopedia.net/en-US/rise-and-fall/units/unit_archaeologist/)
describes home-city storage; [GS Archaeological Museum](https://www.civilopedia.net/en-US/gathering-storm/buildings/building_museum_artifact/)
lists three artifact slots; the [Archaeologist overview](https://civilization.fandom.com/wiki/Archaeologist_(Civ6))
describes one unit per museum, vacancy charges and retirement after external
collection fills. The [English overview](https://civilization.fandom.com/wiki/English_(Civ6))
distinguishes Gathering Storm's Workshop of the World from the former British
Museum. These are public-reference approximations, not original-code evidence.
