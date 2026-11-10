# City production

This independent simulator implements a public-documentation approximation. It
does not claim original-engine or exact Civilization VI behavior.

Implementation status: this document and the unexported `production` module are
preparation for the coordinated model/engine migration. They are not yet a
compiled or delivered public feature. Integration tests are staged outside the
repository until the module is exported.

Each city has one externally selected target and a canonical bank of investments
indexed by the complete typed target (including a district/wonder plot or repair
identity). Switching retains investment and its original resource payment. A
completed copy consumes its investment, so a subsequent unit or repeatable
project starts a fresh commitment. Excess is explicitly unassigned overflow,
transferred once into the next finite selection. Nothing automatically chooses a
successor or repeats a project on behalf of an external policy. Continuous
process projects remain selected and do not accumulate completion progress.

District placement locks its quoted production cost. The quote is also retained
as the completed district's historical construction cost for repairs; research
changes do not reprice either an existing construction commitment or that repair
basis. Strategic unit acquisition payment belongs to the investment and is paid
at start, not completion. Purchases have their own acquisition payment. Buying a
unit does not erase the separate copy already being trained.

Public sources consulted:

- [Civilopedia: Districts](https://www.civilopedia.net/en-US/rise-and-fall/concepts/cities_10/)
  describes physical placement and construction.
- [District, Civilization Wiki](https://civilization.fandom.com/wiki/District_%28Civ6%29)
  documents placement-time cost locking, removing features/resources without
  harvest, and permanent district placement.
- [Production, Civilization Wiki](https://civilization.fandom.com/wiki/Production_%28Civ6%29)
  describes Gathering Storm stripping policy-enhanced overflow. This simulator
  currently retains effective production as a single integer; exact modifier
  attribution and Gathering Storm overflow normalization remain approximations.
- [Civilopedia: Pillaging](https://www.civilopedia.net/en-US/gathering-storm/concepts/combat_13/)
  documents the repair sequence and quarter-cost building repair.

Public documentation does not settle every unfinished-district pillage/capture
edge or obsolete-unit investment conversion. These must remain stated simulator
rules rather than claims of verified Civilization VI mechanics.

The drafted capture rule clears the selected order and preserves city-bound
investments, historical payments and physical construction sites. The drafted
unfinished-district rule rejects pillage/repair until completion. Obsolete unit
migration follows a directly unlocked successor, preserves investment and charges
only additional resource acquisition relative to that investment's historical
payments; distinct already-invested successors remain an external decision.
These rules need coordinated integration and checks before they are usable.

[Wonder, Civilization Wiki](https://civilization.fandom.com/wiki/Wonder_%28Civ6%29)
documents returning half the invested production when another civilization wins
the wonder race. [Unit, Civilization Wiki](https://civilization.fandom.com/wiki/Unit_%28Civ6%29)
describes switching an obsolete unit under construction to its replacement.
