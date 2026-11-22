# Game Difficulty

Set `--difficulty` to `settler`, `chieftain`, `warlord`, `prince`, `king`, `emperor`, `immortal`, or `deity`. The optional `--difficulty-human ID` selects the zero-based major player ID in roster order. Player 0 is the default human-side seat. The Rust setup equivalents are `GameConfig::difficulty` and `GameConfig::difficulty_human`. Game saves and policy observations carry the resolved setting. Game states with no selected level use symmetric major-player rules. All major-player decisions continue to come from external policies.

| Level | Human strength / combat XP | Opponent strength / combat XP | Opponent Science, Culture, Faith | Opponent Production, Gold | Ancient opponent opening boosts | Ancient opponent Settlers / Warriors / Builders | Human camp Gold at Standard speed |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Settler | +3 / +45% | −1 / 0% | 0% | 0% | 0 | 1 / 1 / 0 | 65 |
| Chieftain | +2 / +30% | −1 / 0% | 0% | 0% | 0 | 1 / 1 / 0 | 60 |
| Warlord | +1 / +15% | −1 / 0% | 0% | 0% | 0 | 1 / 1 / 0 | 55 |
| Prince | 0 / 0% | 0 / +10% | +8% | +20% | 1 | 1 / 1 / 0 | 50 |
| King | 0 / 0% | +1 / +20% | +16% | +40% | 2 | 1 / 2 / 0 | 45 |
| Emperor | 0 / 0% | +2 / +30% | +24% | +60% | 3 | 2 / 3 / 1 | 40 |
| Immortal | 0 / 0% | +3 / +40% | +32% | +80% | 4 | 2 / 4 / 2 | 35 |
| Deity | 0 / 0% | +4 / +50% | +40% | +100% | 5 | 3 / 5 / 2 | 30 |

King grants each opponent a Builder after the first district it completes. A blocked grant stays pending for the next activation with legal deployment in an owned city. Immortal and Deity City-States open with Ancient Walls. Encampment clearing scales the human-side Gold award with Game Speed. Other seats use the simulator's ordinary award.

Combat modifiers apply to military unit encounters, with the simulator's existing XP rounding and caps. Production applies to city output before item-specific modifiers. Research and Culture apply at the recurring empire income calculation, while Gold and Faith apply to recurring income before spending and maintenance. Food, local border growth, and one-time rewards other than the camp award use their existing rules.

The simulator alternates eligible Ancient Era Eurekas and Inspirations in stable key order, starting with a Eureka, up to the table's opening boost count. Expanded opening rosters use legal unit stacking slots near the start and respect civilization replacements. Later eras use their existing opening packages, with ongoing difficulty rules still active.

Ordinary Barbarian Raids use the match difficulty to select each outpost's wave size and rounds between spawns. The raid schedule defaults to Prince when the difficulty setting is absent. See [Standard outposts and tribal villages](npc.md) for raid compositions and timing.

The [official base manual](https://downloads.2kgames.com/civilization/vi/manuals/eu/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf#page=19) describes the general difficulty effects. The simulator uses the [Civilization Wiki difficulty table](https://civilization.fandom.com/wiki/Difficulty_level_(Civ6)) for numeric values including Prince opponent bonuses, camp awards, and Gathering Storm City-State walls. The earlier base manual summarizes Prince as giving neither side a bonus. The detailed table and deployment choices are approximations for this simulator.
