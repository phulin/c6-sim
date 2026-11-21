use crate::{
    hex::Board,
    ids::PlotId,
    model::Plot,
    rules::{ResourceClass, ResourceDef, Ruleset},
    yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// Controls the quality of major civilizations' starting neighborhoods.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartPosition {
    #[default]
    Standard,
    Balanced,
    Legendary,
}

impl FromStr for StartPosition {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "standard" => Ok(Self::Standard),
            "balanced" => Ok(Self::Balanced),
            "legendary" => Ok(Self::Legendary),
            _ => Err("start position must be standard, balanced, or legendary"),
        }
    }
}

impl StartPosition {
    pub(super) fn is_standard(&self) -> bool {
        *self == Self::Standard
    }

    pub(super) fn enrich(
        self,
        board: &mut Board,
        rules: &Ruleset,
        starts: &[PlotId],
        deposit_limit: usize,
    ) {
        if self.is_standard() {
            return;
        }
        for &start in starts {
            // The existing setup guarantees flat, clear Grassland in this ring.
            // Rotate the priority using the seeded start ID without drawing RNG.
            let mut ring = board.neighbors(start);
            let offset = start.0 as usize % ring.len();
            ring.rotate_left(offset);
            add_hills(board, rules, &ring, 2);
            add_food(board, rules, &ring, 1, deposit_limit);
            if self == Self::Legendary {
                add_hills(board, rules, &ring, 4);
                add_food(board, rules, &ring, 2, deposit_limit + 1);
            }
        }
    }
}

fn deposit<'a>(rules: &'a Ruleset, plot: &Plot) -> Option<&'a ResourceDef> {
    plot.resource
        .as_ref()
        .and_then(|key| rules.resources.get(key))
}

fn visible_resource_yields(resource: Option<&ResourceDef>) -> Yields {
    resource
        .filter(|def| def.reveal_technology.is_none())
        .map_or(Yields::ZERO, |def| def.yields)
}

fn add_hills(board: &mut Board, rules: &Ruleset, ring: &[PlotId], target: usize) {
    let productive = ring
        .iter()
        .filter(|&&id| {
            let plot = board.get(id).unwrap();
            let bonus = visible_resource_yields(deposit(rules, plot)).production;
            bonus >= if plot.hills { 0 } else { 100 }
        })
        .count();
    let mut needed = target.saturating_sub(productive);
    for &id in ring {
        if needed == 0 {
            break;
        }
        let plot = board.get_mut(id).unwrap();
        let resource = deposit(rules, plot);
        if plot.hills || !(0..100).contains(&visible_resource_yields(resource).production) {
            continue;
        }
        plot.hills = true;
        if resource.is_some_and(|def| !def.can_generate_on(plot)) {
            plot.hills = false;
            continue;
        }
        needed -= 1;
    }
}

fn add_food(board: &mut Board, rules: &Ruleset, ring: &[PlotId], target: usize, limit: usize) {
    let mut occupied = 0;
    let mut food_rich = 0;
    for &id in ring {
        let plot = board.get(id).unwrap();
        occupied += usize::from(plot.resource.is_some());
        food_rich += usize::from(visible_resource_yields(deposit(rules, plot)).food >= 100);
    }
    let mut needed = target
        .saturating_sub(food_rich)
        .min(limit.saturating_sub(occupied));
    for &id in ring {
        if needed == 0 {
            break;
        }
        let plot = board.get_mut(id).unwrap();
        if plot.resource.is_some() {
            continue;
        }
        let eligible: Vec<_> = rules
            .resources
            .iter()
            .filter(|(_, def)| {
                def.class == ResourceClass::Bonus
                    && def.reveal_technology.is_none()
                    && def.yields.food >= 100
                    && def.yields.production >= 0
                    && def.can_generate_on(plot)
            })
            .map(|(key, _)| key)
            .collect();
        if !eligible.is_empty() {
            plot.resource = Some(eligible[id.0 as usize % eligible.len()].clone());
            needed -= 1;
        }
    }
}
