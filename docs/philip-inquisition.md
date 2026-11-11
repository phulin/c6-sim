# Philip II: El Escorial

This independent simulator implements the current public Gathering Storm description: one additional Inquisitor use, complete removal of competing religious presence, and +5 military/religious strength against a civilization following another religion. Older descriptions advertise +4; this profile retains the installed +5. This is an approximate simulator, with no original-engine comparison or complete Spain/native-parity claim.

## Executable behavior

- Common unit construction adds the installed typed `Trait::ElEscorial` charge bonus exactly once, including faith purchases and explicit unit grants. Inquisitors normally have three charges and receive four. Religious-unit initialization is idempotent; no leader-name fallback grants an effect.
- Purchases adopt the purchasing city's majority faith, regardless of the owner's founded faith. The existing city Holy Site/Temple, religion-specific inquisition, faith cost, occupancy and deployment checks remain in force.
- Remove Heresy preserves the Inquisitor's carried faith and the city's secular pressure, removes all other whole and fractional religious pressure, then recomputes followers using the existing proportional model. No carried-faith pressure is invented when none exists, so purging all other faiths can leave a secular city. Ordinary Inquisitors retain their existing 75% whole-pressure removal profile.
- Actions require an owned Inquisitor, charges and movement, a visible owned city, and the existing distance-at-most-one range. Current city owner controls captured-city eligibility. Each accepted use spends one charge and all movement; the final use retires the unit through the existing lifecycle. Rejected commands are atomic. No extra faith or RNG is spent on removal.
- Military and theological +5 strength compare the two civilizations' **current empire majority faiths**, derived from currently owned cities. A faith must be the majority in strictly more than half of those cities; secular cities count in the denominator. Neither a founded faith nor a religious unit's carried faith determines this bonus. Equal faiths, a tie, or either empire having no majority produce no bonus. Military attacks on a city use its current owner. The trait remains active during government anarchy.
- Tourism delegates its pre-existing majority query to the same pure religion-domain query. No majority state or cache is persisted.

Existing external decisions, unit grants, promotion offers, movement/ownership rules and independent RNG streams retain their existing contracts. A purged religion may return from subsequent **new** external pressure; removing old fractional carry prevents an already removed residue being treated as retained presence.

## Public references and limits

Consulted 2026-11-11:

- [Civilization Wiki: Spanish](https://civilization.fandom.com/wiki/Spanish_(Civ6)) explicitly describes empire-majority comparison and no bonus when either empire has no majority.
- [Civilization Wiki: Leaders](https://civilization.fandom.com/wiki/Leaders_(Civ6)) gives the current +5, extra charge and complete-removal clauses.
- [Civilopedia: Religious units and pressure](https://www.civilopedia.net/en-US/gathering-storm/concepts/faith_6/) describes purchased units adopting the city's majority faith.
- [Civilopedia: Inquisitor](https://www.civilopedia.net/en-US/gathering-storm/units/unit_inquisitor/) describes the ordinary Gathering Storm 75% removal.
- [Civilization Wiki: Inquisitor](https://civilization.fandom.com/wiki/Inquisitor_(Civ6)) gives three normal charges/four for Philip II and competing-faith removal.

Public descriptions establish these distinctions; strict-majority tie handling and effects on fractional simulator pressure are explicit simulator interpretations. Existing proportional followers/secular-pressure formulas, generic passive pressure and combat damage remain approximate. This task does not implement historical ruleset selection, rework general religious formulas, or certify all combat methods or city-defense bonuses. Tests cover real purchases/grants, direct religious commands, current ownership, ordinary controls, no-own-presence behavior, reconciliation/serialized replay, final-charge retirement, pure eligibility and actual military/theological combat with matching RNG use.
