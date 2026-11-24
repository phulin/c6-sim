# Documentation

## Run or integrate a match

- [Getting started](getting-started.md) covers the command line, seeds, maps, roster selection, difficulty and save files.
- [Library API](api-contract.md) covers game creation, policy input, command execution, units of measure and snapshot compatibility.

## Gameplay

The stock rules cover ordinary Gathering Storm-style matches through the Future Era. Map generation fidelity work focuses on Duel Pangaea and Standard-size Continents. Other profiles and sizes are available for custom scenarios. Use the guides below for details where the simulator's formulas, timing or support differ. The optional Monopolies and Corporations mode has an executable subset. Official scenarios, other optional modes, multiplayer networking, mods, and importing official maps or Civilization VI save files are outside the supported scope.

| Guide | Topics |
| --- | --- |
| [World and eras](environment.md) | Map generation, fog of war, exploration, barbarians, natural disasters, climate, Power and Dedications |
| [Cities and construction](city-economy.md) | Founding, citizens, Amenities, Loyalty's city inputs, production, districts, wonders, workers and resources |
| [Research and government](research.md) | Technology and Civics Tree, Eurekas, Inspirations, Future Era, policy cards and Government Plaza |
| [Units and combat](tactics.md) | Movement and orders, upgrades, formations, sieges, capture, air operations and nuclear weapons |
| [Diplomacy and trade](diplomacy.md) | Treaties, Trade Routes, city-states, governors, Loyalty, Espionage and World Congress |
| [Culture and religion](culture.md) | Great People, Great Works, Tourism, archaeology, Rock Bands, religious founding and conversion |
| [Victory conditions](victory.md) | Domination, Science, Culture, Religious, Diplomatic and Score Victory |
| [Rules catalog](rules.md) | Stock definitions, civilization and leader selection, content coverage and customization |

## Develop the simulator

- [Architecture](design.md) describes authoritative state, command preparation, player queries, turn settlement and modifier ownership.
- [Development](development.md) maps features to source files and gives the local test and benchmark commands.
