//! City housing sources and the arithmetic shared by display and growth.
use super::{city_context, modifiers};
use crate::{
    civilization::traits::Trait,
    diplomacy::{Promotion, SuzerainAbility},
    ids::*,
    model::{City, District, Game, Plot, Terrain},
    modifier::{Context, Effect, Modifier, Target},
    ordinary_content::{CityCondition, city_condition, has_building},
    rules::Ruleset,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterHousing {
    River,
    FreshwaterWonder,
    Lake,
    Oasis,
    Coast,
    Dry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HousingSource<'a> {
    Water(WaterHousing),
    CityBonus(CityId),
    Palace(CityId),
    Improvement(PlotId, &'a str),
    ImprovementRounding,
    CityStateImprovement(PlotId, &'a str),
    UniqueImprovement(PlotId, &'a str),
    District(DistrictId, &'a str),
    Building(DistrictId, &'a str),
    Wonder(&'a str),
    /// Position in the existing deterministic city modifier traversal.
    Modifier(usize),
    CivilizationTrait(Trait),
    TraitAtPlot(Trait, PlotId),
    CityState(SuzerainAbility),
    Governor(Promotion),
    Pantheon(&'static str),
    FollowerBelief {
        belief: &'static str,
        building: &'static str,
    },
    Government(&'a str),
    GovernmentWall {
        government: &'a str,
        wall: &'static str,
    },
    Policy(&'a str),
    PolicyWall {
        policy: &'a str,
        wall: &'static str,
    },
    BuildingAbility(&'a str),
    GovernmentInfrastructure {
        city: CityId,
        building: &'static str,
    },
    /// The existing aggregate across Industry, Corporation and product instances.
    CorporationGrowth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HousingContribution<'a> {
    pub source: HousingSource<'a>,
    pub hundredths: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HousingBreakdown<'a> {
    pub whole: i32,
    pub hundredths: i32,
    pub contributions: Vec<HousingContribution<'a>>,
}

pub(crate) enum HousingEffect<'a> {
    Flat(i32),
    BaseWater,
    FreshwaterMinimum,
    MayabWaterAdjustment,
    CoastalTrait(i32),
    CoastalBuilding {
        amount: i32,
        building: &'a str,
    },
    GovernmentInfrastructure {
        amount: i32,
        source: CityId,
        building: &'static str,
    },
    Palace,
    Improvement {
        amount: i32,
        plot: &'a Plot,
    },
    District {
        amount: i32,
        district: &'a District,
    },
    PolicyCity {
        amount: i32,
        condition: &'a CityCondition,
    },
    PolicyWall {
        amount: i32,
        wall: &'static str,
    },
    CityModifier {
        amount: i32,
        modifier: &'a Modifier,
    },
    GrowthIndustryPercent(i32),
    WaterWorksDistricts(i32),
}

pub(crate) struct HousingEvaluator<'a, 'trace> {
    pub rules: &'a Ruleset,
    pub game: &'a Game,
    pub city_id: CityId,
    pub city: &'a City,
    water: WaterHousing,
    neighboring_water: bool,
    neighboring_coast: bool,
    modifier_context: Option<Context<'a>>,
    whole: i64,
    improvements: i64,
    trace: Option<&'trace mut Vec<HousingContribution<'a>>>,
}

impl WaterHousing {
    fn whole(self) -> i32 {
        match self {
            Self::River | Self::FreshwaterWonder | Self::Lake | Self::Oasis => 5,
            Self::Coast => 3,
            Self::Dry => 2,
        }
    }
}

pub(crate) fn freshwater_bonus(base_water: i32) -> i32 {
    5_i32.saturating_sub(base_water).max(0)
}

pub(crate) fn corporation_growth_housing(percent: i32) -> i32 {
    (i64::from(percent) * 3 / 20) as i32
}

impl<'a> HousingEvaluator<'a, '_> {
    pub(crate) fn add(&mut self, source: HousingSource<'a>, effect: HousingEffect<'a>) {
        use HousingEffect::*;
        let amount = match effect {
            Flat(amount) => amount,
            BaseWater => self.water.whole(),
            FreshwaterMinimum => freshwater_bonus(self.water.whole()),
            MayabWaterAdjustment => {
                // Remove the evaluated base-water premium for every source.
                -(self.water.whole() - WaterHousing::Dry.whole()).max(0)
            }
            CoastalTrait(amount) if self.neighboring_water => amount,
            CoastalBuilding { amount, building }
                if self.neighboring_coast
                    && has_building(self.rules, self.game, self.city_id, building) =>
            {
                amount
            }
            GovernmentInfrastructure {
                amount,
                source,
                building,
            } if self.city.governor.is_some()
                && has_building(self.rules, self.game, source, building) =>
            {
                amount
            }
            Palace if crate::capital::has_palace(self.game, self.city_id) => 1,
            Improvement { amount, plot } if owns_intact_improvement(self.city, plot) => {
                self.improvements += i64::from(amount);
                self.record(source, i64::from(amount));
                return;
            }
            District { amount, district } if crate::production::district_operational(district) => {
                amount
            }
            PolicyCity { amount, condition }
                if city_condition(self.rules, self.game, self.city_id, condition) =>
            {
                amount
            }
            PolicyWall { amount, wall }
                if has_building(self.rules, self.game, self.city_id, wall) =>
            {
                amount
            }
            CityModifier { amount, modifier }
                if modifier.target == Target::City
                    && modifier.condition.matches(
                        self.modifier_context
                            .get_or_insert_with(|| city_context(self.game, self.city)),
                    ) =>
            {
                amount
            }
            GrowthIndustryPercent(percent) => corporation_growth_housing(percent),
            WaterWorksDistricts(count) => count.saturating_mul(2),
            _ => return,
        };
        self.whole += i64::from(amount);
        self.record(source, i64::from(amount) * 100);
    }

    fn record(&mut self, source: HousingSource<'a>, hundredths: i64) {
        if let Some(trace) = &mut self.trace
            && hundredths != 0
        {
            trace.push(HousingContribution { source, hundredths });
        }
    }
}

#[derive(Default)]
struct Totals {
    whole: i32,
    hundredths: i32,
}

fn evaluate<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city_id: CityId,
    trace: Option<&mut Vec<HousingContribution<'a>>>,
    sources: fn(&mut HousingEvaluator<'_, '_>),
) -> Totals {
    let Some(city) = game.cities.get(city_id) else {
        return Totals::default();
    };
    let plot = game.board.get(city.plot);
    let neighboring_terrain = game
        .board
        .neighbors(city.plot)
        .into_iter()
        .filter_map(|id| game.board.get(id))
        .map(|plot| plot.terrain);
    let mut neighboring_coast = false;
    let mut neighboring_water = false;
    for terrain in neighboring_terrain {
        neighboring_coast |= terrain == Terrain::Coast;
        neighboring_water |= matches!(terrain, Terrain::Coast | Terrain::Ocean);
    }
    let water = if plot.is_some_and(|plot| plot.river) {
        WaterHousing::River
    } else if crate::geography::freshwater(game, city.plot) {
        WaterHousing::FreshwaterWonder
    } else if crate::geography::oasis_freshwater(game, city.plot) {
        WaterHousing::Oasis
    } else if crate::geography::has_freshwater(game, city.plot) {
        WaterHousing::Lake
    } else if neighboring_water {
        WaterHousing::Coast
    } else {
        WaterHousing::Dry
    };

    let mut evaluation = HousingEvaluator {
        rules,
        game,
        city_id,
        city,
        water,
        neighboring_water,
        neighboring_coast,
        modifier_context: None,
        whole: 0,
        improvements: 0,
        trace,
    };
    sources(&mut evaluation);
    // Keep the historical quotient for the whole view and the Euclidean remainder
    // for growth, including signed custom improvement definitions.
    let whole = evaluation.whole + evaluation.improvements / 100;
    let hundredths = whole * 100 + evaluation.improvements.rem_euclid(100);
    let traced_hundredths = evaluation.whole * 100 + evaluation.improvements;
    evaluation.record(
        HousingSource::ImprovementRounding,
        hundredths - traced_hundredths,
    );
    Totals {
        whole: clamp_i32(whole),
        hundredths: clamp_i32(hundredths),
    }
}

fn clamp_i32(amount: i64) -> i32 {
    amount.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn sources(evaluation: &mut HousingEvaluator<'_, '_>) {
    let HousingEvaluator {
        rules,
        game,
        city,
        city_id,
        water,
        ..
    } = *evaluation;
    if game.board.get(city.plot).is_none() {
        // The old display returned zero for a missing center. Growth still read the
        // fractional remainder on such a fixture.
        evaluation.improvements = i64::from(improvement_hundredths(rules, game, city_id) % 100);
        evaluation.record(HousingSource::ImprovementRounding, evaluation.improvements);
        return;
    }
    evaluation.add(HousingSource::Water(water), HousingEffect::BaseWater);
    evaluation.add(
        HousingSource::CityBonus(city_id),
        HousingEffect::Flat(city.housing_bonus),
    );
    evaluation.add(HousingSource::Palace(city_id), HousingEffect::Palace);

    for (plot_id, plot, key, amount) in improvement_sources(rules, game, city) {
        evaluation.add(
            HousingSource::Improvement(plot_id, key),
            HousingEffect::Improvement { amount, plot },
        );
    }
    for &id in &city.districts {
        let Some(district) = game.districts.get(id) else {
            continue;
        };
        if let Some(definition) = rules.districts.get(&district.kind) {
            evaluation.add(
                HousingSource::District(id, &district.kind),
                HousingEffect::District {
                    amount: definition.housing,
                    district,
                },
            );
        }
        for key in district.operating_buildings() {
            if let Some(definition) = rules.buildings.get(key) {
                evaluation.add(
                    HousingSource::Building(id, key),
                    HousingEffect::Flat(definition.housing),
                );
            }
        }
    }
    for (key, &id) in &game.world.wonders {
        if game
            .cities
            .get(id)
            .is_some_and(|source| source.plot == city.plot)
            && let Some(definition) = rules.wonders.get(key)
        {
            evaluation.add(
                HousingSource::Wonder(key),
                HousingEffect::Flat(definition.housing),
            );
        }
    }
    for (index, modifier) in modifiers(rules, game, city.owner, Some(city))
        .into_iter()
        .enumerate()
    {
        if let Effect::Housing(amount) = modifier.effect {
            evaluation.add(
                HousingSource::Modifier(index),
                HousingEffect::CityModifier { amount, modifier },
            );
        }
    }
    crate::diplomacy::citystate_housing_sources(evaluation);
    crate::culture::corporation_housing_sources(evaluation);
    crate::civilization::traits::housing_sources(evaluation);
    crate::diplomacy::governor_housing_sources(evaluation);
    crate::religion::housing_sources(evaluation);
    crate::ordinary_content::housing_sources(evaluation);
}

fn improvement_sources<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: &'a City,
) -> impl Iterator<Item = (PlotId, &'a Plot, &'a str, i32)> {
    city.territory.iter().filter_map(move |&id| {
        let plot = game.board.get(id)?;
        let improvement = plot.improvement.as_ref()?;
        let definition = rules.improvements.get(&improvement.kind)?;
        Some((
            id,
            plot,
            improvement.kind.as_str(),
            definition.housing_hundredths,
        ))
    })
}

fn owns_intact_improvement(city: &City, plot: &Plot) -> bool {
    plot.owner == Some(city.owner) && plot.improvement.as_ref().is_some_and(|i| !i.pillaged)
}

pub(crate) fn improvement_hundredths(rules: &Ruleset, game: &Game, city_id: CityId) -> i32 {
    let Some(city) = game.cities.get(city_id) else {
        return 0;
    };
    clamp_i32(
        improvement_sources(rules, game, city)
            .filter(|(_, plot, _, _)| owns_intact_improvement(city, plot))
            .map(|(_, _, _, amount)| i64::from(amount))
            .sum(),
    )
}

pub(crate) fn subset_whole(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    sources: fn(&mut HousingEvaluator<'_, '_>),
) -> i32 {
    evaluate(rules, game, city, None, sources).whole
}

pub fn whole(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    evaluate(rules, game, city, None, sources).whole
}

pub fn hundredths(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    evaluate(rules, game, city, None, sources).hundredths
}

/// Explains applicable nonzero sources for a city using authoritative game state.
pub fn breakdown<'a>(rules: &'a Ruleset, game: &'a Game, city: CityId) -> HousingBreakdown<'a> {
    let mut contributions = Vec::new();
    let totals = evaluate(rules, game, city, Some(&mut contributions), sources);
    HousingBreakdown {
        whole: totals.whole,
        hundredths: totals.hundredths,
        contributions,
    }
}
