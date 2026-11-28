//! Gathering Storm start bias tiers as documented by Zigzagzigal's civilization guide.
//! https://steamcommunity.com/sharedfiles/filedetails/?id=2544889936
use crate::model::ResourceKind;
use crate::{
    civilization::{StartBias, StartBiasTier, TieredStartBias},
    model::{Feature, Terrain},
};

pub(super) fn civilization(id: &str) -> Vec<TieredStartBias> {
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
        "australia" => {
            add(Two, Coast);
            for key in [
                ResourceKind::Cattle,
                ResourceKind::Horses,
                ResourceKind::Sheep,
            ] {
                add(Five, StartBias::Resource(key));
            }
        }
        "babylon" | "france" | "khmer" | "sumeria" => add(Three, River),
        "brazil" => add(Two, StartBias::Feature(Feature::Rainforest)),
        "canada" => {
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
        "egypt" => {
            add(Two, StartBias::Feature(Feature::Floodplains));
            add(Five, River);
        }
        "england" => {
            add(Three, Coast);
            for key in [ResourceKind::Coal, ResourceKind::Iron] {
                add(Five, StartBias::Resource(key));
            }
        }
        "ethiopia" | "greece" | "korea" => {
            let tier = if id == "ethiopia" { Two } else { Three };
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
        "gaul" => {
            for key in mine_resources.into_iter().chain([ResourceKind::Iron]) {
                add(Two, StartBias::Resource(key));
            }
        }
        "germany" => add(Five, River),
        "hungary" => {
            add(Three, River);
            add(Five, StartBias::Feature(Feature::Geothermal));
        }
        // Our board represents all mountain climates with one terrain.
        "inca" => add(Two, terrain(Mountain)),
        "mapuche" => add(Three, terrain(Mountain)),
        "indonesia" | "phoenicia" => add(Two, Coast),
        "japan" => add(Three, Coast),
        "kongo" => {
            add(Two, StartBias::Feature(Feature::Woods));
            add(Two, StartBias::Feature(Feature::Rainforest));
        }
        "mali" | "nubia" => {
            add(if id == "mali" { One } else { Two }, terrain(Desert));
            for key in mine_resources
                .into_iter()
                .chain([
                    ResourceKind::Aluminum,
                    ResourceKind::Coal,
                    ResourceKind::Iron,
                    ResourceKind::Niter,
                ])
                .chain((id == "nubia").then_some(ResourceKind::Uranium))
            {
                add(Five, StartBias::Resource(key));
            }
        }
        "maya" => {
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
        "mongolia" => add(Two, StartBias::Resource(ResourceKind::Horses)),
        "netherlands" => {
            add(Two, River);
            add(Four, Coast);
        }
        "norway" => {
            add(Three, Coast);
            add(Five, StartBias::Feature(Feature::Woods));
        }
        "ottoman" => add(Five, StartBias::Resource(ResourceKind::Niter)),
        "portugal" => add(One, Coast),
        "russia" => add(Two, terrain(Tundra)),
        "scythia" => {
            add(Two, StartBias::Resource(ResourceKind::Horses));
            add(Five, flat(Grassland));
            add(Five, flat(Plains));
        }
        "spain" => add(Three, StartBias::Feature(Feature::Geothermal)),
        "vietnam" => {
            for feature in [Feature::Marsh, Feature::Rainforest, Feature::Woods] {
                add(One, StartBias::Feature(feature));
            }
        }
        _ => {}
    }
    biases
}
