# Basil II city damage

The independent approximate simulator now connects Porphyrogennetos to ordinary city attacks. This is a public-rule implementation, not original-engine parity or complete Byzantium support.

A land Light Cavalry or Heavy Cavalry unit with the attacking player’s Porphyrogennetos leader ability deals normal damage to both walls and city HP when the target’s current majority religion matches the attacker’s nonempty founded religion. The ability follows the leader’s typed trait, independently of civilization identity. The target owner’s religion and the attacking unit’s religion do not determine eligibility. Half the population is not a majority. The existing Tagma is covered by its Heavy Cavalry class.

The shared city attack pipeline still handles damage rolls, retaliation, experience, movement, wall absorption, captures and external capture decisions. The ability changes damage percentages, rather than bypassing or deleting walls. It applies through all wall eras, without a support unit, and reevaluates current followers for each attack. Pillaged buildings do not disable this leader ability. Units without a qualifying class/domain or attacks using another method retain their existing behavior.

The simulator retains its approximate exponential combat formula and simultaneous wall/HP damage model. Public descriptions establish the ability’s eligibility and full-damage rule; these numeric damage/model choices are simulator conventions, not claims of exact Civilization VI behavior. The change adds no RNG draws, state cache, or snapshot fields. Existing religion observations already supply majority religions only for owned or currently visible cities; hidden city majorities remain absent. There is no new hidden-state damage forecast.

Sources reviewed 2026-11-11: [Civilopedia, Basil II](https://www.civilopedia.net/en-US/standard-rules/leaders/leader_basil/) and [Aspyr, Byzantium & Gaul Pack](https://press.aspyr.com/games/civlization-vi-byzantium-gaul-pack). Both describe heavy and light cavalry doing full damage against cities following Byzantium’s religion. Regression coverage is in `tests/basil_city_damage.rs`.
