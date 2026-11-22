# Rules catalog

The stock ruleset is assembled by [`content::stock_ruleset()`](../src/content.rs) from ordinary research and content definitions, civilization and leader data, and domain rules. `Ruleset::stock()` returns the same owned catalog. Construction needs no I/O or RNG. The CLI's `gs` and `standard` profile names select this catalog.

## Definitions and effects

The catalog contains technologies, civics, unit lines, districts, building chains, improvements, resources, governments, policy cards, wonders, projects and beliefs. It includes the ordinary technology and civic progressions, generated Future Era research and repeatable Future Tech and Future Civic. Use the [research guide](research.md) for prerequisites, boosts and generated layouts.

Look up definitions by stable lowercase keys, such as `rules.units.get("warrior")` or `rules.projects.get("launch_exoplanet_expedition")`. Display names are separate. Unlock requirements belong to the item being unlocked. Research prerequisites require every listed predecessor. Building definitions can also allow one of several prerequisite buildings and exclude alternatives.

Catalog registration and runtime support are separate. A registered unique unit supplies the capabilities and hooks in its installed definition. A registered leader or Great Person can have partial effects. A familiar name alone provides no guarantee that every official bonus, placement restriction or special action is available. See the [gameplay guides](README.md#gameplay) for major supported behaviors.

## Civilizations and leaders

Use `--list-civilizations` and `--list-leaders` to look up current keys, compatible pairings and declared coverage. The listings report declared entries and catalog notes. They do not measure completeness. The library stores selections as a civilization and leader key pair and validates compatibility before setup.

Stock unique units, buildings, districts and improvements can replace ordinary items. Consumers check replacement families for requirements such as building chains, district counts and specialist infrastructure. The installed replacement supplies the stats, effects and capabilities. Some identities also have executable terrain, founding, research, government, combat, culture, trade or diplomacy abilities. See the [civilization implementation](../src/civilization.rs) and its [domain modules](../src/civilization/) for exact trigger and eligibility conditions.

## Customize the rules

Construct the stock rules, edit its owned definitions, then share it with `Arc` to set up games. The [definition schema](../src/rules.rs) describes costs, prerequisite fields and effect declarations. Use the types and units in the [library API](api-contract.md#ids-and-units). Adjust definitions themselves when changing a policy's eligibility, a building's specialist capacity, or a wonder's recurring effects. Keep references valid when removing definitions.

Custom definitions must pass rules and game admission. Some effects have a bounded set of supported recipients or operations. Use the [modifier guidance](design.md#queries-and-modifiers) and existing definitions as examples. A snapshot fingerprints the installed rules and mechanics. Retain the rules and build used to write it.
