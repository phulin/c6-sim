# Working on c6-sim

The end goal is a fully faithful simulation of Civilization VI. Get the basic mechanics of an ordinary Gathering Storm match right first, then increase fidelity. Give highest priority to core systems such as the turn flow, movement, combat, city economy, production, research, diplomacy and victory. Limit stock map fidelity work to Duel Pangaea and Standard-size Continents. Defer optional game modes and long-tail civilization and leader work unless the user prioritizes them.

Use verified game binary behavior as the source of truth for stock mechanics. When a published description disagrees, have a separate scoped investigator independently check the relevant executable path and rules data, then follow the verified behavior. Use memory and public documentation where binary evidence is unavailable. Describe unresolved behavior accurately and reject unsupported commands with an explicit reason. Use established player-facing names in interfaces, documentation and reports.

Root may delegate a specific mechanics question to a dedicated research subagent. For that question, the investigator may inspect the relevant Ghidra project directly, including disassembly and decompilation, and consult evidence in `../c6-re` and `../c6-ghidra`. Report the observed rule, supporting references and any uncertainty. Root and implementation agents may use the reported mechanics. Implementation agents must not consult original game code, the c6 implementation, proprietary binaries or reverse-engineering artifacts. Keep the implementation independent and leave game code, binaries and research artifacts out of this repository.

All player decisions belong to external policies. NPC policies are explicit simulator systems. Store authoritative gameplay state, phase and independent gameplay/map/policy PRNG states in serializable Game. Derive queries from immutable Ruleset and Game. Production must remain standalone.

Root is sole coordinator and publisher. Use one fresh gpt-6.2-sol agent at medium reasoning effort with `fork_turns: "none"` for each implementation or research task. Give explicit owned files and coordinate schema changes. Root assigns each implementation subagent a checkout from the reusable worktree slots. Run Cargo in the assigned checkout and retain its target directory for incremental builds. Investigations can proceed without a worktree slot. Check git status before edits and commits, preserve concurrent edits, and commit only explicit owned paths with `git commit --only -m "message" -- paths...`. Do not stage or restore broadly. Root integrates changes on main and remains the sole publisher. Do not rewrite shared history.

Set every poll and wait timeout to at least five minutes (300 seconds). Let the call return early when the operation completes or a relevant update arrives.

Set `max_output_tokens` or `max_tokens`, whichever the tool supports for limiting returned output, to 10,000.

Batch independent file reads and searches into a single tool call when practical.

Never run cargo fmt across the workspace. Format owned files only with `rustfmt --edition 2024 --config skip_children=true path...`. Write focused tests for the behavior you own. Run tests only with `cargo nextest run` in your assigned checkout. Do not use `cargo test`. Reuse its Cargo target directory and keep generated test files there. Root coordinates broader checks when needed. Avoid dependencies beyond serde and serde_json without concrete need. Keep deterministic ordering, checked command validation and serializable stable IDs. Rust model fields are public to implementation modules; engine commands validate caller inputs.
