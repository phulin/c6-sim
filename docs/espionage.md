# Approximate espionage

`Espionage` commands implement autonomous timed mission execution between external player decisions. This is an independent approximate model based on public Civilopedia descriptions, not an exact Civilization VI implementation or native comparison.

Public anchors: the [Civilopedia spy entry](https://www.civilopedia.net/en-US/standard-rules/units/unit_spy/) lists production 225, maintenance 4, three promotions, 8-turn offensive missions and 16-turn counterspying. Its mission target districts and base percentages seed the immutable `MISSIONS` table. The [espionage overview](https://www.civilopedia.net/en-US/rise-and-fall/concepts/diplo_5/) describes city assignment, offensive experience, diplomatic visibility and possible capture/death. [Seduction](https://www.civilopedia.net/en-US/rise-and-fall/unitpromotions/promotion_spy_seduction/) describes two counterspy levels; [Disguise](https://www.civilopedia.net/en-US/rise-and-fall/unitpromotions/promotion_spy_disguise/) describes faster establishment. These sources establish concepts, not the simulator's complete probability or effect formulas.

## Decisions and state

Produce a spy after Diplomatic Service; gold/faith purchases remain unavailable. Capacity starts at one and increases with Nationalism, Ideology, Cold War, Computers and an Intelligence Agency. These unlock choices are simulator approximations; leader-specific free spies/capacity are not implemented. `can_produce_spy` includes agents held captive and queued production. Units use the ordinary stable `UnitId`, but their map position is only a valid storage anchor. They never move, fight, provide ordinary sight, or get captured as map civilians. The espionage state owns their location.

`Travel` chooses a known own or foreign major city, excluding allies. It takes three turns, or one with Disguise. Arrival creates a safehouse (`Ready`) and reconnaissance containing district IDs and kinds. No foreign building inventories, works or technologies are exposed. Reconnaissance updates each owner turn while stationed. Stale reconnaissance can offer a mission whose target has since become unavailable; completion then reports failure. Ordinary fog knowledge must identify the city before assignment.

`Start` explicitly chooses a mission and appropriate known district. No mission automatically repeats. `Recall` cancels a mission and returns the agent home. Gain Sources takes eight turns and grants two effective levels for 24 turns. Listening Post supplies diplomatic visibility during its eight active turns. Counterspy protects its own city district and adjacent districts for 16 turns. All times use game rounds, not individual player activations.

Offensive outcomes consume the gameplay PRNG. Success uses the listed base percentage plus 12 percentage points per rank, source level or applicable promotion level, reduced by the strongest covering counterspy's effective level, and clamped to 5–95%. Quartermaster gives one level to other friendly offensive agents while counterspying. Con Artist, Technologist, Cat Burglar, Demolitions, Rocket Scientist and Guerrilla Leader give two levels to their respective mission types; Seduction gives two counterspy levels. These numerical combinations are approximations. `success_probability` advertises an estimate excluding undisclosed opposing counterspies. Resolution uses actual security. Queries consume no RNG.

A second draw detects 20% of successful missions or 45% of failed missions, plus 15 percentage points per covering defender, capped at three defenders. Detection yields `EscapeChoice`, never an automatically chosen route. Foot, vehicle, coastal boat and Flight-gated air escapes have respective 80/65/70/50% chances and 6/3/4/1-turn return travel. Ace Driver adds 15 percentage points. Remaining rolls below 95 mean capture; the rest mean death. These are deliberately declared simulator probabilities, not reconstructed game formulas. Pending escapes can remain unresolved across turns and snapshots. Detection awards covering counterspies experience; successful offenses award the attacker experience. Three rank increases unlock up to three externally selected promotions; all supported promotions are available for each selection rather than randomized offers.

Captured agents remain owned stable units and count against capacity. The captor can explicitly `Release` them. Prisoner exchanges and ransom through diplomatic deals are unsupported; there is no implicit policy agreement. Owner elimination destroys agents. City conquest/destruction cancels assignments and escapes whose host changed; destroyed units and districts are reconciled.

## Distinct mission effects

| Mission | Effect on success |
| --- | --- |
| Siphon Funds | Transfer up to 100 gold from the defender's treasury; an empty treasury fails. |
| Steal Tech Boost | Gameplay RNG chooses one known defender technology that the attacker neither knows nor has boosted; no candidate fails. |
| Great Work Heist | Move the first eligible work into the first compatible empty owned slot; no work/slot fails. Inventory and slot choice occur at resolution. |
| Disrupt Rocketry | Pillage the Spaceport and clear stored city production. |
| Sabotage Production | Pillage the Industrial Zone and clear stored city production. |
| Breach Dam | Pillage the dam, remove one population (minimum one), empty food, damage the city and pillage neighboring improvements. Flood simulation is simplified. |
| Recruit Partisans | Spawn up to two barbarian musketmen (warriors if absent from rules) on neighboring land plots. Missing barbarians, unit definition or spawn space fails. |

District mission eligibility uses reconnaissance, not undisclosed building/treasury/research state. Unavailable effects are explicit failed attempts, never successful no-ops. Technological prerequisites, actual mission yields, police/security buildings, policies, leader abilities, governors and the full promotion roster are not modeled. Breach Dam's 35% base is an explicit approximation. Great Work selection is deterministic rather than an additional player choice. Counterspies detect threats; actual captures/death are deferred until the spy owner's escape choice.

The authoritative `State`, `Spy`, `MissionState` and `DistrictIntel` are serialized. `observe` projects owned agents and prisoners held by the observer. State validation checks ownership, ranks and stable references. Focused tests cover timing, production capacity, fog-safe legality, source effects, mission mutations, hidden counterspy strength, detection, external escape/capture/release/promotion decisions, listening-post expiry, pure queries and snapshot roundtrips.

`action_options(rules, observation)` exposes the current bounded espionage commands directly from player knowledge. It includes remembered-city travel, owned-district counterspying, reconnaissance-based offensive targets, pending promotions, escape routes and prisoner releases. Escape choices resolve the matching `SpyEscape` obligation. Foreign assignments and missions remain conditional when diplomatic status, continued control or target inventory is not in the observation. Neither this adapter nor its callers manufacture a Game or probe undisclosed counterspies. This view adapter does not extend the bounded mission mechanics described above.
