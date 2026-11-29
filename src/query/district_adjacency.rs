use crate::model::DistrictKind;
use crate::{
    civilization::{self},
    geography::{self, NaturalWonder},
    ids::{PlayerId, PlotId},
    model::{District, Feature, Game, ImprovementKind, ResourceKind, Terrain},
    modifier::DistrictAdjacencyYieldModifier,
    production::district_completed,
    rules::{
        DistrictAdjacencySource, DistrictDef, ResourceAcquisition, ResourceClass, ResourceDef,
        Ruleset,
    },
    yields::Yields,
};
use std::cell::LazyCell;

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

#[derive(Clone, Copy, Default)]
struct NeighborSources {
    mountain: bool,
    feature: Option<Feature>,
    natural_wonder: Option<NaturalWonder>,
    world_wonder: bool,
    district: Option<DistrictKind>,
    improvement: Option<ImprovementKind>,
    strategic_resource: bool,
    coastal_resource: bool,
}

fn revealed_map_resource<'a>(
    rules: &'a Ruleset,
    game: &Game,
    owner: Option<PlayerId>,
    key: ResourceKind,
) -> Option<&'a ResourceDef> {
    rules.resources.get(key).filter(|resource| {
        resource.acquisition == ResourceAcquisition::Map
            && (resource.reveal_technology.is_none()
                || owner.is_some_and(|actor| {
                    crate::resources::resource_revealed(rules, game, actor, key)
                }))
    })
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
    use crate::model::Feature::Rainforest;
    use DistrictAdjacencySource::*;

    // The Hansa inherits the ordinary pair but uses its own infrastructure and resource rows.
    let hansa = kind == DistrictKind::Hansa;
    let adjacency_rules = definition
        .adjacency_rules
        .iter()
        .filter(|rule| !hansa || rule.source == District);
    let needs_wonder = adjacency_rules.clone().any(|rule| {
        matches!(
            rule.source,
            Mountain | NaturalWonder | NaturalWonderKind(_) | Feature(_)
        )
    });
    let needs_resource = hansa
        || adjacency_rules
            .clone()
            .any(|rule| matches!(rule.source, StrategicResource | CoastalResource));
    let owner = game.board.get(plot).and_then(|tile| tile.owner);
    let receiving_owner = district
        .and_then(|district| game.cities.get(district.city))
        .map(|city| city.owner)
        .or(owner);

    let mut neighbor_ids = [PlotId(0); 6];
    let adjacent = game.board.neighbors_into(plot, &mut neighbor_ids);
    let mut sources = [NeighborSources::default(); 6];
    let mut out = OrdinaryAdjacency::default();
    let mut ordinary_districts = 0;
    let mut hansa_bonus = 0;
    for (source, &id) in sources.iter_mut().zip(adjacent) {
        let Some(tile) = game.board.get(id) else {
            continue;
        };
        if let Some(district) = tile
            .district
            .and_then(|id| game.districts.get(id))
            .filter(|district| district_completed(district))
        {
            if game
                .cities
                .get(district.city)
                .is_some_and(|city| Some(city.owner) == receiving_owner)
            {
                out.districts_for_major_bonus += 1;
                ordinary_districts += i32::from(!district.pillaged);
            }
            if !district.pillaged {
                source.district = Some(district.kind);
                if let Some(definition) = rules.districts.get(district.kind) {
                    // A source such as the Government Plaza also contributes its own percentage.
                    out.contribution = out
                        .contribution
                        .saturating_add(definition.adjacency_contribution_percent);
                }
                if hansa
                    && matches!(
                        district.kind,
                        DistrictKind::CommercialHub
                            | DistrictKind::Aqueduct
                            | DistrictKind::Dam
                            | DistrictKind::Canal
                    )
                {
                    hansa_bonus += 200;
                }
            }
        }
        let wonder = if needs_wonder || tile.feature == Some(Rainforest) {
            geography::natural_wonder_at(game, id).map(|(_, kind)| kind)
        } else {
            None
        };
        source.natural_wonder = wonder;
        source.feature = if wonder.is_none() { tile.feature } else { None };
        out.rainforests += i32::from(source.feature == Some(Rainforest));
        source.mountain = wonder.map_or(tile.terrain == Terrain::Mountain, |kind| {
            geography::natural_wonder_mountain_adjacency(kind)
        });
        source.world_wonder = tile.wonder.is_some();
        source.improvement = tile
            .improvement
            .as_ref()
            .filter(|i| !i.pillaged)
            .map(|i| i.kind);
        if needs_resource
            && let Some(key) = tile.resource
            && let Some(resource) = revealed_map_resource(
                rules,
                game,
                if hansa { receiving_owner } else { owner },
                key,
            )
        {
            if hansa {
                hansa_bonus += 100;
            } else {
                source.strategic_resource = resource.class == ResourceClass::Strategic;
                source.coastal_resource = tile.terrain == Terrain::Coast
                    && resource.valid_terrains.contains(&Terrain::Coast);
            }
        }
    }

    // Rule percentages can have either sign, so apply each rule in definition order.
    let sources = &sources[..adjacent.len()];
    let river = LazyCell::new(|| i32::from(game.plot_has_river(plot)));
    for rule in adjacency_rules {
        let matches = match rule.source {
            River => *river,
            District => ordinary_districts,
            Feature(Rainforest) => out.rainforests,
            Mountain => sources.iter().filter(|n| n.mountain).count() as i32,
            Feature(feature) => sources
                .iter()
                .filter(|n| n.feature == Some(feature))
                .count() as i32,
            NaturalWonder => sources
                .iter()
                .filter(|n| n.natural_wonder.is_some())
                .count() as i32,
            NaturalWonderKind(kind) => sources
                .iter()
                .filter(|n| n.natural_wonder == Some(kind))
                .count() as i32,
            WorldWonder => sources.iter().filter(|n| n.world_wonder).count() as i32,
            DistrictFamily(family) => sources
                .iter()
                .filter(|n| {
                    n.district
                        .is_some_and(|kind| civilization::is_district(rules, kind, family))
                })
                .count() as i32,
            Improvement(kind) => sources
                .iter()
                .filter(|n| n.improvement == Some(kind))
                .count() as i32,
            StrategicResource => sources.iter().filter(|n| n.strategic_resource).count() as i32,
            CoastalResource => sources.iter().filter(|n| n.coastal_resource).count() as i32,
        };
        let amount = (matches / i32::from(rule.per.get())).saturating_mul(rule.percent);
        out.amount = out.amount.saturating_add(amount);
        match rule.source {
            District => out.district_amount = out.district_amount.saturating_add(amount),
            Feature(Rainforest) => {
                out.rainforest_amount = out.rainforest_amount.saturating_add(amount);
            }
            _ => {}
        }
    }
    // The Hansa's additional awards are all positive and follow the ordinary rules.
    out.amount = out.amount.saturating_add(hansa_bonus);
    let pantheon_yields = pantheon_modifiers
        .map(|modifier| modifier.contribution(adjacent.iter().filter_map(|&id| game.board.get(id))))
        .fold(Yields::ZERO, |total, amount| total + amount);
    (out, pantheon_yields)
}
