# Mvemba's district Apostles

This independent, approximate simulator now grants Mvemba a Nzinga one Apostle when a newly completed Mbanza or Theater Square (including replacements of those districts) belongs to a city with a majority religion. The grant belongs to the leader's Religious Convert ability, not to Kongo under Nzinga Mbande. The completing city's religion is sampled on completion, not on placement; an empire majority cannot fill in a missing local majority. A city converted after finishing its district receives no retroactive Apostle.

Production, resumed construction and governor district purchases share the existing district completion boundary. Repairing, transferring or attempting to reconstruct an already complete district does not grant another Apostle. Completion callbacks are event handlers whose callers own exactly-once delivery; they are not arbitrary replay APIs.

A gift uses the existing religious-unit deployment and free-unit creation path. It costs no Faith, increments no purchase counter, receives normal source-city and empire charge bonuses and automatic Martyr where applicable, and exposes normal persistent Apostle promotion choices for an external policy. It does not run unit production/purchase training or Great Person expenditure effects. Promotion offers use the gameplay RNG once when the Apostle actually deploys; blocked grants consume no promotion RNG.

When the city center and adjacent deployment sites are blocked, the existing religious reward queue retains the original owner, source city and completion-time religion. Queue entries are serializable and visible only to their owner in religion observations. The source-neutral `pending_unit_grants` queue holds both wonder and district gifts. Lost cities follow the existing gift relocation rule: try the owner's capital, then another owned city, or remain pending if no city exists. The captured faith remains fixed, while city bonuses and promotion offers use the eventual deployment context. These blocked-placement and relocation policies are simulator choices; public ability descriptions do not specify them.

The work adds this missing grant only. Existing religion restrictions and empire-majority belief consumers remain separate implementations; it does not establish full Religious Convert, religion, leader or native-game equivalence. This project uses public descriptions and independent code, with no original-engine comparison.

Public sources consulted:

- [Civilopedia: Mvemba a Nzinga](https://www.civilopedia.net/en-US/standard-rules/leaders/leader_mvemba/) describes an Apostle on finishing Mbanza or Theater Square, of that city's majority religion.
- [Civilization Wiki: Mvemba a Nzinga](https://civilization.fandom.com/wiki/Mvemba_a_Nzinga_%28Civ6%29) describes the same local-majority district reward.

The public descriptions establish the named districts, leader ownership and local majority condition. No-majority and completion-time behavior follow that condition; blocked deployment is explicitly the simulator's existing gift policy. Search-result extracts were available; direct retrieval of these pages returned HTTP 403/restricted access during this task.
