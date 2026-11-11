# Neutral engineer infrastructure

This simulator is an approximate Civilization VI-inspired profile, not native parity.

Military Engineers can construct Forts and Airstrips on owned or neutral land.
They consume one charge and all movement; the last charge removes the engineer.
Ordinary construction never claims the tile; civilization culture-bomb effects remain separate. Foreign land remains forbidden, including
allied/open-border land. Forts require Siege Tactics and featureless passable
land; Airstrips require Flight and featureless flat passable land. Missile
Silos retain their owned-land requirement. Existing Fort combat rules grant
+4 defense and automatically grant the full two-turn fortification bonus.

Airstrips have three slots shared across all civilizations. Their stable identity
is the plot ID; ownership is optional and distinct from access. Neutral strips
are shared infrastructure; no hidden builder ownership is created. Owned strips
remain owner-only. Hostile military surface occupants (including Scouts) or
hostile based aircraft block access to a neutral strip. Civilians, spies,
religious and support units do not reserve it. Alliances and open borders do not
grant access to owned bases. Legal-command and observation queries include
neutral rebase destinations. Full observations carry a bounded current UI
permission for each ready aircraft and actor-known base: access, range and a free
slot must currently exist. Rebase offers use that grant and are admitted from the
same frame. Unknown bases are never disclosed; remembered tile data is unchanged.
The permission can differ when a concealed occupant, foreign aircraft filling the
last slot, or demolition makes a remembered base unavailable. This deliberately
publishes eligibility without exposing hidden occupant identities. Basic views
without the permission domain do not advertise Rebase orders.

Rebasing, patrol, strikes, serialized basing, capacity checks and aircraft creation
use the same access rules. Pillage, removal, hostile occupation and territorial
claim changes evacuate aircraft in stable ID order to the nearest accessible
slot within rebase range, breaking ties by base ID; aircraft without a slot are
lost. Claiming a strip by its aircraft owner preserves their base identity.
Neutral Forts/Airstrips can be directly pillaged, repaired or removed through the
existing worker commands. Other neutral improvements retain existing rules.

Engineering assistance recognizes unique district replacements, including Rome's
Bath as an Aqueduct: one charge supplies one fifth of the selected city's actual
production cost, updates canonical production investment, and completes the
construction when funded.

Public sources establish neutral construction, Flight, flat terrain and three
slots. They do not establish neutral multi-civilization access, wartime sharing,
or the exact ownership-change evacuation rule. Shared access, hostile occupation
blocking and deterministic evacuation above are explicit simulator profile
choices, not claims about undocumented game behavior. Existing pillage rewards,
repair costs and other engineer approximations remain unchanged.

Sources: [Gathering Storm Territory](https://www.civilopedia.net/en-US/gathering-storm/concepts/diplo_15/),
[Airstrip](https://civilization.fandom.com/wiki/Airstrip_%28Civ6%29),
[Fort](https://civilization.fandom.com/wiki/Fort_%28Civ6%29),
[Military Engineer](https://civilization.fandom.com/wiki/Military_Engineer_%28Civ6%29),
[Air combat](https://civilization.fandom.com/wiki/Air_combat_%28Civ6%29).
