# Testing the approximate simulator

This repository is an independently authored, approximate strategy simulator. Its tests check the behavior and consistency of this implementation; they do not establish parity with Civilization VI or the original Linux game.

Run the complete local suite with:

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```

`tests/invariants.rs` exercises command branches from real generated states. Each enumerated command is executed against an independent copy of its originating state. The tests check stable entity relationships, city and district map occupancy, player membership indices, live unit bounds, territory ownership, and visibility consistency. Invalid commands must preserve the complete serialized state, including every random stream. Queries and observations must also leave that state untouched. Differential fog checks change undiscovered tiles and hidden enemy units and require identical player observations.

`tests/scenarios.rs` checks founding, research and production through upkeep, final builder-charge removal, melee city capture and defender elimination, deterministic explicit command replay after snapshots, and finite seeded self-play with major civilizations, city states and barbarians. Short match limits keep these smoke scenarios bounded; reaching a score outcome is a test of progression and termination, not a claim that every victory condition or late-game combination has been explored.

Snapshots contain simulator state and random streams. Explicitly replaying the same commands after any snapshot must reproduce the same state. External policy internals are separate: the bundled runner resumes its random policies reproducibly at player-activation boundaries, before it draws that activation's seed. A snapshot taken midway through a policy's activation requires the caller to preserve that policy's private state to reproduce the rest of its choices.

The scenario fixtures sometimes move units or lower a city's health directly to isolate a lifecycle transition. They then execute the transition through the public command boundary. These fixtures test cross-system consistency without implying that their direct setup edits are legal player commands. This suite does not promise exhaustive exploration, original-game accuracy, statistical AI quality or performance at maximum map sizes.
