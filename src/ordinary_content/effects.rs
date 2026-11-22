//! Pure consumers of immutable ordinary rules. All values retain hundredths.
use super::*;
use crate::modifier::{
    CityPolicyEffect, RecipientLocation, WonderChannel, city_modifiers, city_policy_effects,
    plot_modifiers,
};
pub fn wonder_effects<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = (&'a str, CityId, &'a WonderEffect)> + 'a {
    owned_wonder_definitions(rules, game, actor)
        .flat_map(|(key, city, w)| w.effects.iter().map(move |effect| (key, city, effect)))
}

pub(crate) fn owned_wonder_definitions<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = (&'a str, CityId, &'a WonderDef)> + 'a {
    game.world
        .wonders
        .iter()
        .filter(move |(_, city)| game.cities.get(**city).is_some_and(|c| c.owner == actor))
        .filter_map(|(key, city)| rules.wonders.get(key).map(|w| (key.as_str(), *city, w)))
}
pub fn has_building(rules: &Ruleset, game: &Game, city: CityId, kind: &str) -> bool {
    game.cities
        .get(city)
        .into_iter()
        .flat_map(|c| c.districts.iter())
        .filter_map(|id| game.districts.get(*id))
        .flat_map(District::operating_buildings)
        .any(|key| {
            crate::civilization::is_kind(
                rules,
                crate::civilization::ContentKind::Building,
                key,
                kind,
            )
        })
}

pub(super) fn has_installed_building(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    kind: &str,
) -> bool {
    game.cities
        .get(city)
        .into_iter()
        .flat_map(|c| &c.districts)
        .filter_map(|id| game.districts.get(*id))
        .flat_map(|d| d.buildings.installed())
        .any(|key| {
            crate::civilization::is_kind(
                rules,
                crate::civilization::ContentKind::Building,
                key,
                kind,
            )
        })
}

pub fn city_condition<K: AsRef<str>>(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    condition: &CityCondition<K>,
) -> bool {
    let Some(c) = game.cities.get(city) else {
        return false;
    };
    let district = |k: &str| {
        c.districts
            .iter()
            .filter_map(|d| game.districts.get(*d))
            .any(|d| {
                crate::production::district_operational(d)
                    && crate::civilization::is_kind(
                        rules,
                        crate::civilization::ContentKind::District,
                        &d.kind,
                        k,
                    )
            })
    };
    match condition {
        CityCondition::All => true,
        CityCondition::DistrictPresent => has_district(game, city),
        CityCondition::Capital => game
            .players
            .get(c.owner)
            .is_some_and(|p| p.capital == Some(city)),
        CityCondition::SpecialtyDistricts(n) => specialty_district_count(rules, game, city) >= *n,
        CityCondition::PopulationAtLeast(n) => c.population >= *n,
        CityCondition::PopulationAtMost(n) => c.population <= *n,
        CityCondition::Garrison => game.units.iter().any(|(_, u)| {
            u.owner == c.owner
                && u.plot == c.plot
                && rules
                    .units
                    .get(&u.kind)
                    .is_some_and(|d| d.melee > 0 && d.domain == Domain::Land)
        }),
        CityCondition::Governor => c.governor.is_some(),
        CityCondition::EstablishedGovernor => {
            crate::diplomacy::established_governor(game, city).is_some()
        }
        CityCondition::NoEstablishedGovernor => {
            crate::diplomacy::established_governor(game, city).is_none()
        }
        CityCondition::GovernorPromotions(n) => crate::diplomacy::established_governor(game, city)
            .is_some_and(|g| g.promotions.len() as u32 >= *n),
        CityCondition::District(k) => district(k.as_ref()),
        CityCondition::NoDistrict(k) => !district(k.as_ref()),
        CityCondition::Building(k) => has_building(rules, game, city, k.as_ref()),
        CityCondition::BuildingEither(a, b) => {
            has_building(rules, game, city, a.as_ref())
                || has_building(rules, game, city, b.as_ref())
        }
        CityCondition::ForeignContinent => crate::geography::continent(game, c.plot)
            .zip(crate::geography::current_capital_continent(game, c.owner))
            .is_some_and(|(a, b)| a != b),
    }
}
/// The City Center itself does not qualify; completed non-specialty districts do.
pub fn has_district(game: &Game, city: CityId) -> bool {
    game.cities
        .get(city)
        .into_iter()
        .flat_map(|c| &c.districts)
        .filter_map(|id| game.districts.get(*id))
        .any(|d| crate::production::district_operational(d) && d.kind != "city_center")
}
pub fn government_building_count(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    c.districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| {
            crate::production::district_operational(d)
                && ["government_plaza", "diplomatic_quarter"]
                    .iter()
                    .any(|kind| {
                        crate::civilization::is_kind(
                            rules,
                            crate::civilization::ContentKind::District,
                            &d.kind,
                            kind,
                        )
                    })
        })
        .map(|d| d.operating_buildings().count() as i32)
        .sum::<i32>()
        + i32::from(crate::capital::has_palace(game, city))
}
fn suzerains(game: &Game, actor: PlayerId) -> i32 {
    game.players
        .iter()
        .filter(|(id, p)| {
            p.alive
                && p.kind == PlayerKind::CityState
                && crate::diplomacy::suzerain(game, *id) == Some(actor)
        })
        .count()
        .min(i32::MAX as usize) as i32
}
fn times(y: Yields, n: i32) -> Yields {
    y.scale_percent(n.saturating_mul(100))
}
/// Completed, unpillaged specialty districts, including installed unique districts.
pub fn specialty_district_count(rules: &Ruleset, game: &Game, city: CityId) -> u32 {
    game.cities
        .get(city)
        .into_iter()
        .flat_map(|c| &c.districts)
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| {
            crate::production::district_operational(d)
                && rules
                    .districts
                    .get(&d.kind)
                    .is_some_and(|def| def.specialty)
        })
        .count() as u32
}
pub fn city_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    city_yields_without_modifiers(rules, game, city)
        + city_modifiers(rules, game, city, WonderChannel::FlatYields)
            .add
            .yields
}
pub(crate) fn city_yields_without_modifiers(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    for effect in city_policy_effects(rules, game, city, |a| a.add.yields != Yields::ZERO) {
        let effect = match effect {
            CityPolicyEffect::Modifier(modifier) => {
                out += modifier.adjustments.add.yields;
                continue;
            }
            CityPolicyEffect::Other { effect, .. } => effect,
        };
        match effect {
            PolicyEffect::BuildingYields(kinds, y) => {
                // Preserve per-grant saturation for serialized custom rules.
                for k in kinds {
                    if has_building(rules, game, city, k) {
                        out += *y;
                    }
                }
            }
            PolicyEffect::CulturePerSpecialtyDistrict(n) => {
                out.culture += n * specialty_district_count(rules, game, city) as i32
            }
            PolicyEffect::GovernorCitizenYields(y)
                if city_condition(rules, game, city, &CityCondition::<Key>::Governor) =>
            {
                out += times(*y, c.population as i32)
            }
            PolicyEffect::GovernmentBuildingYields(y) => {
                let n = government_building_count(rules, game, city);
                out += times(*y, n)
            }
            PolicyEffect::WonderCulture(n) => {
                out.culture += n * game
                    .world
                    .wonders
                    .values()
                    .filter(|id| **id == city)
                    .count() as i32
            }
            // Custom Food/Production channels retain their existing capital-local scope.
            PolicyEffect::SuzerainYields(y)
                if (y.food != 0 || y.production != 0)
                    && game
                        .players
                        .get(c.owner)
                        .is_some_and(|p| p.capital == Some(city)) =>
            {
                out += times(
                    Yields {
                        food: y.food,
                        production: y.production,
                        ..Yields::ZERO
                    },
                    suzerains(game, c.owner),
                );
            }
            PolicyEffect::PublicTransport => {
                for d in c
                    .districts
                    .iter()
                    .filter_map(|d| game.districts.get(*d))
                    .filter(|d| {
                        crate::production::district_operational(d) && d.kind == "neighborhood"
                    })
                {
                    let appeal = crate::geography::appeal_value(game, d.plot);
                    out.gold += 100;
                    if appeal >= 2 {
                        out.food += 300;
                        out.production += 100
                    }
                    if appeal >= 4 {
                        out.food += 100;
                        out.production += 100
                    }
                }
            }
            _ => {}
        }
    }
    for (key, source, effect) in wonder_effects(rules, game, c.owner) {
        match *effect {
            WonderEffect::CityYields(ref cond, y)
                if source == city && city_condition(rules, game, city, cond) =>
            {
                out += y
            }
            WonderEffect::RegionalYields { radius, yields, .. }
                if regional_wonder(game, source, city, key, radius) =>
            {
                out += yields
            }
            WonderEffect::RegionalFaith { radius, faith }
                if regional_wonder(game, source, city, key, radius) =>
            {
                out.faith += faith
            }
            _ => {}
        }
    }
    out + ordinary_building_yields(rules, game, city)
}
pub fn regional_wonder(
    game: &Game,
    source: CityId,
    target: CityId,
    key: &str,
    radius: u32,
) -> bool {
    let Some(c) = game.cities.get(target) else {
        return false;
    };
    let recipient = RecipientLocation {
        owner: c.owner,
        plot: c.plot,
    };
    wonder_plot(game, source, key)
        .is_some_and(|plot| recipient.within_radius(&game.board, plot, radius))
}
/// City yield percentages from ordinary policies and wonders.
pub fn city_yield_percent(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    city_yield_percent_without_wonder_modifiers(rules, game, city)
        + city_modifiers(rules, game, city, WonderChannel::YieldPercent)
            .percent
            .yields
}
pub(crate) fn city_yield_percent_without_wonder_modifiers(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    for effect in city_policy_effects(rules, game, city, |a| a.percent.yields != Yields::ZERO) {
        let effect = match effect {
            CityPolicyEffect::Modifier(modifier) => {
                out += modifier.adjustments.percent.yields;
                continue;
            }
            CityPolicyEffect::Other { effect, .. } => effect,
        };
        if let PolicyEffect::SuzerainYieldPercent(y) = effect {
            let mut local = *y;
            local.science = 0;
            local.culture = 0;
            if local != Yields::ZERO {
                out += times(local, suzerains(game, c.owner));
            }
        }
    }
    for (_, source, effect) in wonder_effects(rules, game, c.owner) {
        match *effect {
            WonderEffect::CityYieldPercent(ref cond, y)
                if source == city && city_condition(rules, game, city, cond) =>
            {
                out += y
            }
            WonderEffect::GovernorForeignContinentPercent(y)
                if city_condition(rules, game, city, &CityCondition::<Key>::Governor)
                    && crate::geography::continent(game, c.plot)
                        .zip(crate::geography::original_capital_continent(game, c.owner))
                        .is_some_and(|(a, b)| a != b) =>
            {
                out += y
            }
            WonderEffect::SnowScienceProduction => {
                let n = c
                    .territory
                    .iter()
                    .filter(|p| {
                        game.board.distance(c.plot, **p).is_some_and(|d| d <= 3)
                            && game
                                .board
                                .get(**p)
                                .is_some_and(|p| p.terrain == Terrain::Snow)
                    })
                    .count();
                out.science += if n >= 5 { 40 } else { 20 };
                out.production += if n >= 5 { 20 } else { 10 }
            }
            _ => {}
        }
    }
    out + kilwa_city_yield_percent(rules, game, city)
}
pub(crate) fn housing_sources(evaluation: &mut crate::query::housing::HousingEvaluator<'_, '_>) {
    use crate::query::housing::{HousingEffect, HousingSource};
    for effect in city_policy_effects(evaluation.rules, evaluation.game, evaluation.city_id, |a| {
        a.add.housing != 0
    }) {
        match effect {
            CityPolicyEffect::Modifier(modifier) => evaluation.add(
                HousingSource::Policy(modifier.policy),
                HousingEffect::Flat(modifier.adjustments.add.housing),
            ),
            CityPolicyEffect::Other {
                policy,
                effect: PolicyEffect::WallHousing(amount),
            } => {
                for wall in ["ancient_walls", "medieval_walls", "renaissance_walls"] {
                    evaluation.add(
                        HousingSource::PolicyWall { policy, wall },
                        HousingEffect::PolicyWall {
                            amount: *amount,
                            wall,
                        },
                    );
                }
            }
            _ => {}
        }
    }
    if let Some(player) = evaluation.game.players.get(evaluation.city.owner)
        && let Some(key) = player.active_government()
        && let Some(def) = evaluation.rules.governments.get(key)
    {
        if def.abilities.district_housing != 0 && has_district(evaluation.game, evaluation.city_id)
        {
            evaluation.add(
                HousingSource::Government(key),
                HousingEffect::Flat(def.abilities.district_housing),
            );
        }
        for wall in ["ancient_walls", "medieval_walls", "renaissance_walls"]
            .into_iter()
            .filter(|_| def.abilities.wall_housing != 0)
        {
            evaluation.add(
                HousingSource::GovernmentWall {
                    government: key,
                    wall,
                },
                HousingEffect::PolicyWall {
                    amount: def.abilities.wall_housing,
                    wall,
                },
            );
        }
    }
    infrastructure_housing_sources(evaluation);
    ordinary_building_housing_sources(evaluation);
}
pub fn housing(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    crate::query::housing::subset_whole(rules, game, city, housing_sources)
}
pub fn amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let wonder = city_modifiers(rules, game, city, WonderChannel::Amenities);
    crate::query::apply_percent(
        amenities_without_modifiers(rules, game, city).saturating_add(wonder.add.amenities),
        wonder.percent.amenities,
    )
}
pub(crate) fn amenities_without_modifiers(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let government = crate::government::abilities(rules, game, c.owner).map_or(0, |a| {
        if a.district_amenities != 0 && has_district(game, city) {
            a.district_amenities
        } else {
            0
        }
    });
    let mut n = government
        + city_policy_effects(rules, game, city, |a| a.add.amenities != 0)
            .filter_map(CityPolicyEffect::modifier)
            .map(|modifier| modifier.adjustments.add.amenities)
            .sum::<i32>();
    for (key, source, e) in wonder_effects(rules, game, c.owner) {
        n += match *e {
            WonderEffect::EmpireAmenities(n) => n,
            WonderEffect::RegionalYields {
                radius, amenities, ..
            } if regional_wonder(game, source, city, key, radius) => amenities,
            WonderEffect::ImprovementAmenities {
                radius,
                ref kinds,
                amount,
            } => {
                let wp = wonder_plot(game, source, key);
                c.territory
                    .iter()
                    .filter(|p| {
                        wp.and_then(|w| game.board.distance(w, **p))
                            .is_some_and(|d| d <= radius)
                            && game
                                .board
                                .get(**p)
                                .and_then(|p| p.improvement.as_ref())
                                .is_some_and(|i| !i.pillaged && kinds.contains(&i.kind))
                    })
                    .count() as i32
                    * amount
            }
            WonderEffect::LakeAmenities if source == city => wonder_plot(game, source, key)
                .map(|p| {
                    game.board
                        .neighbors(p)
                        .iter()
                        .filter(|p| super::wonders::is_lake(game, **p))
                        .count() as i32
                })
                .unwrap_or(0),
            _ => 0,
        };
    }
    n + infrastructure_amenities(rules, game, city) + ordinary_building_amenities(rules, game, city)
}
pub fn wonder_plot(game: &Game, city: CityId, key: &str) -> Option<PlotId> {
    if game.world.wonders.get(key) != Some(&city) {
        return None;
    }
    game.cities
        .get(city)?
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            game.board
                .get(plot)
                .is_some_and(|p| p.wonder.as_deref() == Some(key))
        })
}
pub fn district_adjacency_percent(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: &str,
) -> i32 {
    active_policy_effects(rules, game, actor)
        .filter_map(|e| {
            if let PolicyEffect::Adjacency(k, n) = e {
                (kind == k).then_some(n)
            } else {
                None
            }
        })
        .sum()
}
pub fn unit_maintenance_reduction(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    active_policy_effects(rules, game, actor)
        .map(|e| {
            if let PolicyEffect::UnitMaintenanceReduction(n) = e {
                *n
            } else {
                0
            }
        })
        .sum()
}
pub fn builder_charges(rules: &Ruleset, game: &Game, actor: PlayerId) -> u32 {
    wonder_effects(rules, game, actor)
        .filter_map(|(_, _, e)| {
            if let WonderEffect::BuilderCharges(n) = *e {
                Some(n)
            } else {
                None
            }
        })
        .sum()
}
pub fn trained_builder_charges(rules: &Ruleset, game: &Game, actor: PlayerId) -> u32 {
    active_policy_effects(rules, game, actor)
        .filter_map(|e| {
            if let PolicyEffect::BuilderCharges(n) = e {
                Some(n)
            } else {
                None
            }
        })
        .sum()
}

pub fn production_percent(rules: &Ruleset, game: &Game, city: CityId, item: &Production) -> i32 {
    if matches!(item, Production::Unit(_)) {
        return 0;
    }
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let mut n = 0;
    for e in active_policy_effects(rules, game, c.owner) {
        n += match e {
            PolicyEffect::Production(selector, percent)
                if non_unit_production_matches(rules, game, city, item, selector) =>
            {
                *percent
            }
            PolicyEffect::ItemProduction(modifier) if modifier.selector.matches(rules, item) => {
                modifier.percent().unwrap_or(0)
            }
            PolicyEffect::WonderProduction(modifier)
                if wonder_production_matches(rules, item, modifier.from, modifier.through) =>
            {
                modifier.percent().unwrap_or(0)
            }
            _ => 0,
        };
    }
    n + infrastructure_production_percent(rules, game, city, item)
        + kilwa_production_percent(rules, game, city, item)
}
fn non_unit_production_matches(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
    s: &ProductionSelector,
) -> bool {
    use crate::modifier::ItemProductionSelector as ItemSelector;
    use ProductionSelector::*;
    match s {
        Unit(_)
        | Classes(..)
        | ClassesBetween(..)
        | Military
        | Naval(_)
        | AircraftAndCarriers
        | AllUnitsExceptRockBands => false,
        DefensiveBuildings => ItemSelector::DefensiveBuildings.matches(rules, item),
        DistrictsAndBuildings(keys) => ItemSelector::districts_match(rules, item, keys, true),
        Districts(keys) => ItemSelector::districts_match(rules, item, keys, false),
        NonSpecialtyDistricts => ItemSelector::NonSpecialtyDistricts.matches(rules, item),
        Wonders(from, through) => wonder_production_matches(rules, item, *from, *through),
        Projects => ItemSelector::Projects.matches(rules, item),
        SpaceProjectsWithInfrastructure => {
            matches!(
                item,
                Production::Project(key) if crate::space_race::SpaceProject::from_key(key).is_some()
            ) && city_condition(
                rules,
                game,
                city,
                &CityCondition::BuildingEither("military_academy", "seaport"),
            )
        }
        Nuclear => ItemSelector::NuclearProjects.matches(rules, item),
    }
}
fn wonder_production_matches(rules: &Ruleset, item: &Production, from: Era, through: Era) -> bool {
    crate::modifier::ItemProductionSelector::Wonders { from, through }.matches(rules, item)
}

pub fn plot_yields(rules: &Ruleset, game: &Game, city: CityId, plot: PlotId) -> Yields {
    plot_yields_from_base(rules, game, city, plot, Yields::ZERO)
}
pub(crate) fn plot_yields_from_base(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
    base: Yields,
) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let Some(p) = game.board.get(plot) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    if let Some(i) = p.improvement.as_ref().filter(|i| !i.pillaged) {
        for e in active_policy_effects(rules, game, c.owner) {
            if let PolicyEffect::ImprovementYields(k, y) = e
                && i.kind == *k
            {
                out += *y
            }
        }
    }
    for (_, source, e) in wonder_effects(rules, game, c.owner) {
        match *e {
            WonderEffect::PlotYields {
                empire,
                terrain,
                feature,
                ref improvement,
                hills,
                exclude_floodplains,
                yields,
            } if (empire || source == city)
                && terrain.is_none_or(|t| p.terrain == t)
                && feature.is_none_or(|f| p.feature == Some(f))
                && hills.is_none_or(|h| p.hills == h)
                && (!exclude_floodplains || p.feature != Some(Feature::Floodplains))
                && improvement.as_ref().is_none_or(|k| {
                    p.improvement
                        .as_ref()
                        .is_some_and(|i| !i.pillaged && i.kind == *k)
                }) =>
            {
                out += yields
            }
            WonderEffect::MineQuarryProduction(n)
                if source == city
                    && p.improvement.as_ref().is_some_and(|i| {
                        !i.pillaged && matches!(i.kind.as_str(), "mine" | "quarry")
                    }) =>
            {
                out.production += n
            }
            WonderEffect::TundraYields(y) if source == city && p.terrain == Terrain::Tundra => {
                out += y
            }
            WonderEffect::LakeYields(y) if super::wonders::is_lake(game, plot) => out += y,
            _ => {}
        }
    }
    out += infrastructure_plot_yields(rules, game, city, plot);
    out += ordinary_building_plot_yields(rules, game, city, plot);
    let wonder = plot_modifiers(rules, game, city, plot);
    let total = base + out + wonder.add.yields;
    if wonder.percent.yields == Yields::ZERO {
        total
    } else {
        crate::query::apply_yield_percent(total, wonder.percent.yields)
    }
}
pub fn building_yield_percent(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    district: &str,
) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    for e in active_policy_effects(rules, game, c.owner) {
        if let PolicyEffect::BuildingYieldPercent(k, y) = e
            && k == district
        {
            let adjacency = c
                .districts
                .iter()
                .filter_map(|id| game.districts.get(*id))
                .filter(|d| {
                    crate::production::district_operational(d)
                        && crate::civilization::is_kind(
                            rules,
                            crate::civilization::ContentKind::District,
                            &d.kind,
                            k,
                        )
                })
                .map(|d| crate::query::district_adjacency(rules, game, d.plot, k))
                .map(|y| match k.as_str() {
                    "campus" => y.science,
                    "holy_site" => y.faith,
                    "commercial_hub" => y.gold,
                    "theater_square" => y.culture,
                    _ => 0,
                })
                .max()
                .unwrap_or(0);
            let percent = 50 * i32::from(c.population >= 15) + 50 * i32::from(adjacency >= 400);
            out += y.scale_percent(percent);
        }
    }
    out
}
pub fn extra_district_adjacency(rules: &Ruleset, game: &Game, plot: PlotId, kind: &str) -> Yields {
    let Some(actor) = game.board.get(plot).and_then(|p| p.owner) else {
        return Yields::ZERO;
    };
    if !wonder_effects(rules, game, actor)
        .any(|(_, _, e)| matches!(e, WonderEffect::MountainAdjacency))
    {
        return Yields::ZERO;
    }
    let n = game
        .board
        .neighbors(plot)
        .iter()
        .filter(|n| {
            game.board
                .get(**n)
                .is_some_and(|p| p.terrain == Terrain::Mountain)
        })
        .count() as i32
        * 100;
    match kind {
        "commercial_hub" => Yields {
            gold: n,
            ..Yields::ZERO
        },
        "theater_square" => Yields {
            culture: n,
            ..Yields::ZERO
        },
        "industrial_zone" => Yields {
            production: n,
            ..Yields::ZERO
        },
        _ => Yields::ZERO,
    }
}

pub fn growth_percent(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    city_policy_effects(rules, game, city, |a| a.percent.growth != 0)
        .filter_map(CityPolicyEffect::modifier)
        .map(|modifier| modifier.adjustments.percent.growth)
        .sum::<i32>()
        + wonder_effects(rules, game, c.owner)
            .filter_map(|(_, _, e)| {
                if let WonderEffect::Growth(n) = *e {
                    Some(n)
                } else {
                    None
                }
            })
            .sum::<i32>()
        + city_modifiers(rules, game, city, WonderChannel::GrowthPercent)
            .percent
            .growth
}
pub fn loyalty_per_turn(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let ordinary = city_policy_effects(rules, game, city, |a| a.add.loyalty != 0)
        .map(|effect| match effect {
            CityPolicyEffect::Modifier(modifier) => modifier.adjustments.add.loyalty,
            CityPolicyEffect::Other {
                effect: PolicyEffect::GovernorLoyaltyPerPromotion(n),
                ..
            } => crate::diplomacy::established_governor(game, city)
                .map(|g| g.promotions.len() as i32 * n)
                .unwrap_or(0),
            _ => 0,
        })
        .sum::<i32>()
        + wonder_effects(rules, game, c.owner)
            .map(|(key, source, e)| match *e {
                WonderEffect::RegionalYields {
                    radius, loyalty, ..
                } if regional_wonder(game, source, city, key, radius) => loyalty,
                _ => 0,
            })
            .sum::<i32>()
        + city_infrastructure_loyalty(rules, game, city, ungoverned_loyalty(rules, game, c.owner));
    let wonder = city_modifiers(rules, game, city, WonderChannel::Loyalty);
    crate::query::apply_percent(
        ordinary.saturating_add(wonder.add.loyalty),
        wonder.percent.loyalty,
    )
}
pub fn trade_capacity_bonus(rules: &Ruleset, game: &Game, actor: PlayerId) -> usize {
    wonder_effects(rules, game, actor)
        .filter_map(|(_, _, e)| {
            if let WonderEffect::TradeCapacity(n) = *e {
                Some(n as usize)
            } else {
                None
            }
        })
        .sum()
}
pub fn unit_movement_bonus(rules: &Ruleset, game: &Game, unit: UnitId) -> i32 {
    // Readiness adds territory-dependent allowances separately from continuous movement bonuses.
    crate::modifier::unit_movement_modifier(rules, game, unit)
}
pub fn influence_bonus(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<i32> {
    if active_policy_effects(rules, game, actor).any(|e| e == &PolicyEffect::NoInfluence) {
        return None;
    }
    Some(
        active_policy_effects(rules, game, actor)
            .filter_map(|e| {
                if let PolicyEffect::Influence(n) = e {
                    Some(i64::from(*n))
                } else {
                    None
                }
            })
            .sum::<i64>()
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
    )
}
pub fn loyalty_immune(rules: &Ruleset, game: &Game, city: CityId) -> bool {
    let Some(c) = game.cities.get(city) else {
        return false;
    };
    loyalty_wonder_areas(rules, game, None).any(|area| area.contains(game, c))
}

pub(crate) struct LoyaltyWonderArea {
    source: CityId,
    plot: PlotId,
    radius: u32,
}

impl LoyaltyWonderArea {
    pub(crate) fn contains(&self, game: &Game, city: &City) -> bool {
        let target = crate::modifier::RecipientLocation {
            owner: city.owner,
            plot: city.plot,
        };
        game.cities
            .get(self.source)
            .is_some_and(|source| target.same_owner(source.owner))
            && target.within_radius(&game.board, self.plot, self.radius)
    }
}

pub(crate) fn loyalty_wonder_areas<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    only_source: Option<CityId>,
) -> impl Iterator<Item = LoyaltyWonderArea> + 'a {
    game.world.wonders.iter().filter_map(move |(key, &source)| {
        if only_source.is_some_and(|city| city != source) {
            return None;
        }
        let radius = rules
            .wonders
            .get(key)?
            .effects
            .iter()
            .filter_map(|effect| match *effect {
                WonderEffect::LoyaltyAlways { radius } => Some(radius),
                _ => None,
            })
            .max()?;
        Some(LoyaltyWonderArea {
            source,
            plot: wonder_plot(game, source, key)?,
            radius,
        })
    })
}
pub fn suzerain_favor_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    wonder_effects(rules, game, actor)
        .filter_map(|(_, _, e)| {
            if let WonderEffect::FavorSuzeraintyPercent(n) = *e {
                Some(n)
            } else {
                None
            }
        })
        .sum()
}
pub fn governors_disabled(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    active_policy_effects(rules, game, actor).any(|e| e == &PolicyEffect::GovernorsDisabled)
}
/// Trusted fixture/pure evaluator over caller-validated cards; live queries use `no_settlers`.
pub fn no_settlers_for_player(rules: &Ruleset, player: &Player) -> bool {
    player_policy_effects(rules, player).any(|e| e == &PolicyEffect::NoSettlers)
}
pub fn no_settlers(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    active_policy_effects(rules, game, actor).any(|e| e == &PolicyEffect::NoSettlers)
}
pub fn policy_slot_bonus(rules: &Ruleset, game: &Game, actor: PlayerId, slot: PolicySlot) -> u32 {
    wonder_effects(rules, game, actor)
        .filter(|(_, _, e)| matches!(e,WonderEffect::PolicySlot(s)if *s==slot))
        .count() as u32
}
pub fn faith_purchase_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    item: &Production,
) -> bool {
    match item {
        Production::Unit(key) => rules.units.get(key.as_str()).is_some_and(|unit| {
            faith_unit_purchase_allowed(
                unit,
                || {
                    active_policy_effects(rules, game, actor)
                        .any(|effect| *effect == PolicyEffect::FaithCivilianPurchase)
                },
                || has_land_faith_purchase(rules, game, actor),
            )
        }),
        Production::Building(key) => rules.buildings.get(key).is_some_and(|building| {
            faith_building_purchase_allowed(building, || {
                active_policy_effects(rules, game, actor)
                    .any(|effect| *effect == PolicyEffect::FaithEntertainmentPurchase)
            })
        }),
        _ => false,
    }
}

pub(crate) fn has_land_faith_purchase(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    infrastructure_effects(rules, game, actor)
        .any(|(_, effect)| effect == InfrastructureEffect::FaithLandPurchase)
}

pub(crate) fn faith_unit_purchase_allowed(
    unit: &UnitDef,
    civilian_faith_purchase: impl FnOnce() -> bool,
    land_faith_purchase: impl FnOnce() -> bool,
) -> bool {
    (unit.class == UnitClass::Civilian && civilian_faith_purchase())
        || (unit.domain == Domain::Land
            && unit.class != UnitClass::Religious
            && unit.melee.max(unit.ranged).max(unit.bombard) > 0
            && land_faith_purchase())
}

pub(crate) fn faith_building_purchase_allowed(
    building: &BuildingDef,
    entertainment_faith_purchase: impl FnOnce() -> bool,
) -> bool {
    matches!(
        building.district.as_str(),
        "entertainment_complex" | "water_park"
    ) && entertainment_faith_purchase()
}

#[derive(Default)]
pub(crate) struct PurchasePolicyEffects {
    builder_percent: i64,
    land_unit_percent: i64,
    pub(crate) faith_civilian: bool,
    pub(crate) faith_entertainment: bool,
}

impl PurchasePolicyEffects {
    pub(crate) fn collect(rules: &Ruleset, game: &Game, actor: PlayerId) -> Self {
        let mut effects = Self::default();
        for effect in active_policy_effects(rules, game, actor) {
            match *effect {
                PolicyEffect::BuilderPurchaseDiscount(percent) => {
                    effects.builder_percent -= i64::from(percent);
                }
                PolicyEffect::UnitProductionCostPercent(percent) => {
                    effects.land_unit_percent += i64::from(percent);
                }
                PolicyEffect::FaithCivilianPurchase => effects.faith_civilian = true,
                PolicyEffect::FaithEntertainmentPurchase => effects.faith_entertainment = true,
                _ => {}
            }
        }
        effects
    }

    // A permission or unrelated price may need the policy facts even when a
    // custom card's numeric modifiers do not fit in a single i32 total.
    pub(crate) fn builder_percent(&self) -> i32 {
        self.builder_percent as i32
    }

    pub(crate) fn land_unit_percent(&self) -> i32 {
        self.land_unit_percent as i32
    }
}

pub fn purchase_percent(rules: &Ruleset, game: &Game, actor: PlayerId, item: &Production) -> i32 {
    if !matches!(item, Production::Unit(key) if key.kind == "builder") {
        return 0;
    }
    active_policy_effects(rules, game, actor)
        .filter_map(|effect| match effect {
            PolicyEffect::BuilderPurchaseDiscount(percent) => Some(-percent),
            _ => None,
        })
        .sum()
}

/// Additional channels produced by a district's already computed adjacency.
pub fn adjacency_conversion(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: &str,
    adjacency: Yields,
) -> Yields {
    let mut out = Yields::ZERO;
    for e in active_policy_effects(rules, game, actor) {
        match e {
            PolicyEffect::IndustrialAdjacencyFood if kind == "industrial_zone" => {
                out.food += adjacency.production
            }
            PolicyEffect::CampusAdjacencyProduction if kind == "campus" => {
                out.production += adjacency.science
            }
            PolicyEffect::CommercialAdjacencyScience
                if matches!(kind, "commercial_hub" | "harbor") =>
            {
                out.science += adjacency.gold
            }
            PolicyEffect::CampusAdjacencyGold if kind == "campus" => out.gold += adjacency.science,
            _ => {}
        }
    }
    out
}
/// Trusted pure evaluator over caller-validated cards; no world eligibility is inferred.
pub fn plot_purchase_discount_for_player(rules: &Ruleset, player: &Player) -> i32 {
    player_policy_effects(rules, player)
        .filter_map(|effect| {
            if let PolicyEffect::PlotPurchaseDiscount(n) = effect {
                Some(n)
            } else {
                None
            }
        })
        .sum()
}
pub fn plot_purchase_discount(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    active_policy_effects(rules, game, actor)
        .filter_map(|effect| {
            if let PolicyEffect::PlotPurchaseDiscount(n) = effect {
                Some(*n)
            } else {
                None
            }
        })
        .sum()
}
pub fn resource_accumulation_bonus(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    key: &str,
) -> i32 {
    active_policy_effects(rules, game, actor)
        .filter_map(|e| {
            if let PolicyEffect::ResourceAccumulation(ks, n) = e {
                ks.iter().any(|candidate| candidate == key).then_some(n)
            } else {
                None
            }
        })
        .sum()
}
pub fn spaceport_resource_and_power(rules: &Ruleset, game: &Game, city: CityId) -> u32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if active_policy_effects(rules, game, c.owner)
        .any(|e| e == &PolicyEffect::SpaceportResourcesAndPower)
        && c.districts
            .iter()
            .filter_map(|d| game.districts.get(*d))
            .any(|d| crate::production::district_operational(d) && d.kind == "spaceport")
    {
        3
    } else {
        0
    }
}
pub fn spy_offensive_levels(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    active_policy_effects(rules, game, actor)
        .filter_map(|e| {
            if let PolicyEffect::SpyOffense(n) = e {
                Some(n)
            } else {
                None
            }
        })
        .sum()
}
pub fn spy_defensive_levels(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    active_policy_effects(rules, game, actor)
        .filter_map(|e| {
            if let PolicyEffect::SpyDefense(n) = e {
                Some(n)
            } else {
                None
            }
        })
        .sum()
}
pub fn spy_duration_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    active_policy_effects(rules, game, actor)
        .filter_map(|e| {
            if let PolicyEffect::SpyTimePercent(n) = e {
                Some(n)
            } else {
                None
            }
        })
        .sum()
}
pub fn spy_extra_boost(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    active_policy_effects(rules, game, actor).any(|e| e == &PolicyEffect::ExtraUndetectedTechBoost)
}
pub fn alliance_points_per_turn(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    active_policy_effects(rules, game, actor)
        .filter_map(|e| {
            if let PolicyEffect::AlliancePoints(n) = e {
                Some(n)
            } else {
                None
            }
        })
        .sum()
}
pub fn grievances_do_not_decay(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    active_policy_effects(rules, game, actor).any(|e| e == &PolicyEffect::NoGrievanceDecay)
}

pub(crate) const BIOSPHERE_KEY: &str = "biosphere";
pub(crate) const BIOSPHERE_APPEAL_PER_NEIGHBOR: i32 = 1;

/// Evaluate the installed rules' Wonder modifiers for a plot's Appeal.
pub fn appeal_bonus(rules: &Ruleset, game: &Game, plot: PlotId) -> i16 {
    let Some(p) = game.board.get(plot) else {
        return 0;
    };
    let Some(actor) = p.owner else { return 0 };
    let city = game
        .cities
        .iter()
        .find(|(_, c)| c.owner == actor && c.territory.contains(&plot))
        .map(|(id, _)| id);
    let mut marsh_sources = None;
    wonder_effects(rules, game, actor)
        .map(|(_, source, e)| match *e {
            WonderEffect::Appeal(n) => i64::from(n),
            WonderEffect::CityAppeal(n) if city == Some(source) => i64::from(n),
            WonderEffect::MarshAdjacentAppeal(n) => {
                let sources = marsh_sources.get_or_insert_with(|| {
                    crate::geography::marsh_adjacent_appeal_sources(game, plot, p)
                });
                i64::from(n) * i64::from(*sources)
            }
            _ => 0,
        })
        .sum::<i64>()
        .clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16
}
pub fn tourism_percent(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    source: TourismSource,
) -> i32 {
    let mut n = active_policy_effects(rules, game, actor)
        .filter_map(|e| {
            if let PolicyEffect::Tourism(s, n) = e {
                (*s == source).then_some(n)
            } else {
                None
            }
        })
        .sum::<i32>();
    for (_, wcity, e) in wonder_effects(rules, game, actor) {
        n += match *e {
            WonderEffect::Tourism(s, n) if s == source && wcity == city => n,
            WonderEffect::ReligiousTourism(n)
                if wcity == city && source == TourismSource::Relics =>
            {
                n
            }
            WonderEffect::SeasideResortTourism(n) if source == TourismSource::SeasideResorts => n,
            _ => 0,
        }
    }
    n
}
pub fn no_religious_tourism_penalty(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    wonder_effects(rules, game, actor)
        .any(|(_, _, e)| *e == WonderEffect::NoReligiousTourismPenalty)
}
pub fn archaeologist_open_borders(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    wonder_effects(rules, game, actor).any(|(_, _, e)| *e == WonderEffect::ArchaeologistBorders)
}
pub fn blocks_foreign_rock_bands(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    active_policy_effects(rules, game, actor).any(|e| e == &PolicyEffect::BlockForeignRockBands)
}
pub fn all_rock_band_promotions(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    active_policy_effects(rules, game, actor).any(|e| e == &PolicyEffect::AllRockBandPromotions)
}
/// Kilwa stacks its local +15 with the empire +15 when two city states share a type.
pub fn kilwa_city_yield_percent(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let mut counts: Vec<(crate::diplomacy::CityStateCategory, u32)> = Vec::new();
    for (&id, state) in &game.systems.diplomacy.city_states {
        if crate::diplomacy::suzerain(game, id) == Some(c.owner)
            && let Some(def) = crate::diplomacy::city_state_definition(state.identity.key())
        {
            if let Some((_, count)) = counts.iter_mut().find(|(k, _)| *k == def.category) {
                *count += 1
            } else {
                counts.push((def.category, 1))
            }
        }
    }
    let mut out = Yields::ZERO;
    for (kind, count) in counts {
        let n = wonder_effects(rules, game, c.owner)
            .filter_map(|(_, source, effect)| match *effect {
                WonderEffect::SuzerainYieldPercent(percent) => {
                    Some(i64::from(percent) * (i64::from(source == city) + i64::from(count >= 2)))
                }
                _ => None,
            })
            .sum::<i64>()
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        use crate::diplomacy::CityStateCategory;
        match kind {
            CityStateCategory::Scientific => {
                // Its local contribution remains a city modifier. The empire
                // contribution composes with recurring empire Science instead.
                out.science += wonder_effects(rules, game, c.owner)
                    .filter_map(|(_, source, effect)| match *effect {
                        WonderEffect::SuzerainYieldPercent(percent) if source == city => {
                            Some(i64::from(percent))
                        }
                        _ => None,
                    })
                    .sum::<i64>()
                    .clamp(i64::from(i32::MIN), i64::from(i32::MAX))
                    as i32;
            }
            CityStateCategory::Cultural => out.culture += n,
            CityStateCategory::Religious => out.faith += n,
            CityStateCategory::Trade => out.gold += n,
            CityStateCategory::Industrial | CityStateCategory::Militaristic => {}
        }
    }
    out
}

/// The Science portion of installed Kilwa effects that applies empire-wide.
pub fn kilwa_empire_science_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    let scientific = game
        .systems
        .diplomacy
        .city_states
        .iter()
        .filter(|(id, state)| {
            crate::diplomacy::suzerain(game, **id) == Some(actor)
                && crate::diplomacy::city_state_definition(state.identity.key())
                    .is_some_and(|d| d.category == crate::diplomacy::CityStateCategory::Scientific)
        })
        .take(2)
        .count();
    if scientific < 2 {
        return 0;
    }
    wonder_effects(rules, game, actor)
        .filter_map(|(_, _, effect)| match *effect {
            WonderEffect::SuzerainYieldPercent(percent) => Some(i64::from(percent)),
            _ => None,
        })
        .sum::<i64>()
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn kilwa_production_percent(rules: &Ruleset, game: &Game, city: CityId, item: &Production) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let category = match item {
        Production::Building(_) | Production::District { .. } | Production::Wonder { .. } => {
            crate::diplomacy::CityStateCategory::Industrial
        }
        _ => return 0,
    };
    let count = game
        .systems
        .diplomacy
        .city_states
        .iter()
        .filter(|(id, s)| {
            crate::diplomacy::suzerain(game, **id) == Some(c.owner)
                && crate::diplomacy::city_state_definition(s.identity.key())
                    .is_some_and(|d| d.category == category)
        })
        .count();
    if count == 0 {
        0
    } else {
        wonder_effects(rules, game, c.owner)
            .filter_map(|(_, source, effect)| match *effect {
                WonderEffect::SuzerainYieldPercent(percent) => {
                    Some(percent * (i32::from(source == city) + i32::from(count >= 2)))
                }
                _ => None,
            })
            .sum()
    }
}
pub(crate) fn award_earlier_era_kill(
    rules: &Ruleset,
    game: &mut Game,
    winner: UnitId,
    loser: UnitId,
) {
    let Some((winner, loser)) = game.units.get(winner).zip(game.units.get(loser)) else {
        return;
    };
    let Some((winning_unit, losing_unit)) = rules
        .units
        .get(&winner.kind)
        .zip(rules.units.get(&loser.kind))
    else {
        return;
    };
    if winner.hp <= 0 || winning_unit.era <= losing_unit.era {
        return;
    }
    let actor = winner.owner;
    let percent: i64 = active_policy_effects(rules, game, actor)
        .filter_map(|effect| match effect {
            PolicyEffect::KillEarlierEraGoldPercent(percent) => Some(i64::from(*percent)),
            _ => None,
        })
        .sum();
    let strength = losing_unit
        .melee
        .max(losing_unit.ranged)
        .max(losing_unit.bombard);
    let gold =
        i64::from(strength) * percent * i64::from(crate::environment::speed_percent(game)) / 100;
    if let Some(player) = game.players.get_mut(actor) {
        player.gold = (i64::from(player.gold) + if player.in_anarchy() { 0 } else { gold })
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    }
}

pub fn unit_production_cost_percent(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    key: &str,
) -> i32 {
    if land_unit_cost_applies(key, rules.units.get(key)) {
        land_unit_cost_increase(rules, game, actor)
    } else {
        0
    }
}

pub(crate) fn land_unit_cost_applies(key: &str, unit: Option<&UnitDef>) -> bool {
    key != "rock_band" && unit.is_some_and(|u| u.domain == Domain::Land)
}

pub(crate) fn land_unit_cost_increase(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    active_policy_effects(rules, game, actor)
        .filter_map(|e| {
            if let PolicyEffect::UnitProductionCostPercent(n) = e {
                Some(n)
            } else {
                None
            }
        })
        .sum()
}
/// One activation's territory-dependent movement allowance, without mutating units.
/// Apply after computing the ordinary allowance, on activation and initial deployment.
pub fn turn_start_movement_bonus(rules: &Ruleset, game: &Game, unit: UnitId) -> i32 {
    let Some(u) = game.units.get(unit) else {
        return 0;
    };
    let territory = game.board.get(u.plot).and_then(|p| p.owner);
    active_policy_effects(rules, game, u.owner)
        .map(|effect| match effect {
            PolicyEffect::MovementFriendly(amount) if territory == Some(u.owner) => *amount,
            PolicyEffect::MovementEnemy(amount)
                if territory
                    .is_some_and(|owner| crate::systems::is_at_war(game, u.owner, owner)) =>
            {
                *amount
            }
            _ => 0,
        })
        .sum()
}

/// Fixed national recurring policy income. Food/Production stay capital-local.
/// Real assigned envoys count at living typed city-states, including retained wartime envoys;
/// unassigned and virtual governor envoys do not. No persistent derived counter is stored.
pub fn policy_recurring_yields(rules: &Ruleset, game: &Game, actor: PlayerId) -> Yields {
    let Some(p) = game
        .players
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
    else {
        return Yields::ZERO;
    };
    let mut suzerain_count = None;
    let mut envoy_count = None;
    let mut totals = [0i64; 4];
    for effect in active_policy_effects(rules, game, actor) {
        let (rates, count) = match effect {
            PolicyEffect::SuzerainYields(y) => (
                [y.gold, y.science, y.culture, y.faith],
                *suzerain_count.get_or_insert_with(|| i64::from(suzerains(game, actor))),
            ),
            PolicyEffect::EnvoyGold(n) => (
                [*n, 0, 0, 0],
                *envoy_count.get_or_insert_with(|| {
                    p.envoys
                        .iter()
                        .filter(|(id, _)| {
                            game.players.get(**id).is_some_and(|target| {
                                target.alive && target.kind == PlayerKind::CityState
                            })
                        })
                        .fold(0i64, |sum, (_, n)| sum.saturating_add(i64::from(*n)))
                }),
            ),
            _ => continue,
        };
        for (total, rate) in totals.iter_mut().zip(rates) {
            *total = total.saturating_add(i64::from(rate).saturating_mul(count));
        }
    }
    let [gold, science, culture, faith] = totals
        .map(|n| p.generated_income(n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32));
    Yields {
        gold,
        science,
        culture,
        faith,
        ..Yields::ZERO
    }
}

fn policy_empire_percent(rules: &Ruleset, game: &Game, actor: PlayerId, culture: bool) -> i32 {
    let rate = active_policy_effects(rules, game, actor)
        .filter_map(|effect| match effect {
            PolicyEffect::SuzerainYieldPercent(y) => {
                Some(i64::from(if culture { y.culture } else { y.science }))
            }
            _ => None,
        })
        .fold(0i64, i64::saturating_add);
    if rate == 0 {
        return 0;
    }
    rate.saturating_mul(i64::from(suzerains(game, actor)))
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Installed policy effects whose Science contribution is empire-scoped.
pub fn policy_empire_science_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    policy_empire_percent(rules, game, actor, false)
}
/// Installed policy effects whose Culture contribution is empire-scoped.
pub fn policy_empire_culture_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    policy_empire_percent(rules, game, actor, true)
}
