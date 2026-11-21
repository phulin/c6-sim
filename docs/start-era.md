# Start Era

Select a later opening with `GameConfig.start_era` or `--start-era`, for example
`c6-sim --start-era industrial --game-speed quick`. The default is Ancient. The
available values are `ancient`, `classical`, `medieval`, `renaissance`,
`industrial`, `modern`, `atomic`, and `information`. Future can occur during
play. The CLI rejects Future as a start and rejects `--start-era` with `--load`.
[Civilization VI manual](https://downloads.2kgames.com/civilization/vi/manuals/eu/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf)
[Public Start Era list](https://civilization.fandom.com/wiki/Starting_a_new_game_(Civ6))

| Start Era | Standard turn | Settlers | Opening Gold | Opening Faith | Unassigned Envoys | Diplomatic Victory points |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Ancient | 1 | 1 | 10 | 0 | 0 | 0 |
| Classical | 76 | 1 | 110 | 10 | 1 | 0 |
| Medieval | 136 | 2 | 210 | 20 | 3 | 0 |
| Renaissance | 196 | 2 | 250 | 20 | 5 | 0 |
| Industrial | 256 | 2 | 360 | 400 | 5 | 4 |
| Modern | 316 | 3 | 485 | 800 | 13 | 6 |
| Atomic | 366 | 3 | 550 | 1,600 | 16 | 10 |
| Information | 416 | 4 | 710 | 2,400 | 19 | 14 |

The Standard opening turns and city statistics follow the public Era table. For
Industrial and Modern starting Gold and the two Modern founding Traders, the
simulator uses the individual Era pages where the figures differ. At other Game
Speeds the simulator scales the Standard turn offset from turn one and rounds
down. The By Game Speed end turn stays on the usual schedule. Custom limits use
the displayed turn number and must be after the opening turn for later starts.
[Era reference](https://civilization.fandom.com/wiki/Era_(Civ6))
[Industrial Era](https://civilization.fandom.com/wiki/Industrial_Era_(Civ6))
[Modern Era](https://civilization.fandom.com/wiki/Modern_Era_(Civ6))

Major civilizations start in the selected era with prior-era technologies and
civics already known. Their opening Eurekas and Inspirations credit the existing
item-specific research tracks at the selected Game Speed. Babylon receives its
technology discoveries directly. Setup grants skip normal completion rewards
and history, including Era Score, one-time yields, and City-State quest progress.
Initial political configuration is available once Code of Laws is already known.
Each policy chooses its government's adoption and policy cards during play.
The world begins in the selected era with a fresh era timer and a Normal Age.

Later starts deploy era-specific military and civilian units near the start.
Major cities gain era-specific population, Housing, Amenities, territory, and
City Center buildings when founded. The capital usually receives larger
bonuses. Builders, military units, and Traders from the opening roster are
awarded when the original owner founds a city with the appropriate starting
Settler. Blocked deployment uses the normal pending-unit-grant system. New
districts can receive their era-profile buildings as they are completed, using
an installed civilization replacement where applicable. The Information Era
district inventory uses the comparative Era table.
[Era reference](https://civilization.fandom.com/wiki/Era_(Civ6))

Wonder availability uses the latest era of each wonder's unlocks as its era and
excludes wonders two or more eras older than the Start Era. Plot purchase
progress for major civilizations starts with the research of the selected era.
Great Person races use the selected World Era through the regular race pool.
Barbarian outposts use their usual units and technology-based upgrades.

The opening budgets and turn scaling are simulator approximations. The public
Medieval profile grants four Governor Titles. Later openings use the same count
as an approximation. [Medieval Era](https://civilization.fandom.com/wiki/Medieval_Era_(Civ6))

From a Modern, Atomic, or Information start, new district sites cost 1 Production.
Reyna's Contractor and Moksha's Divine Architect allow free
district purchases in their established cities, using Gold and Faith respectively.
This simulator uses a fixed 1 Production across Game Speeds because the public
Start Era descriptions leave speed scaling unspecified. The selected Start Era
determines the price rule throughout the match.
[District prices](district-pricing.md)
[Era reference](https://civilization.fandom.com/wiki/Era_(Civ6))
[Modern Era](https://civilization.fandom.com/wiki/Modern_Era_(Civ6))
[Atomic Era](https://civilization.fandom.com/wiki/Atomic_Era_(Civ6))

City-State starting cities and garrisons use the ordinary
setup profile. Civilization-specific exceptions include Trajan's Column, which
continues to grant a Monument. Māori use the land start if their roster cannot
be deployed at the available ocean start. The simulation begins with a fresh
map and fresh geopolitical, religious, and climate state.
