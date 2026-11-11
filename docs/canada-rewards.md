# Canadian completion favor

This independent approximate simulator applies the installed
`Ability::Rule(FourFacesPeace)` at the completion payout boundary. Civilization
and leader names alone do not grant it. There is no stored eligibility flag or
reward cache; changing rules before resolution changes that resolution's payout.

The [Gathering Storm Civilopedia Canada entry](https://www.civilopedia.net/en-US/gathering-storm/civilizations/civilization_canada/)
specifies a 100% bonus to diplomatic favor for successful emergency or scored
competition completion. The existing competition/emergency reward amounts and
medal classification remain authoritative for this simulator. The bonus doubles
only their favor component, preserving victory points and other prizes.

The [public competition reward list](https://civilization.fandom.com/wiki/List_of_competitions_in_Civ6)
identifies Aid/Military Aid silver favor as 100 and bronze as 50. The supported
payout profile is:

| Completion outcome | Favor treatment with installed trait |
| --- | --- |
| Ordinary scored competition, any tier awarding favor | Double that tier's source favor, including Climate Accords bronze |
| Aid Request or Military Aid, gold/silver tier | 100 source favor becomes 200; gold's two victory points remain two |
| Aid Request or Military Aid, bronze tier | 50 source favor becomes 100 |
| Successful armed or religious emergency, positive contributor | 100 source favor becomes 200 |
| Failed member objective | No member completion reward |
| Successful defense by emergency target | 200 source favor becomes 400 |
| Zero score, no medal, or a prize with no favor component | No added favor |
| Ordinary income, tourism, trade, vote spending, refund, or other generic favor change | Existing behavior; no completion multiplier |

Gold includes silver under the existing medal profile. Winning first place is
not required for a favor-bearing bronze award. The [public competition article](https://civilization.fandom.com/wiki/Competition_(Civ6))
describes percentile prize tiers; this feature uses the simulator's existing
positive-score medal classification, rather than inventing favor for every
participant or changing the competition system.

Target defense is explicitly a profile choice supported by a
[March 2023 public gameplay report](https://www.reddit.com/r/civ/comments/120urnf/)
that reports 400 favor instead of the listed 200 for Canada defending an
emergency. An [older public Canada guide](https://steamcommunity.com/sharedfiles/filedetails/?id=1826638208)
says the target is excluded, so public descriptions conflict. We follow the
reported defense bonus and the broad Civilopedia completion wording rather than
silently excluding defenders. The Civilopedia does not enumerate every medal or
reward role. Applying the bonus to every existing successful completion favor
award is the simulator's stated interpretation, not an exact-version/native
parity claim. No original game code or proprietary inputs were consulted.

Completion rewards use saturating arithmetic and the existing generic favor
credit function. Active Nobel Peace competitions see the actual favor credited
after the player balance cap, exactly once. Completing competitions are marked
resolved before rewards, so they cannot score their own completion prize or pay
again. Existing unrelated scoring, dead-player eligibility, emergency pressure,
relic generation and percentile approximations are unchanged.

`tests/canada_rewards.rs` resolves real Congress payout paths from explicit
serializable in-progress states. It covers custom/removed abilities, gold,
silver, bronze, zero/non-awards, real Send Aid commands, armed/religious success
and failure, defense, caps, Nobel Peace scoring, ordinary favor/spending/refunds,
and serialization before and after completion. Its continuation test exercises
serde `Game` transport, not the validated/versioned Simulator snapshot importer.
