# Lumber Mills on Rainforest

This independent approximate simulator follows the Gathering Storm placement profile: an ordinary Builder can construct a Lumber Mill on Woods after Construction, or on Rainforest after both Construction and Mercantilism. The worker assessment is shared by observed choices and authoritative command validation. Other placement, ownership, worker-role and ruleset restrictions still apply.

Construction retains the feature and resource, spends one charge, exhausts movement and removes a Builder whose final charge was spent. Existing feature yield, adjacency, appeal and trait consumers continue to see Rainforest. Existing Lumber Mill base Production, Steel/Cybernetics upgrades, pillage suppression, repair and snapshot persistence apply unchanged. Repair does not spend a charge.

The stock simulator's Lumber Mill definition has no resource whitelist; this change preserves that approximate profile, including resource retention. It does not claim complete Civilization VI resource compatibility, optional-mode rules, native parity or exact gameplay. Custom ruleset resource and forbidden-feature restrictions continue to reject conflicting placement.

Public source, checked 2026-11-11: [Gathering Storm Civilopedia: Lumber Mill](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_lumber_mill/) names Construction as the technology requirement and permits Rainforest after Mercantilism. It also documents the existing +2 Production and Steel/Cybernetics stages. No original game code or reverse-engineering material was used.

Focused coverage is in `tests/rainforest_lumber_mill.rs`: independent prerequisite combinations; Woods, Rainforest, Marsh and featureless targets; worker, terrain, existing-improvement and custom profile restrictions; stock resource preservation; retained Food, adjacency and appeal; improvement Production/research/pillage/repair; charges, final-charge removal and snapshot continuation. Existing trait formulas remain outside this narrow placement change.
