# Sultan Saladin: The Victorious

This independent approximate simulator now applies Sultan Saladin's personal
flanking multiplier to the ordinary military attack path. The same path already
applies his support multiplier to military defense, and theological combat already
applies his multiplier to religious flanking and support. This is public-description
coverage within the existing combat model, not original-game parity.

Military Tradition remains required for military flanking/support. Each eligible
additional adjacent unit owned by the combatant contributes +2 normally, or +4
for Sultan Saladin. Contributors use the existing eligibility rules: living,
unembarked melee-only combat units in the same land/sea domain, with the existing
river, bridge and naval-edge restrictions. Foreign units do not contribute. Ordinary
flanking applies to melee attacks; ranged attacks do not gain it. Support applies
to defending units through the existing defense context. Religious adjacency uses
its existing separate theological combat eligibility and needs no Military
Tradition. The ability belongs to the leader identity, not Arabia alone.

## Stacking profile

Public descriptions establish individual modifiers but do not settle their combined
arithmetic. This simulator deliberately preserves its existing multiplicative
stacking convention:

- Military flanking is `2 × contributors × promotion multiplier × leader multiplier
  × (100 + applicable empire flanking percent) / 100`, using integer arithmetic.
- Double Envelopment or Shadow Strike supplies one promotion multiplier of 2;
  Sultan Saladin supplies a separate multiplier of 2.
- Georgy Zhukov's land or Horatio Nelson's naval retirement effect adds 50 to its
  applicable empire flanking percentage. Thus one contributor with the leader,
  a double-flanking promotion and the land retirement effect yields +12. One naval
  contributor with Sultan Saladin and Nelson yields +6.
- Support retains its existing promotion and unique-unit multipliers: one
  contributor with Square and Sultan Saladin yields +8. Existing Hypaspist support
  percentage handling is unchanged.
- Theological adjacency is `2 × contributors × leader multiplier`, on either side
  of combat. Military promotions and military empire flanking percentages do not
  enter that path.

These combined numbers describe this simulator's profile, not a verified claim
about Civilization VI's stacking. Damage, class coverage and adjacency remain the
existing approximate model. No new combat path, cache, serialized field or RNG
draw is introduced; base unit-stat queries remain context-free.

## Public references

Consulted 2026-11-11; no original code or reverse engineering material was used.

- [Saladin (Sultan), Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_saladin_alt/): +100% flanking and support for combat and religious units.
- [Double Envelopment, Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/unitpromotions/promotion_double_envelopment/): double flanking.
- [Shadow Strike, Civilization Wiki](https://civilization.fandom.com/wiki/Shadow_Strike_%28Civ6%29): double flanking.
- [Square, Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/unitpromotions/promotion_square/): double support.
- [Georgy Zhukov, Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/greatpeople/great_person_individual_georgy_zhukov/): land retirement flanking percentage.
- [September 2019 patch notes, Civilization Support](https://support.civilization.com/hc/en-us/articles/39409989034643-Patch-Notes-September-2019-Update): Horatio Nelson naval retirement flanking percentage.

## Verification

`tests/sultan_saladin_combat.rs` compares actual command damage and retaliation
against independently calculated strength substitutions while holding RNG inputs
constant. It covers land/naval flanking, promotions and domain-specific empire
percentages, military support/Square, theological flanking/support, civic and
contributor exclusions, leader identity, irrelevant private enemy state, ranged
attacks and snapshot replay. It does not establish native parity or complete
combat-system coverage.
