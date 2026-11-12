# Stock policy catalog scope

The stock rules are an independently authored, approximate Gathering Storm-oriented
profile. As documented in [coverage](coverage.md), CLI aliases `gs` and `standard`
select that same profile; neither selects a separate base-game policy ruleset.

The public [Meritocracy policy article](https://civilization.fandom.com/wiki/Meritocracy_%28Civ6%29)
explicitly identifies the base-game card as removed in both Rise and Fall and
Gathering Storm. Consulted 2026-11-12 using the indexed article text because the
direct page fetch was restricted; no revision date was exposed. This is community
public gameplay prose, not official executable-version evidence.

The stock catalog retains the `meritocracy` key and display/unlock metadata for
inspection and custom-rule compatibility. Its installed `unsupported_reason`
explicitly rejects stock selection because it is absent from the GS-oriented
profile. Its effects are empty: the former flat +2 culture per city was incorrect,
and this correction does not implement the base-game district-scaling effect.
This is a catalog correction, not completion of the ordinary policy subsystem.

The existing generic policy eligibility and loadout paths expose the reason to
external policies and reject a `SetPolicies` command containing it atomically.
A retained unavailable card remains visible pending external repair and produces
no fresh effects. Custom `Ruleset` authors can replace its eligibility declaration
and effects through the same public data model; runtime consumers contain no
Meritocracy-specific exception. There is no new game state, schema, RNG draw,
profile/version framework or policy-evaluation scan.
