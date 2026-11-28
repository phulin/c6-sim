use crate::model::DistrictKind;
use crate::{
    civilization::{self, ContentKind},
    geography::{self, NaturalWonder},
    ids::{PlayerId, PlotId},
    model::{District, Feature, Game, Plot, Terrain},
    modifier::DistrictAdjacencyYieldModifier,
    production::{district_completed, district_operational},
    rules::{
        DistrictAdjacencySource, DistrictDef, ResourceAcquisition, ResourceClass, ResourceDef,
        Ruleset,
    },
    yields::Yields,
};

/// Matched ordinary sources reused by existing civilization abilities that replace a bonus.
#[derive(Clone, Copy, Default)]
pub(crate) struct OrdinaryAdjacency {
    pub amount: i32,
    pub contribution: i32,
    /// Eligible neighbors for Meiji Restoration and Lithuanian Union.
    pub districts_for_major_bonus: i32,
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

    fn operating_district(&self) -> Option<&District> {
        self.district
            .filter(|district| district_operational(district))
    }

    fn revealed_map_resource<'a>(
        &self,
        rules: &'a Ruleset,
        game: &Game,
        owner: Option<PlayerId>,
    ) -> Option<&'a ResourceDef> {
        let key = self.plot.resource.as_deref()?;
        rules.resources.get(key).filter(|resource| {
            resource.acquisition == ResourceAcquisition::Map
                && owner.map_or(resource.reveal_technology.is_none(), |actor| {
                    crate::resources::resource_revealed(rules, game, actor, key)
                })
        })
    }
}

pub(super) fn ordinary_adjacency<'a>(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    kind: DistrictKind,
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
            district: tile.district.and_then(|id| game.districts.get(id)),
            natural_wonder: geography::natural_wonder_at(game, id).map(|(_, kind)| kind),
        });
    }
    let neighbors = || resolved[..adjacent.len()].iter().flatten();
    let owner = game.board.get(plot).and_then(|tile| tile.owner);
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let receiving_owner = district
        .and_then(|district| game.cities.get(district.city))
        .map(|city| city.owner)
        .or(owner);
    let (ordinary_districts, districts_for_major_bonus) = if stock {
        neighbors()
            .filter_map(|neighbor| neighbor.district)
            .filter(|neighbor| {
                district_completed(neighbor)
                    && game
                        .cities
                        .get(neighbor.city)
                        .is_some_and(|city| Some(city.owner) == receiving_owner)
            })
            .fold((0, 0), |(operating, complete), district| {
                (operating + i32::from(!district.pillaged), complete + 1)
            })
    } else {
        let districts = neighbors()
            .filter(|n| n.operating_district().is_some())
            .count() as i32;
        (districts, districts)
    };
    let mut out = OrdinaryAdjacency {
        districts_for_major_bonus,
        rainforests: neighbors()
            .filter(|n| n.has_feature(crate::model::Feature::Rainforest))
            .count() as i32,
        ..OrdinaryAdjacency::default()
    };
    // The Hansa inherits the ordinary pair but uses its own infrastructure and resource rows.
    let stock_hansa = stock && kind == DistrictKind::Hansa;
    for rule in definition
        .adjacency_rules
        .iter()
        .filter(|rule| !stock_hansa || rule.source == District)
    {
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
                    DistrictFamily(family) => n.operating_district().is_some_and(|d| {
                        civilization::is_kind(
                            rules,
                            ContentKind::District,
                            d.kind.as_str(),
                            family.as_str(),
                        )
                    }),
                    Improvement(kind) => n
                        .plot
                        .improvement
                        .as_ref()
                        .is_some_and(|i| !i.pillaged && &i.kind == kind),
                    StrategicResource | CoastalResource => n
                        .revealed_map_resource(rules, game, owner)
                        .is_some_and(|resource| {
                            if matches!(source, StrategicResource) {
                                resource.class == ResourceClass::Strategic
                            } else {
                                n.plot.terrain == Terrain::Coast
                                    && resource.valid_terrains.contains(&Terrain::Coast)
                            }
                        }),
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
    if stock_hansa {
        for neighbor in neighbors() {
            if neighbor.operating_district().is_some_and(|district| {
                matches!(
                    district.kind,
                    DistrictKind::CommercialHub
                        | DistrictKind::Aqueduct
                        | DistrictKind::Dam
                        | DistrictKind::Canal
                )
            }) {
                out.amount = out.amount.saturating_add(200);
            }
            if neighbor
                .revealed_map_resource(rules, game, receiving_owner)
                .is_some()
            {
                out.amount = out.amount.saturating_add(100);
            }
        }
    }
    // A source such as the Government Plaza contributes in addition to its usual district count.
    out.contribution = neighbors()
        .filter_map(|n| rules.districts.get(n.operating_district()?.kind))
        .map(|d| d.adjacency_contribution_percent)
        .fold(0, i32::saturating_add);
    let pantheon_yields = pantheon_modifiers
        .map(|modifier| modifier.contribution(neighbors().map(|neighbor| neighbor.plot)))
        .fold(Yields::ZERO, |total, amount| total + amount);
    (out, pantheon_yields)
}
