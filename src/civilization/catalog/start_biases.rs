//! Gathering Storm start bias tiers as documented by Zigzagzigal's civilization guide.
//! https://steamcommunity.com/sharedfiles/filedetails/?id=2544889936
use crate::model::ResourceKind;
use crate::rules::CivilizationKind;
use crate::{
    civilization::{StartBias, StartBiasTier, TieredStartBias},
    model::{Feature, Terrain},
};

pub(super) fn civilization(id: CivilizationKind) -> Vec<TieredStartBias> {
    use StartBias::{Coast, River};
    use StartBiasTier::*;
    use Terrain::*;

    let mut biases = Vec::new();
    let mut add = |tier, target| biases.push(TieredStartBias { tier, target });
    let terrain = |terrain| StartBias::Terrain {
        terrain,
        hills: None,
    };
    let flat = |terrain| StartBias::Terrain {
        terrain,
        hills: Some(false),
    };
    let hill_terrains = [Desert, Grassland, Plains, Tundra];
    let mine_resources = [
        ResourceKind::Copper,
        ResourceKind::Diamonds,
        ResourceKind::Jade,
        ResourceKind::Mercury,
        ResourceKind::Salt,
        ResourceKind::Silver,
    ];

    match id {
        CivilizationKind::Australia => {
            add(Two, Coast);
            for key in [
                ResourceKind::Cattle,
                ResourceKind::Horses,
                ResourceKind::Sheep,
            ] {
                add(Five, StartBias::Resource(key));
            }
        }
        CivilizationKind::Babylon
        | CivilizationKind::France
        | CivilizationKind::Khmer
        | CivilizationKind::Sumeria => add(Three, River),
        CivilizationKind::Brazil => add(Two, StartBias::Feature(Feature::Rainforest)),
        CivilizationKind::Canada => {
            // Stock setup shuffles one entry for each terrain row.
            for (tier, terrain) in [(One, Tundra), (Five, Snow)] {
                for hills in [false, true] {
                    add(
                        tier,
                        StartBias::Terrain {
                            terrain,
                            hills: Some(hills),
                        },
                    );
                }
            }
        }
        CivilizationKind::Egypt => {
            add(Two, StartBias::Feature(Feature::Floodplains));
            add(Five, River);
        }
        CivilizationKind::England => {
            add(Three, Coast);
            for key in [ResourceKind::Coal, ResourceKind::Iron] {
                add(Five, StartBias::Resource(key));
            }
        }
        CivilizationKind::Ethiopia | CivilizationKind::Greece | CivilizationKind::Korea => {
            let tier = if id == CivilizationKind::Ethiopia {
                Two
            } else {
                Three
            };
            for terrain in hill_terrains {
                add(
                    tier,
                    StartBias::Terrain {
                        terrain,
                        hills: Some(true),
                    },
                );
            }
        }
        CivilizationKind::Gaul => {
            for key in mine_resources.into_iter().chain([ResourceKind::Iron]) {
                add(Two, StartBias::Resource(key));
            }
        }
        CivilizationKind::Germany => add(Five, River),
        CivilizationKind::Hungary => {
            add(Three, River);
            add(Five, StartBias::Feature(Feature::Geothermal));
        }
        // Our board represents all mountain climates with one terrain.
        CivilizationKind::Inca => add(Two, terrain(Mountain)),
        CivilizationKind::Mapuche => add(Three, terrain(Mountain)),
        CivilizationKind::Indonesia | CivilizationKind::Phoenicia => add(Two, Coast),
        CivilizationKind::Japan => add(Three, Coast),
        CivilizationKind::Kongo => {
            add(Two, StartBias::Feature(Feature::Woods));
            add(Two, StartBias::Feature(Feature::Rainforest));
        }
        CivilizationKind::Mali | CivilizationKind::Nubia => {
            add(
                if id == CivilizationKind::Mali {
                    One
                } else {
                    Two
                },
                terrain(Desert),
            );
            for key in mine_resources
                .into_iter()
                .chain([
                    ResourceKind::Aluminum,
                    ResourceKind::Coal,
                    ResourceKind::Iron,
                    ResourceKind::Niter,
                ])
                .chain((id == CivilizationKind::Nubia).then_some(ResourceKind::Uranium))
            {
                add(Five, StartBias::Resource(key));
            }
        }
        CivilizationKind::Maya => {
            for kind in [Grassland, Plains] {
                add(One, terrain(kind));
            }
            for key in [
                ResourceKind::Citrus,
                ResourceKind::Coffee,
                ResourceKind::Cocoa,
                ResourceKind::Cotton,
                ResourceKind::Dyes,
                ResourceKind::Incense,
                ResourceKind::Olives,
                ResourceKind::Silk,
                ResourceKind::Spices,
                ResourceKind::Sugar,
                ResourceKind::Tea,
                ResourceKind::Tobacco,
                ResourceKind::Wine,
            ] {
                add(Two, StartBias::Resource(key));
            }
            for kind in [Desert, Snow, Tundra] {
                add(Three, terrain(kind));
            }
        }
        CivilizationKind::Mongolia => add(Two, StartBias::Resource(ResourceKind::Horses)),
        CivilizationKind::Netherlands => {
            add(Two, River);
            add(Four, Coast);
        }
        CivilizationKind::Norway => {
            add(Three, Coast);
            add(Five, StartBias::Feature(Feature::Woods));
        }
        CivilizationKind::Ottoman => add(Five, StartBias::Resource(ResourceKind::Niter)),
        CivilizationKind::Portugal => add(One, Coast),
        CivilizationKind::Russia => add(Two, terrain(Tundra)),
        CivilizationKind::Scythia => {
            add(Two, StartBias::Resource(ResourceKind::Horses));
            add(Five, flat(Grassland));
            add(Five, flat(Plains));
        }
        CivilizationKind::Spain => add(Three, StartBias::Feature(Feature::Geothermal)),
        CivilizationKind::Vietnam => {
            for feature in [Feature::Marsh, Feature::Rainforest, Feature::Woods] {
                add(One, StartBias::Feature(feature));
            }
        }
        _ => {}
    }
    biases
}
