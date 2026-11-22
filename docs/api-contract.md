# Library API

Add `c6-sim` as a Cargo path dependency, or run the [self-play example](../examples/self_play.rs):

```sh
cargo run --release --example self_play
```

## Create a simulator

```rust
use c6_sim::{content::stock_ruleset, engine::Simulator, setup::{GameConfig, new_game}};
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let rules = Arc::new(stock_ruleset());
    let game = new_game(&rules, GameConfig {
        seed: 42,
        turn_limit: 50,
        ..GameConfig::default()
    })?;
    let mut sim = Simulator::new(rules, game)?;
    let summary = c6_sim::policy::run_self_play(&mut sim)?;
    println!("{}", serde_json::to_string_pretty(&summary)?);
    Ok(())
}
```

Use `new_game_with_roster` to specify civilization and leader keys. Setup publishes the starting activation, including opening discoveries and obligations. `Simulator::new` validates a supplied `Game` and retains its current activation.

## Drive a policy

1. Fetch `sim.decision_frame()`. The frame identifies the active player and turn and carries that player's observation, action space and pending obligations. `Error::GameOver` ends the loop.
2. Choose a command from the frame. The `Policy::choose_frame` interface and `run_self_play` show this wiring. Give external policies the frame and immutable rules so they see only the intended actor information. `Simulator::game` is authoritative state for the trusted host.
3. Submit `sim.execute(frame.player(), command)`. The engine checks the actor, prepares the command, applies it and publishes the next decision. The report carries events, the next actor and round, and a typed movement outcome when applicable. Fetch a fresh frame after an accepted command.

Use `sim.validate(actor, &command)` to check admission without applying a command. Rejected commands preserve game state and RNG. An admitted movement order can reach a hidden obstruction and return a stopped movement outcome while updating movement and knowledge. Lower-level domain mutators and public state fields are trusted implementation and fixture interfaces. They expect the caller to establish their preconditions.

### Structured choices and fog of war

`action_space::from_observation(&Ruleset, &Observation)` derives choices without consulting `Game`. Identical observations and rules produce identical action spaces. Optional observation domains distinguish unavailable context from a known empty collection. A visible tile carries current disclosed facts, and fogged tiles can carry remembered facts. Concealment and unrevealed resources have additional rules.

| Availability | Meaning |
| --- | --- |
| `Known` | The observation establishes the choice. |
| `Conditional` | The order can be attempted with the facts available to the policy. Execution can depend on stale or undiscovered facts. |
| `Unconfirmed` | A required fact, such as some district or wonder placement conditions, has yet to be confirmed. These candidates are visible through availability and excluded from selectable membership and sampling. |

Use `ActionSpace::families` for compound choices such as policy loadouts, diplomatic terms and budgets, Congress ballots, name strings and aid amounts. Family `contains` checks view-level parameter membership, and the checked engine has final authority. `ActionSpace::sample` uses the supplied private RNG and prioritizes families that resolve obligations. The distribution samples families and then parameters. `representative_commands` and legacy `Decision.legal_commands` offer bounded examples of compound choices.

Capture and civilian dispositions block ordinary actions until the relevant pending choices are resolved, with city dispositions first. Other mandatory choices, such as selecting research or answering a Congress ballot, must be resolved before `EndTurn`. Some kinds of repair, such as an invalid policy configuration, also gate other orders. Use the obligations on the current frame.

### World Rankings

`DecisionFrame::observation().domains.world_rankings` gives victory progress for the observer and living major civilizations they have met. Enabled conditions provide Score, Diplomatic Victory points and goal, completed Space Race milestones, domestic and visiting tourists, and known totals for capitals held and civilizations converted. Capital totals can include a met, eliminated major's capital when it still counts toward victory. Conversion totals count living known majors, including the founder's own civilization if converted. Basic and movement-only observations omit World Rankings.

## IDs and units

| Value | Representation |
| --- | --- |
| Entity identity | Typed `u32` IDs such as `PlayerId`, `CityId` and `UnitId`. `Store<I, T>` supports checked lookup and leaves tombstones after removal. Zero is valid. |
| Definition identity | Stable string `Key`. Use a definition's `name` for display. |
| Yields, ordinary currencies and work | Integer hundredths. For example, `4000` Production represents 40 Production. `Yields` has Food, Production, Gold, Science, Culture and Faith fields. |
| Movement | Whole points in unit definitions. Live movement budgets and step costs are in quarters. |
| Discrete quantities | Population, Amenities, charges, strength, strategic resource copies and Diplomatic Favor use whole integers. |
| Map geometry | Axial `Hex { q, r }` coordinates, an odd-row plot vector, and optional horizontal wrapping. Use `Board` for distances, neighbors and canonical river edges. |

The canonical types and fields are in [engine](../src/engine.rs), [commands](../src/engine/commands.rs), [model](../src/model.rs), [rules](../src/rules.rs) and [visibility](../src/visibility.rs).

## Snapshots and replay

Write with `Simulator::snapshot_json` and restore with `Simulator::from_snapshot_json`. The JSON envelope contains the `c6-sim` format identifier, the schema version, ruleset identity, rules digest and complete `Game`. Load requires the current [`SNAPSHOT_VERSION`](../src/engine.rs), matching definitions and mechanics digest, and valid state. Incompatible snapshots are rejected. Keep the build and custom ruleset that produced any snapshot you intend to resume.

A snapshot preserves board and research layouts, current activation, pending choices, route and construction commitments, and gameplay, map and policy RNG streams. Replay the same explicit commands against the same build and rules to reproduce a trajectory. Read-only queries consume no game RNG. The bundled runner can reproduce continuation at an activation boundary before it draws the next policy seed. For mid-activation replay, the host must also save the policy's private RNG and any other policy memory. Keep full snapshots with the trusted host because they include hidden game state.
