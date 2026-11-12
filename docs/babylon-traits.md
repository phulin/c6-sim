# Babylon and Hammurabi profile

This independent, approximate simulator implements the ordinary Babylon/Hammurabi trait paths described below. These are public-documentation rules and explicit simulator choices, not native Civ VI parity or complete official-game behavior. Eurekas and the Sabum Kibittum already had executable consumers; this feature preserves those paths.

## Science and Eurekas

Babylon's technology Eurekas discover the technology immediately, including unselected technologies with missing prerequisites. Inspirations retain the ordinary civic behavior. A repeated boost/discovery is idempotent. The normal research completion callback chain runs before the next external decision. The existing item-specific investment policy remains: discovering that technology removes its investment and matching selection, preserves other technology investment and banked overflow, and does not refund the discovered item's investment into overflow.

Recurring Science has two composition stages. `query::city_yields` reports city-local output, including local percentage modifiers, Taruga's local improved-resource bonus, Pingala, local Kilwa, happiness, loyalty and supported conversions. It no longer includes Babylon's empire penalty. `query::player_recurring_science` reports the current-state recurring empire total. Its calculation matches settlement; it is not a promise of the next EndTurn payout, since earlier environment/upkeep effects can change the inputs before settlement freezes them.

The empire rate adds Babylon's -50 percentage points, active installed `Target::Player` Science percentage modifiers, Geneva's peace bonus, the existing research-alliance bonus, Kilwa's empire component and installed per-suzerain Science policy effects. Stock Communism supplies an installed +10% Science modifier; Corporate Libertarianism supplies an installed -10% modifier. Stock unconditional Science policy penalties are installed at this empire stage after stock overrides: Disinformation Campaign -10% and Inquisition -25%. Their other effects retain their existing scope. Custom installed government/policy definitions remain authoritative: changing/removing a modifier changes/removes its contribution, with no stock-key fallback. A custom `CityYieldPercent` effect remains city-local.

Kilwa contributes +15% local Science in its city with one scientific suzerainty. At two scientific suzerainties, it retains that local +15% and adds +15% at the empire stage. These contributions come from the installed wonder effects. City-local modifiers compose before the empire rate: for example, local Science 120 and Babylon -50 plus Communism +10 produces 72, rather than adding all three percentages to the city's base.

Settlement freezes city Science, recurring founder Science (Cross-Cultural Dialogue, Stewardship and Sacred Places), Kupe's pre-founding recurring Science, and the empire rate before production completions. It sums raw hundredths in widened arithmetic, clamps the aggregate at zero, multiplies by the nonnegative additive empire factor, truncates once toward zero, and saturates to the supported integer range. Two odd city outputs therefore retain their combined fractional hundredth when halved. Founder Science earned by a newly completed Campus/wonder begins next settlement; that building's ordinary completion callbacks and same-turn Great Person upkeep still run immediately. Founder gold, Faith and Culture keep their existing later system settlement.

One-off project, Great Person, combat and other research credits bypass this recurring Science rate. Research income still follows the existing anarchy suppression, including generated instant income; already-earned work/overflow and direct research/Eureka grants retain their existing behavior. The new rate does not introduce RNG draws, policy choices, a persistent derived income ledger or native runtime dependencies.

The combined city/empire scope and rounding order above are deterministic simulator choices informed by public descriptions and guides. The descriptions do not independently establish every official arithmetic/callback-order detail.

## First district rewards

Hammurabi's first completed district of each replacement family consumes the player's serialized `first_districts` marker once. Production, existing governor district purchases and explicit district-completion grants share this callback. Placing a district and repairing a district do not consume it. Losing or removing the district does not reset history. Existing serialized history is retained.

For the twelve supported building-bearing specialty district families, the reward is the lowest-base-production-cost building currently constructible in that city, with stable key order breaking a tie. Candidates use the same authoritative construction assessment as ordinary production. This checks current research, civilization/replacements, completed unpillaged district, fallout, installed or pillaged buildings and equivalent replacement families, prerequisites/alternatives, mutual exclusions, ordinary restrictions and placement. It does not require a purchase price or affordability. Higher-tier buildings can qualify if currently constructible. No candidate consumes the marker without a deferred credit; a later district does not repair, duplicate or retroactively grant a building.

| District family | Ordinary first building |
| --- | --- |
| Campus | Library |
| Holy Site | Shrine |
| Encampment | Barracks (subject to current eligibility) |
| Harbor | Lighthouse |
| Commercial Hub | Market |
| Entertainment Complex | Arena |
| Theater Square | Amphitheater |
| Industrial Zone | Workshop |
| Aerodrome | Hangar |
| Water Park | Ferris Wheel |
| Diplomatic Quarter | Consulate |
| Preserve | Grove |

Government Plaza, Aqueduct, Canal, Dam, Neighborhood and Spaceport instead grant one unassigned Envoy for their first completion. Government Plaza does not grant a free building. City Center/founding grants no Ninu reward. Other existing district effects, such as the Diplomatic Quarter's ordinary Envoy rules, remain separate.

Capture/transfer/liberation/recapture does not reward Ninu and does not consume first-construction history in this profile. Public secondary accounts describe a versioned historical capture bug that consumed history without a reward; this simulator deliberately does not emulate that bug. Setup/advanced-start infrastructure without a completion callback likewise does not consume history. Arbitrary multilevel replacement chains and every mod/game-mode edge case are not completeness claims.

## Palgum and Sabum Kibittum

Palgum replaces the Water Mill, requires Irrigation and a river city for new construction, costs 80 Production/320 Gold at standard speed, and supplies its existing +2 Production/+1 Housing plus +1 Food on freshwater tiles in the owning city's territory. Shared freshwater source semantics include river flags, oases (their own/adjacent plots), freshwater natural wonders and actual classified inland lakes, including the lake itself. Ordinary Coast adjacency is insufficient. The existing bounded lake classifier is reused; no water-body cache or new flood-fill algorithm is introduced. City housing now uses the same lake/oasis-source semantics, while the existing natural-wonder-only helper remains unchanged. Mayab subtracts the actual evaluated base-water premium, including lake/oasis/natural-wonder sources; this does not change Aqueduct mechanics.

Stock Palgum does not inherit the Water Mill's separate Food bonus for farmed bonus resources: dry farms receive none and freshwater farms receive only the freshwater bonus. This exclusion is installed once; runtime custom building effects remain authoritative.

Freshwater Food is an installed `BuildingEffect::FreshwaterPlotFood` capability, evaluated with the other city building plot effects through `worked_plot_yields`; it is not a bonus inferred from a building key or replacement family. Custom keys, values and removed capabilities remain authoritative. River placement uses the installed `RiverRequired` restriction.

Palgum output requires the building and its district to be operational. Pillage suppresses it; ownership transfer rekeys it to the recipient's replacement or ordinary Water Mill while preserving damage and construction history. A foreign recipient loses Palgum-specific output; custom capabilities remain definition-driven. See the [captured infrastructure profile](captured-infrastructure.md). Construction eligibility prevents reconstructing an already installed equivalent Water Mill replacement. Actual Palgum completion satisfies the Water Mill identity used by Construction's Eureka, so Babylon discovers Construction immediately through the ordinary callback path even without Masonry.

Sabum retains its existing 35 Production, 3 movement, 17 strength, 3 sight and +17 strength against light/heavy cavalry. The tests exercise the existing unit-stat and combat consumers; this feature adds no duplicate unit mechanic.

## Public references

- [Publisher Babylon Pack description](https://store.steampowered.com/app/1388850/Sid_Meiers_Civilization_VI__Babylon_Pack): civilization/leader/unique feature descriptions.
- [Civilopedia Hammurabi](https://www.civilopedia.net/en-US/rise-and-fall/civilizations/leader_hammurabi/): currently constructible first building (description available in public search; full-page access can fail).
- [Public Palgum wiki](https://civilization.fandom.com/wiki/Palgum_%28Civ6%29) and [Water Mill wiki](https://civilization.fandom.com/wiki/Water_Mill_%28Civ6%29): separate effect lists; Palgum freshwater sources explicitly include oases.
- [Civilopedia Palgum](https://www.civilopedia.net/en-US/rise-and-fall/buildings/building_palgum/): costs and freshwater Food.
- [Civilopedia Communism](https://www.civilopedia.net/en-US/gathering-storm/governments/government_communism/) and [Corporate Libertarianism](https://www.civilopedia.net/en-US/gathering-storm/governments/government_corporate_libertarianism/): Science percentages. Other government approximations are outside this feature.
- [Civilopedia Disinformation Campaign](https://www.civilopedia.net/en-US/gathering-storm/governments/policy_disinformation_campaign/): public penalty description; combined arithmetic scope is the simulator profile above.
- [Public Babylon guide](https://steamcommunity.com/sharedfiles/filedetails/?id=2387413001): secondary guidance on additive empire modifiers and unchanged one-off Science.
- [Public Babylonian wiki](https://civilization.fandom.com/wiki/Babylonian_%28Civ6%29) and [Envoy wiki](https://civilization.fandom.com/wiki/Envoy_%28Civ6%29): secondary district/capture-history clarifications, not an exact build contract.
