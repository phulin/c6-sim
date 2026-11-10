# City production

Each city has one selected order. The city bank keeps separate investments for
finite targets, including the plot for a district or wonder and the target
identity for a repair. Switching orders preserves work and any strategic
resources already paid. Completing an item removes its investment, leaving
excess production for the next finite order. Policies choose the next order,
including another copy of a completed project. A continuous process uses the
selected order directly and leaves existing overflow available.

Starting a strategic unit charges the quoted stock once. Resuming or completing
that copy uses the same payment record. Buying a separate copy has its own
quote and preserves the copy being trained. If deployment is blocked, the
selected order retains its work and payment until a slot opens.

Starting a district places it immediately, reserves the plot, removes eligible
terrain features, improvements and bonus resources without a harvest, and
records the quoted cost on the district. The placed site contributes to
adjacency and occupies a district slot. It gains its own operational benefits
and building eligibility after completion. The same district identity and cost
survive completion, and repairs use that historical cost. [Civilopedia district
placement](https://www.civilopedia.net/en-US/rise-and-fall/concepts/cities_10/).
[District cost and placement rules](https://civilization.fandom.com/wiki/District_%28Civ6%29).

The simulator keeps placed sites through temporary hazards and excludes them
from pillage and repair until completion. Permanent sea rise destroys the
district and removes its construction and repair orders. Ownership transfer
clears the selection and preserves city investments and their historical
payments. Razing removes the city and its investments. [Civilopedia
pillage and repair](https://www.civilopedia.net/en-US/gathering-storm/concepts/combat_13/).

When another city completes a wonder, losing investments are canceled and half
their work becomes overflow. During turn upkeep, the simulator may migrate a
selected unit to its eligible direct successor if it can pay the additional
strategic cost. An independently invested successor or insufficient stock leaves
the existing order in place. [Wonder race
rules](https://civilization.fandom.com/wiki/Wonder_%28Civ6%29). [Unit
obsolescence](https://civilization.fandom.com/wiki/Unit_%28Civ6%29).

These are public-rule approximations. District discount formulas, the effects
of temporary hazards on unfinished construction, capture inheritance, and
obsolete unit payment details remain simplified. Overflow preserves effective
production as a single integer, including production modifiers. [Gathering
Storm overflow](https://civilization.fandom.com/wiki/Production_%28Civ6%29).
