# Diplomatic territory for upgrades and recovery

This standalone approximate simulator uses a shared pure territory query for
unit upgrades, observed upgrade options and ordinary turn recovery. It does not
claim native parity or complete Civilization VI mechanics.

The [Gathering Storm Civilopedia Territory entry](https://www.civilopedia.net/en-US/gathering-storm/concepts/diplo_15/)
classifies own land, allies' land and land of a city-state of which the player is
Suzerain as friendly. Neutral land is unowned; other foreign land is rival.
It associates friendly territory with upgrades and faster healing. This GS
profile supersedes the older manual's own-territory-only upgrade wording.
Declared Friendship and Open Borders alone do not confer friendliness.

`territory::from_game` derives Home/Friendly/Neutral/Rival/Hostile directly from
current ownership, an alive unexpired alliance, actual unique city-state envoy
leadership (at least three effective envoys), and war. Existing effective-envoy
rules include established Amani and her applicable promotions. A tie or loss
removes suzerainty immediately. War overrides conflicting foreign alliance or
suzerainty facts; own land remains Home. Shared city-state *abilities* from a
military alliance are not direct suzerainty and do not confer friendly territory.
No additional persistent territory state or RNG is introduced.

`territory::from_observation` uses current public peer facts and only the actor's
own diplomatic view, including alliance expiration and known suzerainty. It
needs no foreign private player, unit, governor or envoy state. Missing diplomacy
domains grant no foreign upgrade capability. Upgrade sites must be currently
visible, and execution prepares a fresh plan from authoritative current facts;
a previously offered choice is rejected atomically when eligibility changes.

The [public Combat reference](https://civilization.fandom.com/wiki/Combat_%28Civ6%29)
gives the ordinary healing profile adopted here: 20 HP on friendly City Centers
or completed districts, 15 on other friendly sites, 10 on unowned sites, and 5 on
rival or hostile sites. This includes ordinary noncombat districts; unfinished
placed districts do not count as urban sites. Pillaged completed districts keep
the ordinary urban rate in this profile. District condition exceptions and
separate aircraft base healing rates are not newly modeled by this change.
The older blanket 20 HP on any own tile and 10 HP on peaceful foreign tiles are
removed. Existing rest/activity, strategic upkeep, healing bonuses and special
full-heal rules still apply.

Ordinary naval recovery now accepts friendly allied/suzerain territory. Explicit
neutral-sea capabilities remain independent. This does not expand ownership-only
policies (including CannotHealOutsideTerritory), domestic traits, or Cothon's
home-city naval full healing; these keep their existing ownership checks. It
does not change movement permissions, construction permissions or airbase access.
