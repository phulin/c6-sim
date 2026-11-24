//! Gathering Storm start bias tiers as documented by Zigzagzigal's civilization guide.
//! https://steamcommunity.com/sharedfiles/filedetails/?id=2544889936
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
    let mine_resources = ["copper", "diamonds", "jade", "mercury", "salt", "silver"];

    match id {
        "australia" => {
            add(Two, Coast);
            for key in ["cattle", "horses", "sheep"] {
                add(Five, StartBias::Resource(key.into()));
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
            for key in ["coal", "iron"] {
                add(Five, StartBias::Resource(key.into()));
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
            for key in mine_resources.into_iter().chain(["iron"]) {
                add(Two, StartBias::Resource(key.into()));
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
                .chain(["aluminum", "coal", "iron", "niter"])
                .chain((id == "nubia").then_some("uranium"))
            {
                add(Five, StartBias::Resource(key.into()));
            }
        }
        "maya" => {
            for kind in [Grassland, Plains] {
                add(One, terrain(kind));
            }
            for key in [
                "citrus", "coffee", "cocoa", "cotton", "dyes", "incense", "olives", "silk",
                "spices", "sugar", "tea", "tobacco", "wine",
            ] {
                add(Two, StartBias::Resource(key.into()));
            }
            for kind in [Desert, Snow, Tundra] {
                add(Three, terrain(kind));
            }
        }
        "mongolia" => add(Two, StartBias::Resource("horses".into())),
        "netherlands" => {
            add(Two, River);
            add(Four, Coast);
        }
        "norway" => {
            add(Three, Coast);
            add(Five, StartBias::Feature(Feature::Woods));
        }
        "ottoman" => add(Five, StartBias::Resource("niter".into())),
        "portugal" => add(One, Coast),
        "russia" => add(Two, terrain(Tundra)),
        "scythia" => {
            add(Two, StartBias::Resource("horses".into()));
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
