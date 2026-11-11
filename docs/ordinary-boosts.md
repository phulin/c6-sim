# Ordinary boost consumers

This independent simulator implements approximate public Gathering Storm rules;
these tests are not original-engine comparisons.

The ordinary catalog consumes three existing gameplay domains through the shared
research eligibility and grant pipeline:

- Chemistry consumes the typed `AllianceLevelTwo` achievement. Any alliance type
  qualifies: the public boost is a level-two Alliance, not specifically a Research
  Alliance. Both consenting partners earn the achievement when an active alliance
  advances from level one; an unaccepted offer, level-one alliance, expiry, or an
  unrelated third player does not. The achievement survives later loss/expiry.
- Nationalism consumes `WarDeclaredWithCasusBelli`. The declaring aggressor earns
  it once per new qualifying war. Holy War, Liberation, Reconquest, Protectorate,
  Colonial, Territorial Expansion, Golden Age, Retribution and Ideological war
  qualify; Formal and Surprise do not. Eligibility uses the chosen declaration,
  not adjusted grievance penalties (including Cyrus), and defensive alliance
  participation does not count as a chosen declaration. The ordinary boost itself
  is awarded at most once per civic and player.
- The simulator's `digital_democracy` civic key consumes current owned `rock_band`
  units. This key represents the public Distributed Sovereignty civic that unlocks
  Digital Democracy. An actual validated purchase creates the unit, spends Faith
  and draws promotion offers before the ordinary boost is evaluated. Registry
  entries and purchase counters alone do not satisfy ownership. A lost, disbanded
  or retired band no longer satisfies an unconsumed condition; already granted
  credit remains permanent.

Off-selection credit, price and era scaling, completion events, civilization
modifiers and exactly-once grants use the existing research implementation. No new
ledger, RNG stream, policy choice or eligibility flag is introduced. Catalog
membership still comes from the supplied ruleset: omitted entries cannot receive
boosts, and unknown custom entries retain their explicit unavailable condition.
Professional Sports and future research layout conditions are separate catalog
entries and are unchanged here.

Public rule references:

- [Chemistry](https://civilization.fandom.com/wiki/Chemistry_%28Civ6%29)
- [Nationalism](https://www.civilopedia.net/en-US/gathering-storm/civics/civic_nationalism/)
- [Casus Belli](https://civilization.fandom.com/wiki/Casus_Belli_%28Civ6%29)
- [Distributed Sovereignty](https://civilization.fandom.com/wiki/Distributed_Sovereignty_%28Civ6%29)

The Nationalism description does not enumerate its Formal War exception; this
simulator preserves its existing specialized-Casus interpretation. These public
sources establish player-facing rules, not byte-exact native behavior, full-game
coverage, or native parity for diplomacy and Rock Band mechanics.
