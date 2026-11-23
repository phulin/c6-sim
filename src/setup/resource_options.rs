use crate::{
    ids::Id,
    model::{Feature, Plot, Terrain},
    resources::{ResourceTypeId, ResourceTypeNames},
    rng::Rng,
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::{str::FromStr, sync::Arc};

/// Controls the density of ordinary map resources during setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Resources {
    Sparse,
    #[default]
    Standard,
    Abundant,
    Random,
}

impl Resources {
    pub(super) fn is_standard(&self) -> bool {
        *self == Self::Standard
    }
}

impl FromStr for Resources {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "sparse" => Ok(Self::Sparse),
            "standard" => Ok(Self::Standard),
            "abundant" => Ok(Self::Abundant),
            "random" => Ok(Self::Random),
            _ => Err("resources must be sparse, standard, abundant, or random"),
        }
    }
}

const SPARSE_CHANCE: u32 = 10;
const STANDARD_CHANCE: u32 = 19;
const ABUNDANT_CHANCE: u32 = 28;

pub(super) struct ResourceDistribution {
    chance: u32,
    extra: Rng,
}

impl ResourceDistribution {
    pub(super) fn new(setting: Resources, map: &Rng) -> Self {
        // Derive a map substream for the setting and any additional placements.
        let mut extra = Rng::new(map.state ^ u64::from_be_bytes(*b"resource"));
        // Keep the following draws identical when Random resolves to Abundant.
        let choice = extra.below(3).unwrap() as usize;
        let chance = match setting {
            Resources::Sparse => SPARSE_CHANCE,
            Resources::Standard => STANDARD_CHANCE,
            Resources::Abundant => ABUNDANT_CHANCE,
            Resources::Random => [SPARSE_CHANCE, STANDARD_CHANCE, ABUNDANT_CHANCE][choice],
        };
        Self { chance, extra }
    }

    pub(super) fn start_deposit_limit(&self) -> usize {
        match self.chance {
            SPARSE_CHANCE => 1,
            STANDARD_CHANCE => 2,
            ABUNDANT_CHANCE => 3,
            _ => unreachable!("unknown resource generation chance"),
        }
    }

    pub(super) fn place(
        &mut self,
        plot: &mut Plot,
        rules: &Ruleset,
        names: &Arc<ResourceTypeNames>,
        map: &mut Rng,
    ) {
        if plot.terrain == Terrain::Mountain || plot.feature == Some(Feature::Ice) {
            return;
        }
        let roll = map.below(100).unwrap();
        let choice_rng = if roll < STANDARD_CHANCE {
            // Preserve the Standard draws even when Sparse discards a deposit.
            map
        } else if roll < self.chance {
            &mut self.extra
        } else {
            return;
        };
        let options: Vec<_> = rules
            .resources
            .values()
            .enumerate()
            .filter(|(_, resource)| resource.can_generate_on(plot))
            .map(|(index, _)| ResourceTypeId::from_index(index))
            .collect();
        if let Some(index) = choice_rng.below(options.len() as u32)
            && roll < self.chance
        {
            plot.resource = Some(names.kind(options[index as usize]));
        }
    }
}
