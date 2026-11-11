# Resource harvesting

The independent approximate simulator accepts `Command::HarvestResource { builder, city }`.
The capable worker stands on the target plot and `city` explicitly selects its owned
territorial beneficiary. Validation requires movement, a charge, a visible,
owned, unimproved plot, and a resource with installed `ResourceDef.harvest`
metadata. City centers, districts, wonders, natural wonders, national parks,
fallout, active route units and pending civilian decisions prohibit this work.
Stock Builders and Military Engineers have explicit installed
`UnitDef.can_harvest_resources` permission, independent of ordinary
`can_improve` construction permission. Military Engineers cannot construct ordinary
Builder improvements. Māori owners cannot harvest resources.

Intact and pillaged improvements both block harvesting. Policies first issue
`Command::RemoveImprovement { builder }` to remove the improvement explicitly.
Public community descriptions corroborate this ordering, while the Wiki
documents charge-free improvement removal as a separate action.

Removal accepts an owned unit with installed
`UnitDef.can_remove_improvements` capability and remaining movement on an owned,
visible, undeveloped plot containing an improvement. The stock Builder,
Military Engineer, Legion, Toa and Nau definitions supply that capability.
It consumes all remaining movement and preserves charges, the underlying
resource, feature, road and road-pillage state. Another activation supplies the
movement required for the separate harvest action. Removal grants no yield.
Normal post-command reconciliation updates citizen assignments, housing,
resource connections and base-dependent entities, including aircraft on a
removed Airstrip. Definitions deserialized without the optional removal
capability default to false. Callers explicitly enable the capability when
updating their custom definitions.

## Installed ordinary resources

| Resources | Technology | Base one-time yield |
| --- | --- | --- |
| Wheat, Rice | Pottery | 20 Food |
| Maize | Pottery | 40 Gold |
| Bananas | Irrigation | 20 Food |
| Cattle, Sheep | Animal Husbandry | 20 Food |
| Deer | Animal Husbandry | 20 Production |
| Stone | Masonry | 20 Production |
| Copper | Mining | 40 Gold |
| Fish | Celestial Navigation | 20 Food |
| Crabs | Celestial Navigation | 40 Gold |

Custom bonus-map-resource definitions can supply their own typed harvest
technology, yield kind and positive base yield in hundredths. Missing harvest
metadata rejects explicitly. Luxury and strategic resources cannot install
ordinary harvest metadata. The stock catalog contains the eleven bonus resources above. Honey is a
stock Luxury resource, connected by a Camp, and cannot be harvested.

The simulator uses its common research-progress percentage, the larger of
completed technologies or civics as a fraction of installed definitions, floored
to an integer percentage. The base yield is multiplied by
`(100 + 9 * research_progress_percent) / 100`. An established Magnus in the
beneficiary city adds 50% after progression and the existing environment
game-speed percentage. Base yields are Standard-speed amounts. Arithmetic uses
hundredths, truncates after the research, speed and governor stages in that
order, and saturates the final credit to the ledger range.

## Applying the result

Harvesting consumes one charge and all remaining movement, removes the resource,
and preserves the plot's feature. A Builder or Military Engineer using its last charge goes through
the shared unit-removal lifecycle.

Food credits the canonical food bank without upkeep consumption or housing,
amenity or recurring-growth multipliers. It uses the same growth routine as
ordinary upkeep, including its one-citizen-per-credit limit and retained food
overflow. Population changes invoke the religion population callback. Gold
credits the owning player's treasury.

Production credits the existing investment/overflow bank and immediately attempts
the ordinary construction completion callback. Eligible current-item production
modifiers use the existing production-rate query. With a positive bonus, credit
is capped at the greater of the raw grant and the current item's remaining cost,
so a bonus can help finish the current item while raw surplus remains overflow.
No order and continuous orders bank the raw grant. Occupied deployment retains
the investment for later completion. Later selection consumes banked overflow
through the existing production-selection path.

The simulator evaluates the currently selected item. Gathering Storm's
previous-turn construction lock and detailed overflow timing remain outside
this implementation. Existing item-production modifiers retain their documented
simulator coverage. Feature clearing is a separate command with its own coverage.

## Queries and persistence

A rules-dependent observation projects neutral work restrictions for owned units
on their visible plots. Action-space construction then uses borrowed owned player,
unit and city state, disclosed plot resources, installed definitions and the same
eligibility evaluator as command preparation. Hidden resource types and unrelated
neighbor visibility do not enter harvest advertisement. Missing work context
omits harvest choices. No harvest action is validated against hidden truth while
building the action space.

Harvest introduces no random draw. Ordinary completion callbacks retain their
existing behavior. Harvesting adds no Game state field.
The existing rules fingerprint includes harvest metadata, so snapshots require
matching definitions, including harvest permission. The new permission defaults to false when absent
from serialized definitions. The simulator takes it from the current installed unit definition;
upgrading a unit does not inherit this permission from its predecessor. Existing
military maintenance abilities and last-charge survival remain separate.
Older serialized resource definitions deserialize without
harvest metadata and have no harvest action until callers install it.

## Public references

Resource-specific harvest technologies and base yields follow public Civilopedia
entries. Magnus and Māori restrictions follow their public descriptions.
The progression curve and item-overflow cap are independently authored simulator
rules informed by public descriptions, with the timing limits stated above.
Engineer harvesting and one-charge cost follow the public Military Engineer Wiki
ability description; last-charge disappearance follows the Wiki tile-improvement
summary. These are secondary public descriptions, not native parity evidence.

- [Resources](https://www.civilopedia.net/en-US/gathering-storm/concepts/world_2/)
- [Maize](https://www.civilopedia.net/en-US/standard-rules/resources/resource_maize/)
- [Honey](https://www.civilopedia.net/en-US/gathering-storm/resources/resource_honey/)
- [Rice](https://www.civilopedia.net/en-US/gathering-storm/resources/resource_rice/)
- [Cattle](https://www.civilopedia.net/en-US/gathering-storm/resources/resource_cattle/)
- [Sheep](https://www.civilopedia.net/en-US/gathering-storm/resources/resource_sheep/)
- [Celestial Navigation](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_celestial_navigation/)
- [Irrigation](https://www.civilopedia.net/en-US/gathering-storm/technologies/tech_irrigation/)
- [List of resources](https://civilization.fandom.com/wiki/List_of_resources_in_Civ6)
- [Groundbreaker](https://www.civilopedia.net/en-US/rise-and-fall/governors/governor_promotion_resource_manager_groundbreaker/)
- [Māori](https://www.civilopedia.net/en-US/gathering-storm/civilizations/civilization_maori/)
- [Military Engineer](https://civilization.fandom.com/wiki/Military_Engineer_%28Civ6%29)
- [Builder](https://civilization.fandom.com/wiki/Builder_%28Civ6%29)
- [Production overflow](https://civilization.fandom.com/wiki/Production_%28Civ6%29#Production_Overflow)

- [Tile improvements](https://civilization.fandom.com/wiki/Tile_improvement_%28Civ6%29)
- [Public discussion of improved-resource harvest ordering](https://steamcommunity.com/app/289070/discussions/0/591758125124597241/)
- [Movement](https://civilization.fandom.com/wiki/Movement_%28Civ6%29)
- [Public discussion of removal using a separate turn](https://www.reddit.com/r/CivVI/comments/kqtk7u/)
- [Unit actions](https://civilization.fandom.com/wiki/List_of_unit_actions_in_Civ6)
