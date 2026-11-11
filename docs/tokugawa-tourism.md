# Tokugawa's Bakuhan Tourism

This independent approximate simulator implements Bakuhan's international-route
Tourism penalty by cancelling the normal +25 percentage point Tourism bonus
against a rival reached by an actor-owned international trade route. Rivals
without such a route retain their existing Tourism pressure. This is a leader
trait effect: the installed `Ability::Rule(Trait::Bakuhan)` in the actual Ruleset
controls it, independently of civilization or leader name. Removing the installed
trait removes the penalty.

The public [Civilopedia ability description](https://www.civilopedia.net/en-US/rise-and-fall/civilizations/leader_tokugawa/)
places the penalty on international routes. The [Japanese strategy description](https://civilization.fandom.com/wiki/Japanese_(Civ6))
explains that it cancels the ordinary route bonus; the public
[Japan guide](https://steamcommunity.com/sharedfiles/filedetails/?id=2423465889)
independently describes loss of that bonus. This is not a blanket reduction of
all own-player Tourism and does not lower the source Tourism query. The
[official announcement](https://newsroom-asia.2k.com/news/civilization-vi-leader-pass-great-commanders-pack-now-available)
also describes an international-route penalty. Sources checked November 11, 2026.

Both normal recurring Tourism and Kenzo Tange's additional adjacency Tourism use
one shared route-modifier calculation. The penalty applies once per reached
rival, regardless of route count. Existing route merchant bonuses, Online
Communities, directional Open Borders, government differences, and religious
Tourism adjustments retain their existing stages. The source calculation already
includes Great Works/relics, wonders, parks, district bonuses and Flight adjacency,
holy cities, Conservation walls, improvements (including Flight and adjacency
conversion), buildings, renewable-power conversion and recurring competition
Tourism. Film Studio's city-specific duplication also reaches the shared rival
modifier. No separate Tourism ledger, source cache or RNG draw is added.

The existing route rule requires an actor-owned route whose destination currently
belongs to that rival. Incoming routes, domestic routes and routes to a different
rival do not trigger that actor's modifier. This change preserves that simulator
scope; it does not resolve the broader public-rule question of incoming routes.

Rock Band concert grants (including promotion and peace-policy grants) and Court
Festival/Magnificence project bursts accrue explicit target pressure directly.
They remain outside the recurring route/global-source pipeline. The generic
`accrue_tourism` ledger does not infer identity or rescale a supplied amount.
Public ability text does not settle every burst interaction; these exemptions
preserve the existing simulator's separate burst contract, without claiming
native equivalence.

All values remain in hundredths. Existing global source percentages are added
before integer division; rival percentages are added before their own division.
Kenzo's additional source retains its existing separate truncation. Public
sources do not specify fractional truncation or arbitrary custom-trait stacking,
so this order remains a documented simulator approximation. The penalty cancels
25 percentage points rather than multiplying output by 0.75. For example, 200
Tourism with an outgoing route becomes 200 for Bakuhan, or 250 without it; Open
Borders adds another 25 points in either case.

## Flight district Tourism

After the owner researches Flight, each known operational district in an owned
city whose center is at most six hexes from that player's current owned capital
adds +1 secular Tourism (100 hundredths). This includes the capital itself,
City Centers, specialty districts and non-specialty districts. The source belongs
to the district's city and passes through the same global, Film Studio and rival
modifiers as the other secular sources above. Nothing is stored: completion,
pillage/repair, city removal or transfer, capital changes, technology and installed
trait definitions are evaluated from current state on every query/settlement.

The primary Civilopedia and official announcement say every District; the wiki
leader page sometimes says specialty districts while its strategy text describes
districts generally. This profile follows the primary description and counts all
registered district classes. It follows the primary wording's city-center radius,
so a district outside six hexes counts if its parent city center is inside; a
district inside six does not count if its parent city center is outside. Public
community descriptions disagree on this city-versus-district plot boundary; this
is an explicit unresolved edge, not a claim to reproduce original-game internals.

Public descriptions do not explicitly settle unfinished/pillaged districts,
founder identity, missing/captured capital pointers or relocation. The simulator
profile requires completed, unpillaged districts whose kind exists in the actual
Ruleset. It uses current city ownership with no founder restriction, matching the
unqualified reference to owned cities. It uses the current capital, not the
historical original capital; a missing, removed or currently foreign-owned capital
supplies no radius. Captured owned cities can benefit and cities transferred away
stop contributing. Relocation recomputes all distances. These choices remain
explicit approximate edge behavior rather than native validation.

The domestic route yield bonuses, international yield penalty and capital-area
loyalty behavior are unchanged. The Tourism clauses now have recurring source and
per-rival consumers; neither this feature nor its synthetic tests establish
complete Japan support or original-game parity.
