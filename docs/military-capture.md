# Military city-capture aftermath

This is the independent approximate simulator's deterministic profile, not exact Civilization VI behavior or native parity. Existing conquest traits, population loss, occupation, conversion ordering and external Keep/Raze/Liberate decisions remain in their existing domains.

The lethal military attack records the City site's incoming attack round. Before common transfer/content normalization, an immutable plan snapshots each existing site's old capacity and the old parent capacity for a newly acquired defensive role. Common transfer runs once. Before conquest callbacks, congress, CityCaptured and research publication, military aftermath applies to every final surviving defensive site:

| Captor | Previous owner | Physical wall inventory | Final outer HP |
| --- | --- | --- | --- |
| Without Steel | Either | Remove all installed wall-family levels, including pillaged ones | 0; discard destroyed perimeter injury/fraction |
| With Steel | Without Steel | Retain surviving normalized inventory and its existing status | `max(400 - old_capacity, 0)` |
| With Steel | With Steel | Retain surviving normalized inventory and its existing status | 0 |

Pre-Steel ordinary tiers none/Ancient/Medieval/Renaissance and Tsikhe capacities 0/100/200/300/400 therefore yield 400/300/200/100/0 HP for a Steel captor. This capacity-delta extrapolation is a simulator choice; public prose supports the modern distinction and approximate Renaissance quarter-bar example without fixing all these values. Both positive bypass HP and already depleted HP are intentionally destroyed before applying the same residual rule. A role acquired during normalization (for example Industrial Zone to Oppidum) uses the old parent capacity as its capture residual basis; it never escapes whole-city aftermath through late component creation.

Surviving ordinary non-wall City Center buildings remain installed and become pillaged. Palace relocation/removal remains its existing separate lifecycle domain; Government Plaza removal remains common normalization. Retained historical wall buildings are not arbitrarily marked pillaged because of combat HP damage. Great Works retain physical identities/slots under their existing lifecycle. Specialty districts, their buildings and improvements retain prior economic damage; capture does not indiscriminately pillage Encampments or power plants. Defensive-district inner HP is preserved by City capture.

Losing-owner military occupants on the union of pre-transfer defensive-site plots and final defensive-site plots resolve once through existing defeat callbacks before CityCaptured publication. This explicitly includes roles removed during normalization and newly acquired roles, without treating every generic district as a protected site. Civilian entry uses existing explicit capture/escape decisions. The deterministic wall/building aftermath itself adds no plunder, movement cost, healing, action, ordinary Pillaged event or RNG. Existing combat draws and civilization callback RNG retain their order. No claim follows about original-game RNG.

Peaceful trade, loyalty/great-person transfer and liberation use common transfer only, preserving absolute injury, incoming history, fractional repair work and existing economic damage. Liberation after conquest does not repeat military aftermath. A new owner's Steel derives capacity without silently healing injury. Common conversion preserves a surviving defensive role; a newly acquired role initializes using the [fortification profile](fortifications.md).

Recovery is real joint city production through Repair Outer Defenses after the latest site's three-round wait. A pre-Steel captor with removed walls must rebuild physical inventory; a Steel captor can repair even without any historical walls. Upgrades, rebuilding, operational center yields/housing/tourism and building repair use existing installed/operational inventory semantics. No random building deletion is implemented: the available [City combat prose](https://civilization.fandom.com/wiki/City_combat_%28Civ6%29) does not substantiate a destruction probability, eligible set or RNG contract.
