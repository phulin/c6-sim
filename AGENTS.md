# Working on c6-sim

This is a new, independent, approximate Civilization VI-inspired simulator. It is not the c6 exactness project. Implement from memory and public documentation only. Do not consult original game code, reverse engineering artifacts, c6 implementation, c6-re, c6-ghidra or proprietary binaries. Never claim native parity or exact Civilization VI rules. Keep approximations and unsupported branches explicit; reject unsupported commands rather than silently accepting them.

Prioritize a broad playable simulation with clear ownership and deterministic behavior. All player decisions belong to external policies. NPC policies are explicit simulator systems. Store authoritative gameplay state, phase and independent gameplay/map/policy PRNG states in serializable Game; derive queries from immutable Ruleset and Game. Production must remain standalone.

Root is sole coordinator and publisher. Use one fresh gpt-6.1-sol agent at medium effort for each implementation or research task. Give explicit owned files; coordinate schema changes. All agents share one checkout. Check git status before edits and commits, preserve concurrent edits, and commit only explicit owned paths with `git commit --only -m "message" -- paths...`. Do not stage or restore broadly. Work on main. Do not rewrite shared history.

Never run cargo fmt across the workspace. Format owned files only with `rustfmt --edition 2024 --config skip_children=true path...`. Run focused tests while iterating and cargo test/clippy for completion. Avoid dependencies beyond serde and serde_json without concrete need. Keep deterministic ordering, checked command validation and serializable stable IDs. Rust model fields are public to implementation modules; engine commands validate caller inputs.
