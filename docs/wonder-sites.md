# Persistent world-wonder sites

This independently authored, approximate Civilization-inspired profile records each
physical wonder footprint in `World.wonder_sites`, keyed by plot. Competing players
can reserve different plots for the same wonder. `ProductionBank` remains the sole
owner of production work; a site stores its city, content key, layout, construction
status and originally admitted feature. Completed `Plot.wonder`/`World.wonders`
entries remain completion indexes, not unfinished reservations.

First selection reserves the plot, removes existing improvements and legal bonus
resources, and clears removable vegetation once. It gives no harvest/chop income
and installs the owner's era road on land without downgrading existing routes.
Luxury resources, known strategic resources, missing bonus-removal technology,
missing feature-clearance technology, Congress clearing bans, protected plots and
fallout reject the entire selection before mutation. Great Person resource reveals
count as known resources. Unknown strategic deposits remain underneath valid sites.
After revelation they connect without an improvement, including while construction
is paused. Removing a physical site removes that coverage.

Switching preserves both footprint and investment. Resuming checks ownership,
fallout, the retained layout and uncompleted world claim, but does not rerun initial
placement prerequisites. Thus a legally consumed Marsh or subsequently lost
adjacent prerequisite cannot strand a valid site. Capture keeps sites and banked
work, clears selected production and requires the new external policy to choose an
order. The new owner still needs the wonder's research prerequisites.

A site prevents other district/wonder placement, tile work, harvesting, feature
clearing, planting, charged infrastructure and National Park creation. Construction
facts expose owned sites and currently visible foreign sites, so observation-based
menus use the same reservations. No native policy or original-game runtime is used.

Race loss removes paused or active losing reservations and preserves the existing
one-time half-investment overflow compensation. Tile loss, razing and permanent
submergence remove the physical footprint and matching order without recreating
cleared material. Temporary flooding retains the site. Completed destruction also
removes completion indexes; existing historical grant claims prevent rebuilding or
replaying one-time grants. Retained Canal plans release only their still-Placed
owned side districts through the shared Canal lifecycle.

## Feature-dependent definitions

Public sources were consulted 2026-11-11. The general [Wonder Wiki](https://civilization.fandom.com/wiki/Wonder_%28Civ6%29)
explicitly identifies Chichen Itza and Mahabodhi Temple as wonders that preserve
features. The installed `WonderEffect::PreserveFeature` declaration owns retention: stock
Chichen Itza declares Rainforest, Mahabodhi declares Woods. A custom-key clone
retains that behavior, and removing the declaration disables it even under the
stock key. The existing initial clearance-technology/Congress admission profile
is retained even for these exceptions.

| Wonder | Initial prerequisite | Persistent feature policy |
| --- | --- | --- |
| [Chichen Itza](https://civilization.fandom.com/wiki/Chichen_Itza_%28Civ6%29) | Rainforest | Retain Rainforest at placement and completion. |
| [Mahabodhi Temple](https://civilization.fandom.com/wiki/Mahabodhi_Temple_%28Civ6%29) | Woods, own adjacent Holy Site and Temple, founded religion | Retain Woods; adjacency/religion are initial placement facts. |
| [Great Bath](https://civilization.fandom.com/wiki/Great_Bath_%28Civ6%29) | Floodplains | Retain the non-clearable Floodplains feature. |
| [Etemenanki](https://civilization.fandom.com/wiki/Etemenanki_%28Civ6%29) | Floodplains or Marsh | Retain Floodplains; remove Marsh once and retain the admitted fact for resume. |
| [Mont St. Michel](https://civilization.fandom.com/wiki/Mont_St._Michel_%28Civ6%29) | Floodplains or Marsh | Retain Floodplains; remove Marsh once and retain the admitted fact for resume. |

The Etemenanki/Mont Marsh policy applies the general removal rule; their individual
pages establish eligible features, not a separately documented vegetation retention
exception. Floodplains remain because this simulator treats them as non-clearable
terrain features. These are explicit simulation choices, not native parity claims.
Custom wonders use ordinary clearing unless their installed definition explicitly
declares `PreserveFeature`; other bespoke retention mechanics remain unsupported.

The [Resource Wiki](https://civilization.fandom.com/wiki/Resource_%28Civ6%29)
establishes no-yield bonus removal, luxury/revealed-strategic exclusion and access
to deposits revealed underneath prior construction. The [Wonder Wiki](https://civilization.fandom.com/wiki/Wonder_%28Civ6%29)
also establishes one-starting-city-per-player, race compensation, placement roads,
nonworkable wonder tiles and irrecoverable completed wonders after razing. This
feature does not claim complete Civ VI mechanics or exact gameplay equivalence.

Legacy handcrafted setup fixtures may describe an ordinary completed SinglePlot
wonder using its board/world indexes alone. Completed wonders whose installed
definition declares the implemented Canals transport capability must additionally
retain a matching Complete physical site and typed Canal layout; missing or
SinglePlot layouts are invalid even in setup fixtures. Runtime completion always
creates physical sites. Snapshot schema/rules identity changes remain coordinated
at the repository boundary.
