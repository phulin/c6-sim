# Approximate Gathering Storm World Congress

This standalone simulator implements an explicit-policy Congress baseline, not native Civ VI parity or the entire expansion. Every living major receives a persisted ballot; an unanswered ballot blocks that actor's EndTurn until Vote or Abstain. No native AI chooses for a major. Previewing legal choices consumes no RNG. BallotOptions exposes the complete structured choice space (two sides, listed targets, every integer vote count through max_votes). The flat legal command list samples counts 1, 2, 3 and the maximum to avoid a currency-dependent Cartesian explosion; intermediate counts remain valid commands.

Regular sessions open every 30 rounds after any living major reaches Medieval; the simulator draws two different eligible resolutions uniformly from its supported roster with gameplay RNG. Modern adds the diplomatic victory ballot. Era gating, selection weights, simultaneous-session timing and final fallback ties are approximations. Sessions wait for external answers instead of silently expiring them. Effects last 30 rounds. Snapshots retain ballots, favor commitment, invitations, timers, scores and history.

The first vote is free; n votes cost 5n(n-1) favor. Outcome totals are tallied before targets within the winning outcome. Ties favor the ballot committing the greatest fraction of its available favor; otherwise lower player ID wins. A losing outcome refunds all favor; the winning outcome with a different target refunds half. Matching both grants one victory point. The Modern resolution adds/removes two points from its target; the existing diplomatic victory threshold is 20. These follow the [public Congress reference](https://civilization.fandom.com/wiki/World_Congress_%28Civ6%29) and [Civilopedia victory description](https://www.civilopedia.net/en-US/gathering-storm/concepts/diplomatic_victory/). Remaining tied fractions use simulator ID ordering, not a claim about the game.

Supported resolution effects are typed and affect actual engine queries:

| Resolution | A | B |
| --- | --- | --- |
| Military Advisory | selected promotion class +5 strength | -5 strength |
| Urban Development | selected district's buildings +100% production | block their production |
| Mercenary Companies | military unit selected currency cost +100% | cost -50% |
| Patronage | selected great person class points +100% | no generated points |
| Trade Policy | routes to target +4 gold; target +1 capacity | cancel/block target international routes |
| Luxury Policy | duplicate copies supply amenities | resource supplies none |
| Public Works | selected project +100% production | -50% production |
| Policy Treaty | equipped selected policy +1 favor per turn | cannot assign selected policy |

Military currency support includes production, gold and faith, excludes civilian/religious/support units, and converts production cost scaling to production speed. Its stacking with other production modifiers is an explicit approximation. The compact luxury distribution retains the engine's first-four-cities model. Great person patronage purchases remain possible when generation is blocked. World Religion, Heritage Organization, other omitted resolutions, most scored competitions and related cross-system effects are unsupported and never selected. The [official Congress description](https://www.civilopedia.net/en-US/gathering-storm/concepts/world_congress/) documents the Standard-speed cadence and favor-fraction tiebreak.

Disaster and major-city-capture hooks record ten-round opportunities. The affected player must explicitly propose for 30 favor; contacted eligible majors must explicitly approve/join or decline. Approval requires a strict majority of invitees who answered, and ties reject. This combined approval/enrollment is a bounded approximation of special-session favor voting. Aid transfers a positive fixed-point gold amount to the victim and scores that amount, conserving gold; the highest positive contributor earns two victory points after 30 rounds. Other positive ranks receive the modeled favor rewards. Send Aid production projects, detailed disaster thresholds, tied medal rewards and exact eligibility are unsupported. The [Gathering Storm public overview](https://www.well-of-souls.com/civ/civ6_gatheringstorm.html) describes gold/project aid scoring; its release-preview numerical victory values predate the later 20-point rules and are not used as the current threshold.

Military emergency joiners explicitly authorize war against the captor. Return of the captured city to its victim completes the emergency, awarding 100 favor to joiners; otherwise the captor receives 100 at the 30-round deadline. These rewards and simplified eligibility/war transitions are simulator approximations. There is no automatic liberation choice or forced peace; detailed emergency diplomacy modifiers and combat contribution scoring are unsupported.
