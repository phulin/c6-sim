use crate::{
    civilization::{self, ContentKind},
    geography::{self, NaturalWonder},
    ids::PlotId,
    model::{District, Feature, Game, Plot, Terrain},
    modifier::DistrictAdjacencyYieldModifier,
    production::district_operational,
    rules::{DistrictAdjacencySource, DistrictDef, ResourceAcquisition, ResourceClass, Ruleset},
    yields::Yields,
};

/// Matched ordinary sources reused by existing civilization abilities that replace a bonus.
#[derive(Clone, Copy, Default)]
pub(crate) struct OrdinaryAdjacency {
    pub amount: i32,
    pub contribution: i32,
    pub districts: i32,
    pub district_amount: i32,
    pub rainforests: i32,
    pub rainforest_amount: i32,
}

struct Neighbor<'a> {
    plot: &'a Plot,
    district: Option<&'a District>,
    natural_wonder: Option<NaturalWonder>,
}

impl Neighbor<'_> {
    fn has_feature(&self, feature: Feature) -> bool {
        self.natural_wonder.is_none() && self.plot.feature == Some(feature)
    }
}

pub(super) fn ordinary_adjacency<'a>(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    definition: &DistrictDef,
    district: Option<&District>,
    pantheon_modifiers: impl Iterator<Item = &'a DistrictAdjacencyYieldModifier>,
) -> (OrdinaryAdjacency, Yields) {
    use DistrictAdjacencySource::*;
    let mut neighbor_ids = [PlotId(0); 6];
    let adjacent = game.board.neighbors_into(plot, &mut neighbor_ids);
    let mut resolved = [const { None }; 6];
    for (neighbor, &id) in resolved.iter_mut().zip(adjacent) {
        let Some(tile) = game.board.get(id) else {
            continue;
        };
        *neighbor = Some(Neighbor {
            plot: tile,
            district: tile
                .district
                .and_then(|id| game.districts.get(id))
                .filter(|d| district_operational(d)),
            natural_wonder: geography::natural_wonder_at(game, id).map(|(_, kind)| kind),
        });
    }
    let neighbors = || resolved[..adjacent.len()].iter().flatten();
    let mut out = OrdinaryAdjacency {
        districts: neighbors().filter(|n| n.district.is_some()).count() as i32,
        rainforests: neighbors()
            .filter(|n| n.has_feature(crate::model::Feature::Rainforest))
            .count() as i32,
        ..OrdinaryAdjacency::default()
    };
    let owner = game.board.get(plot).and_then(|tile| tile.owner);
    let ordinary_districts = if rules.id == crate::content::STOCK_RULESET_ID {
        let owner = district
            .and_then(|district| game.cities.get(district.city))
            .map(|city| city.owner)
            .or(owner);
        neighbors()
            .filter_map(|neighbor| game.cities.get(neighbor.district?.city))
            .filter(|city| Some(city.owner) == owner)
            .count() as i32
    } else {
        out.districts
    };
    for rule in &definition.adjacency_rules {
        let matches = match &rule.source {
            River => i32::from(game.board.has_river(plot)),
            District => ordinary_districts,
            Feature(crate::model::Feature::Rainforest) => out.rainforests,
            source => neighbors()
                .filter(|n| match source {
                    Mountain => n
                        .natural_wonder
                        .map_or(n.plot.terrain == Terrain::Mountain, |kind| {
                            geography::natural_wonder_mountain_adjacency(kind)
                        }),
                    Feature(feature) => n.has_feature(*feature),
                    NaturalWonder => n.natural_wonder.is_some(),
                    NaturalWonderKind(kind) => n.natural_wonder == Some(*kind),
                    WorldWonder => n.plot.wonder.is_some(),
                    DistrictFamily(family) => n.district.is_some_and(|d| {
                        civilization::is_kind(rules, ContentKind::District, &d.kind, family)
                    }),
                    Improvement(kind) => n
                        .plot
                        .improvement
                        .as_ref()
                        .is_some_and(|i| !i.pillaged && &i.kind == kind),
                    StrategicResource | CoastalResource => {
                        n.plot.resource.as_deref().is_some_and(|key| {
                            rules.resources.get(key).is_some_and(|resource| {
                                resource.acquisition == ResourceAcquisition::Map
                                    && match source {
                                        StrategicResource => {
                                            resource.class == ResourceClass::Strategic
                                        }
                                        _ => {
                                            n.plot.terrain == Terrain::Coast
                                                && resource.valid_terrains.contains(&Terrain::Coast)
                                        }
                                    }
                                    && owner.map_or(resource.reveal_technology.is_none(), |actor| {
                                        crate::resources::resource_revealed(rules, game, actor, key)
                                    })
                            })
                        })
                    }
                    River | District => unreachable!(),
                })
                .count() as i32,
        };
        let amount = (matches / i32::from(rule.per.get())).saturating_mul(rule.percent);
        out.amount = out.amount.saturating_add(amount);
        match rule.source {
            District => out.district_amount = out.district_amount.saturating_add(amount),
            Feature(crate::model::Feature::Rainforest) => {
                out.rainforest_amount = out.rainforest_amount.saturating_add(amount);
            }
            _ => {}
        }
    }
    // A source such as the Government Plaza contributes in addition to its usual district count.
    out.contribution = neighbors()
        .filter_map(|n| rules.districts.get(n.district?.kind.as_str()))
        .map(|d| d.adjacency_contribution_percent)
        .fold(0, i32::saturating_add);
    let pantheon_yields = pantheon_modifiers
        .map(|modifier| modifier.contribution(neighbors().map(|neighbor| neighbor.plot)))
        .fold(Yields::ZERO, |total, amount| total + amount);
    (out, pantheon_yields)
}
