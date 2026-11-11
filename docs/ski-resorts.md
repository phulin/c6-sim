# Ski Resorts

This independent approximate simulator supports a standard Builder constructing
`ski_resort` with `Command::ImproveTile { builder, plot, improvement }`. The
explicit target can be the Builder's tile or an adjacent owned Mountain,
including construction while the Builder stands in a city. Professional Sports,
a positive movement budget and one Builder charge are required. Successful work
spends all remaining movement and one charge; the last charge removes the Builder.
Natural wonders, occupied improvement slots, non-Mountains and adjacent Ski
Resorts (including pillaged ones) prevent construction. An adjacent target must
be visible. For reachable visible targets, the observation supplies a bounded current
constructibility permission. Hidden adjacent resorts can block construction
without exposing their identity; stale map memory remains separate from that
permission.

The standard definition supplies one Amenity to its owning city and 400 Tourism
hundredths through the ordinary improvement Tourism consumer. Its permission
fields prohibit working, pillaging and removal. Inca may build while standing on
a Mountain, but cannot work a Ski Resort. City assignment, yield allocation and
rules-aware action queries respect the improvement's `workable` permission.
Custom definitions can change these permissions; rules-aware workability uses
the supplied definition. The legacy query without rules conservatively excludes
Ski Resorts and Nazca Lines. Mountain Tunnels require an empty improvement slot,
so they cannot replace a Ski Resort.

This is a public-rules profile, without native parity claims. Terrain has one
coarse `Mountain` variant, rather than five base-terrain mountain variants.
Tourism follows the public Civilopedia's fixed four, rather than the Fandom
page's Appeal-based description. Existing ownership/territory and Tourism
radius behavior remains the simulator's approximation; this feature does not
claim complete Civilization VI culture, city-state construction or terrain rules.

Public sources consulted:

- [Gathering Storm Civilopedia: Ski Resort](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_ski_resort/): Builder, Professional Sports, Mountain, four Tourism, one Amenity, adjacency and permanence restrictions.
- [Civilization Wiki: Ski Resort](https://civilization.fandom.com/wiki/Ski_Resort_%28Civ6%29): Inca work prohibition and the differing Appeal/radius description.

No modded improvement rules or original game code were used.
