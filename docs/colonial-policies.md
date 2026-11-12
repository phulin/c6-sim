# Colonial policies

This independently authored Gathering Storm profile is approximate. It does not
establish native parity or complete ordinary policy coverage. Both diplomatic
cards are available to every civilization through ordinary civic eligibility and
checked external policy configuration:

- Colonial Offices, unlocked by Exploration: qualifying cities receive 15% growth
  and 3 loyalty per round.
- Colonial Taxes, unlocked by Colonialism: qualifying cities receive 25% gold and
  10% production at the whole-city yield layer.

These are installed typed policy effects. Anarchy, structural overcapacity,
unslotting and card ineligibility use the existing shared effect suppression.
Retained ineligible cards remain visible for external repair and grant no effects.
There are no new callbacks, caches, serialized facts or random draws.

Production is modified once in city yields, before the selected item's existing
production rate. This reaches units and nonunit orders, including continuous
processes. A process converts that modified output and does not bank production.
The present simulator composes a 10% city bonus and a 50% item bonus as 1.10 × 1.50,
with integer rounding at each existing stage. This is an explicit simulator
composition, not a claim about official ordering with every stock bonus. Loyalty
uses the existing live loyalty breakdown and round update, not a second callback.
Yield amounts use hundredths; loyalty uses whole points.

## Continent anchor and public-source disagreement

All four clauses use `CityCondition::ForeignContinent`: compare the city's known
continent with its owner's **current capital seat**. Missing city continent,
current seat or seat continent fails closed. Other capital consumers retain their
existing profiles; neither immutable first-settlement geography nor the separate
domination claim is substituted here.

The [Colonial Offices](https://civilization.fandom.com/wiki/Colonial_Offices_%28Civ6%29)
and [Colonial Taxes](https://civilization.fandom.com/wiki/Colonial_Taxes_%28Civ6%29)
community Wiki descriptions distinguish the expansion clauses from their
base-game growth-only and gold-only effects. Their wording refers to the original
capital. In contrast, the community [Palace](https://civilization.fandom.com/wiki/Palace_%28Civ6%29)
page explicitly says these two cards follow the replacement Palace after the
original capital is captured. The public [Phoenicia GS guide](https://steamcommunity.com/sharedfiles/filedetails/?id=1896495196)
also describes relocating the capital to shift the colonial bonuses to the old
continent. These sources support retaining the current-seat profile already
specified in [capital identity](capital-identity.md), while leaving contradictory
card wording explicit. They do not resolve universal conquest, recapture and
foreign-held-claim history semantics or establish official engine behavior.

Sources assessed 2026-11-12, using public prose only. Wiki indexed text was
available; direct page access was restricted and no revision date was exposed.
Focused tests use eligible stock cards and checked external loadouts, compare
live yields and loyalty, exercise settlement and process conversion, and use a
canonical changed-seat fixture distinct from the first-settlement/original claim.
The existing capital identity tests cover the separate capital lifecycle.
