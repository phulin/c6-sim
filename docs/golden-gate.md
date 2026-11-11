# Golden Gate Bridge

This independent approximate simulator implements a directional land deck over an unchanged Coast tile. It does not claim native parity.

The installed wonder definition's `WonderPlacement::Bridge` declaration grants the capability, including for custom wonder keys. Starting production requires `WonderLayout::Bridge { axis }`, where axis is 0, 1 or 2 in `Hex::DIRECTIONS` order, paired with direction axis + 3. Both endpoints must be passable land; each intervening arc must contain water. Coast admission also excludes lakes. Construction discovery exposes each legal axis as a separate external choice. Starting reserves the ordinary persistent wonder site, switching preserves its axis and investment, and resuming cannot reorient it.

On completion, both land endpoints receive at least Modern Roads; Railroads remain Railroads. The deck behaves as a Modern Road for its selected endpoint edges without changing Coast terrain, resources, water yields or naval navigation. A land unit approaching on that span stays unembarked, including a unit with no embark ability. Road edge pricing uses the slower endpoint tier and existing pillage rules: normally each edge costs 0.5 MP. Linked land escorts share the same traversal and costs. Truth, observed movement affordability/action options, melee admission/advance, stacking and zones of control consume the physical connection. Ships and embarked passengers retain the water surface beneath an occupied deck. Stacking, melee target admission and hostile civilian/Great Person entry callbacks distinguish the two surfaces; ranged targeting remains available across them.

Public descriptions do not specify arrival from surrounding water or destruction evacuation. This profile keeps an already embarked arrival embarked, with ordinary water movement and ordinary disembarkation onto land. An unembarked deck unit may embark into off-axis water if it has that ability; it cannot walk directly from the deck onto an off-axis land tile. Land melee and land zones of control follow the selected span. The deck is not a trade embarkation port. These are explicit simulator choices, not assertions about undocumented native behavior.

Trade uses the existing per-tile Land/Sea itinerary. A bridge supports both domains; only the selected span admits consecutive Land legs, while Sea legs may pass beneath it in any direction. Crossing contributes the existing water infrastructure transport score without changing terrain. Routes are rechecked as they progress and interrupt when their retained Land connection disappears. The route domain, rather than Coast terrain, determines whether its trader is embarked.

Capture retains the physical axis and does not replay road grants. Razing and permanent submergence remove the site and disable the crossing through the existing lifecycle. Installed endpoint roads remain independent infrastructure. Engine destruction preserves land passengers on a lost deck as embarked units, including forced evacuation without granting embark technology; they may disembark normally. Flooding a land endpoint disables that endpoint edge. Snapshots retain the axis and reject malformed or missing bridge layouts. Historical completion claims remain under the ordinary wonder lifecycle.

Public references checked 2026-11-11:

- [Civilopedia: Golden Gate Bridge](https://www.civilopedia.net/en-US/gathering-storm/wonders/building_golden_gate_bridge/) — land crossing, Modern Roads, opposing land endpoints and water banks. Indexed text was accessible; direct fetch returned HTTP 403.
- [Civilopedia: Modern Road](https://www.civilopedia.net/en-US/gathering-storm/improvements/route_modern_road/) — road movement between road tiles.
- [Civilization VI manual](https://cdn.akamai.steamstatic.com/steam/apps/289070/manuals/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf) — ordinary embarking by entering water.

No original-game inputs or reverse-engineering sources were used.


Standalone `PersonLocation::OnMap` Great People now retain their `embarked`
surface, alongside plot and movement. Deck travel, underpass arrivals, cliff
landing, hostile entry and destruction consume that state; linked Unit people
use their backing unit. Admirals remain maritime. These transitions and snapshot
continuation have dedicated regressions; see [shoreline cliffs](cliffs.md).
