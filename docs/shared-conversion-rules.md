# Shared religious conversions

This is an independent, approximate Gathering Storm-inspired profile based on public rules. It does not use the original engine or claim native parity. These consequences apply to existing conversion sources across civilizations.

The player owning an action, the religion carried by a unit, the religion's founder, the city's majority and an empire's majority are separate identities. Purchased religious units retain their purchase city's faith. Spreading another civilization's faith never transfers its founder beliefs or founded-faith dedication to the unit owner.

| Consequence | Recipient and history |
|---|---|
| Fez | Actual qualifying converter. Once per actor and city across faiths. The Standard reward of 20 Science per point of city population scales with [Game Speed](game-speed.md). |
| Religious Unity | Religion founder, on first adoption by a city-state; existing religion/city history. |
| Convert Religion quest | Quest player whose founded faith becomes the city-state's majority, including passive adoption or another player's action. |
| Exodus normal/dark dedication | Religion founder, on first city conversion to that founded faith; existing religion/city history. Existing Georgia dedication rules also apply. |
| Enemy city adopts our religion | Actual converter spreading their founded faith while at war with the city's owner; +3 on every genuine transition. Capture uses ownership/war facts recorded before acquisition. |
| Rival holy city converted | Actual converter spreading their founded faith into a rival holy city; +4 once per converter/city. It stacks with the separate wartime moment. |
| Stop Converting promise and religious emergency | Successful explicit Spread action only; actual actor is offender/aggressor, never substituted with faith founder. |

An unchanged-majority action emits no conversion and consumes no first-conversion history. First-faith founder rewards remain independent of converter eligibility. Ordinary pressure, followers, fractional carries and deterministic round source ordering retain the simulator's existing approximate formulas.

Fez qualifies explicit Spread, Remove Heresy, theological combat, attributed pressure/forced abilities and military capture conversion. In theological combat, conversion belongs to the winning unit's owner, including defender victories. Existing sources include Disciples, Taxis, Papal Primacy, Vatican City, Religious Rock and culture-bomb conversion. Anonymous pressure, ordinary passive city/trade pressure, population/founding effects and military condemnation do not reward Fez. Passive pressure creates no invented actor or actor history. Religious removal is an attributed action even if the surviving majority belongs to a third faith; that faith keeps its founder rewards. This broad active-source interpretation is a simulator choice: public summaries sometimes restrict Fez to religious units, while the public wiki explicitly describes several military and forced-conversion sources.

The canonical `fez_converted` set records the first qualifying actor/city conversion even without Fez suzerainty. Gaining, losing or regaining suzerainty cannot make a later conversion the actor's first. Anarchy suppresses generated Science through the ordinary research credit path but does not erase conversion history or restore a missed reward. Passive adoption does not consume any actor's first-conversion history. Public descriptions establish “first conversion,” but do not fully specify history before suzerainty or attribution after passive adoption; these are explicit profile decisions. This set was previously reward history and now records all qualifying actor conversions, so old snapshots are incompatible.

Holy and wartime moment identities are independent. Stacking follows the separate Civilopedia entries and a public example describing both on a Conquistador capture; this is an inference, not verified original-game behavior. Holy recurrence remains first-only in this profile. Passive/anonymous conversions earn first-faith founder rewards and can satisfy founded-faith quests, but do not award these actor-attributed base moments. Military condemnation is not a qualifying Fez source and does not generate Spread promises or emergencies.

Taj Mahal keeps component-wise eligibility: each separately awarded score component of at least two receives +1, including the existing Exodus component. Thus first wartime conversion with Exodus is 3+2 (7 with Taj); first rival holy-city conversion during war with Exodus is 4+3+2 (12 with Taj). Repeat wartime conversion is 3 (4 with Taj); unchanged majority is zero. Public accounts conflict about dedication-derived Taj eligibility. This implementation preserves the existing component profile rather than silently treating merged and separate awards as equivalent. The legacy general `HistoricMoment::ReligionConversion` API remains separate from the authoritative conversion kernel; game actions use the kernel's base-only helper after the first-faith hook.

Religious emergencies retain a deliberate source restriction. The official Rise and Fall manual explicitly requires a Religious Spread action. Gathering Storm's broader summary does not establish that all passive/forced sources qualify, so this profile excludes them. A successful foreign-faith unit Spread can identify the actual aggressor without granting that player founded-faith era rewards. This does not broaden the existing emergency membership rules or grievance amounts.

`ReligionConverted` stores an optional actual actor and a concrete source; passive events have no actor. Queued events survive snapshots without guessing an old event's cause. The integration uses snapshot schema 29 and mechanics revision 38; older snapshots reject explicitly.

Public sources (consulted 2026-11-11):

- [Religious units adopt their purchase city's faith](https://civ6pedia.x0.com/RaF/?l=en_US&p=FAITH_6).
- [Founding and founder/follower belief ownership](https://www.civilopedia.net/en-US/rise-and-fall/concepts/faith_5/).
- [Official Rise and Fall manual](https://cdn.cloudflare.steamstatic.com/steam/apps/645402/manuals/CIV_VI_EXP_ONLINE_MANUAL_ENG.PDF?t=1680229436), Exodus p5 and emergency p22.
- [Official Gathering Storm manual](https://cdn.2kgames.com/manuals/civilization-vi/gathering_storm/2KGMKT_CIV6_Gathering_Storm_PC_Online_Manual_V7_US.pdf).
- [Fez and active ability examples](https://civilization.fandom.com/wiki/Fez_(Civ6)); [public religious-unit-only interpretation](https://forums.civfanatics.com/threads/improving-the-bad-city-states.660878/).
- [Religious Unity description and public test](https://forums.civfanatics.com/threads/religious-unity-founder-belief-tested.649291/).
- [Enemy city conversion moment](https://www.civilopedia.net/en-US/rise-and-fall/moments/moment_city_changed_religion_enemy_city_during_war/) and [rival holy city moment](https://www.civilopedia.net/en-US/gathering-storm/moments/moment_city_changed_religion_other_holy_city/).
- [Repeat wartime conversion guide](https://steamcommunity.com/sharedfiles/filedetails/?id=2095198631), [Byzantium conversion moments](https://civilization.fandom.com/wiki/Byzantine_(Civ6)), and [public stacking example](https://www.reddit.com/r/civ/comments/pymlcz/max_era_score_for_one_action/).
- [Taj threshold text](https://www.civilopedia.net/fr/gathering-storm/wonders/building_taj_mahal/), [wiki strategy recommending dedication synergy](https://civilization.fandom.com/wiki/Taj_Mahal_(Civ6)), and [contrary historical player account](https://forums.civfanatics.com/threads/era-score-the-taj-mahal.629113/).
