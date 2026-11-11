//! Independently authored approximate clearing profile; see docs/feature-removal.md.
use crate::model::{Feature, Player};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Removal {
    pub technology: &'static str,
    pub food: i32,
    pub production: i32,
}

pub(crate) fn definition(feature: Feature) -> Option<Removal> {
    Some(match feature {
        Feature::Woods => Removal {
            technology: "mining",
            food: 0,
            production: 2000,
        },
        Feature::Rainforest => Removal {
            technology: "bronze_working",
            food: 1000,
            production: 1000,
        },
        Feature::Marsh => Removal {
            technology: "irrigation",
            food: 2000,
            production: 0,
        },
        _ => return None,
    })
}

pub(crate) fn assess(player: &Player, feature: Feature) -> Result<Removal, &'static str> {
    let removal = definition(feature).ok_or("feature removal unsupported")?;
    if !player.technologies.contains(removal.technology) {
        return Err("feature removal technology missing");
    }
    Ok(removal)
}
