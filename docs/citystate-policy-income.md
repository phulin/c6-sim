# National recurring city-state policy income

This is an independent, approximate Gathering Storm profile based on public prose.
It does not establish native parity or exact original-game ordering. All four
cards already had effect consumers; this change repairs the allocation boundary.

| Installed policy effect | Stock card | Recurring scope |
| --- | --- | --- |
| `SuzerainYields` | Raj | +2 Science, Culture, Faith and Gold per suzerain, once nationally |
| `EnvoyGold` | Merchant Confederation | +1 Gold per real assigned envoy at living city-states, once nationally |
| `SuzerainYieldPercent.science` | International Space Agency | +5% per suzerain on recurring national Science |
| `SuzerainYieldPercent.culture` | Collective Activism | +5% per suzerain on recurring national Culture |

Pure `ordinary_content::policy_recurring_yields` consumes the current installed
effects through `active_policy_effects`; policy names do not grant fallback
benefits. Unslotted/unavailable cards, invalid capacity and anarchy suppress these
effects. Fixed income belongs to a living major independently of its capital,
city count, city amenities, loyalty and local multipliers. A living major with no
cities can receive it. These capital-independent and cityless interpretations
are profile choices, not independently verified native facts.

Suzerain counts reuse the existing unique effective-envoy leader (minimum three),
including established Amani and Puppeteer, and require living typed city-state
targets. Merchant Confederation counts real assignments only, excluding the
unassigned pool, virtual governor envoys, dead targets and non-city-state targets.
Retained wartime assignments count. The distinction from virtual envoys is a
retained simulator bound, not a claim about all original-game governor interactions.
Existing suzerain/war diplomacy limitations remain; no new diplomacy lifecycle is
introduced. An alive typed city-state need not have a city in a synthetic fixture.

At owner economy settlement, after existing upkeep/environment refresh and before
city growth, production completions and their callbacks, the engine freezes city
outputs, fixed policy income, founder Science/Culture and Kupe pre-founding
Science/Culture. Science sums these recurring sources before the existing additive
empire factor (including ISA and Babylon). Culture sums city output, World Church,
Kupe and fixed policy Culture before the additive Collective Activism factor.
Each national factor applies once to the aggregate hundredths: clamp at zero,
multiply by `max(0, 100 + percent)`, truncate toward zero, saturate at `i32::MAX`.
Counts, rates and fixed-income accumulation use widened/saturating arithmetic.
Derived values are never persisted and queries consume no RNG.

National Culture credits the existing civic investment/overflow owner, which
records spent Culture in HistoricalCulture (`lifetime_culture`); unspent overflow
continues following that owner's existing convention. City borders use unchanged
local Culture. Founder and Kupe recurring Culture no longer receive a second
separate payment. Religion Gold/Faith, Kupe's other callbacks and instant rewards
retain their existing paths. Current-state `player_recurring_science` and
`player_recurring_culture` previews use this arithmetic; preceding upkeep can
change their inputs before the freeze point. Callback ordering and all cross-feature
rounding/stacking remain simulator approximations.

Fixed Gold joins the treasury once. The owned `TermsBudget.net_income` projection
and authoritative installment affordability both add the same pure fixed Gold
once. Their pre-existing unit/building maintenance and other income projection
limits are unchanged. Bankruptcy observes the actual settled treasury normally.
Raj's separate +2 Gold city-state route clause remains on its existing city/route
path. Custom `SuzerainYields` Food/Production retain their capital-local behavior;
custom non-Science/non-Culture suzerain percentages retain their local channels.
There is no new national Food or Production concept.

The percentage boundary covers recurring output, excluding instantaneous kills,
pillage, harvest, Great People and generic research grants. In particular Margaret
Mead's instant Science/Culture use their original credit path without CA/ISA.
This scope follows the existing ISA profile and is not proof of every native
instant-reward interaction. Pericles, Kilwa and other civilization/local modifier
pipelines are not migrated; their surrounding percent composition remains an
explicit approximation rather than a claim of complete empire-yield exactness.

## Public references

Public prose reviewed 2026-11-12; these sources do not establish engine ordering.

- [Raj, Gathering Storm Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/governments/policy_raj/) and [Wiki example](https://civilization.fandom.com/wiki/Raj_%28Civ6%29).
- [Merchant Confederation, Gathering Storm Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/governments/policy_merchant_confederation/) and [Wiki wartime eligibility](https://civilization.fandom.com/wiki/Merchant_Confederation_%28Civ6%29).
- [Collective Activism](https://civilization.fandom.com/wiki/Collective_Activism_%28Civ6%29) and [International Space Agency](https://civilization.fandom.com/wiki/International_Space_Agency_%28Civ6%29), including their GS 5% values.
- [Culture and city borders](https://civilization.fandom.com/wiki/Culture_%28Civ6%29) and [city-state/envoy relations](https://civilization.fandom.com/wiki/City-state_%28Civ6%29).

`tests/citystate_policy_income.rs` exercises stock-card checked selection, actual
settlement/progress/overflow/history, local borders, cityless and founder/Kupe
income, effect authority and eligibility, real/virtual/war envoy counts,
installment query/admission, bankruptcy, instant grants, saturation, purity,
rejection atomicity and snapshot replay. These are simulator regression tests,
not original-engine comparisons.
