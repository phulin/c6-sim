# Isibongo military capture formations

This independent, approximate simulator implements a public-description profile of
Isibongo. It does not claim original-engine or full Civilization VI parity.

A successful military city capture upgrades the living capturing unit by one tier:
Single → Corps/Fleet, or Corps/Fleet → Army/Armada. A Single capturing after both
unlocks still becomes a Corps/Fleet; a later capture can advance it again. This
explicit one-step profile follows the public wiki's stated transitions rather
than interpreting the short Civilopedia description as a jump to the maximum tier.

The installed `Isibongo` ability enables the reward, regardless of the identity
name. The existing formation-civic profile determines eligibility:

| Formation | Default civic | With installed Amabutho |
| --- | --- | --- |
| Corps | Nationalism | Mercenaries |
| Army | Mobilization | Nationalism |
| Fleet | Nationalism | Nationalism |
| Armada | Mobilization | Mobilization |

Other installed formation modifiers use the existing shared civic function (for
example, Treasure Fleet's Mercantilism naval unlock). This custom-data composition
is the simulator's profile, not a claim about normally available leader pairings.

The reward updates existing unit formation and strongest-unit history. It retains
the capturing UnitId, health after combat, promotions, experience earned in combat,
and combat action budgets. It creates no extra unit and performs no extra RNG draw.
Already maximal formations, captures before the next civic, failed attacks, dead
attackers, nonmilitary units, and peaceful transfers receive no reward. The later
Keep/Raze/Liberate decision does not repeat the grant. Barbarian razing does not
use the ownership-transfer reward hook.

The actual capture command, formation observation, and snapshot continuation are
covered in `tests/zulu_capture.rs`. Combat, movement, population, occupation, and
capture disposition retain the simulator's existing approximate rules. Unsupported
unit classes or commands are not made playable by this reward.

Public sources consulted:

- [Zulu Civilopedia](https://www.civilopedia.net/en-US/rise-and-fall/civilizations/civilization_zulu/): capture formations require their civics.
- [Zulu public wiki](https://civilization.fandom.com/wiki/Zulu_%28Civ6%29): explicitly states normal → Corps/Fleet and Corps/Fleet → Army/Armada.
- [Zigzagzigal's public Zulu guide (GS)](https://steamcommunity.com/sharedfiles/filedetails/?id=1983949096): land capture-to-Corps at Mercenaries, Corps-to-Army at Nationalism, and ordinary naval civic timing.

No proprietary game code, reverse-engineering artifacts, native runner, or original
binary was used. Public documentation leaves some implementation details unspecified;
this document states the selected simulator profile rather than asserting native
ordering, callbacks, or special-unit behavior.
