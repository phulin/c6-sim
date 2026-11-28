//! Government and diplomatic infrastructure: public Standard-speed facts.
use super::*;
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::GovernmentKind;
use crate::research::membership::{CivicId, TechnologyId};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InfrastructureEffect {
    GovernorTitle,
    SettlerProduction(i32),
    NewCityBuilder,
    GovernorHousing(i32),
    GovernorAmenities(i32),
    UngovernedLoyalty(i32),
    CaptureProduction { percent: i32, turns: u32 },
    Favor(i32),
    LevyDiscount(i32),
    LevyCombat(i32),
    FaithLandPurchase,
    PillageFaith,
    SpyCapacity(u32),
    SpyOffense(i32),
    KillHealing(i32),
    BuilderProject,
    GreatWorkSlots(u32),
    Influence(i32),
    EnemySpyLevel(i32),
    CapturedSpyScience(i32),
    PreserveGrove,
    PreserveSanctuary,
}
#[derive(Clone, Debug)]
pub struct InfrastructureRule {
    pub key: BuildingKind,
    pub name: &'static str,
    pub district: DistrictKind,
    pub cost: i32,
    pub purchase: i32,
    pub maintenance: i32,
    pub tier: u8,
    pub technology: Option<TechnologyId>,
    pub civic: Option<CivicId>,
    pub prerequisites: &'static [BuildingKind],
    pub exclusive: &'static [BuildingKind],
    pub effects: &'static [InfrastructureEffect],
}
use InfrastructureEffect::*;
const T1: &[BuildingKind] = &[
    BuildingKind::AncestralHall,
    BuildingKind::AudienceChamber,
    BuildingKind::WarlordsThrone,
];
const T2: &[BuildingKind] = &[
    BuildingKind::ForeignMinistry,
    BuildingKind::GrandMastersChapel,
    BuildingKind::IntelligenceAgency,
    BuildingKind::QueensBibliotheque,
];
const T3: &[BuildingKind] = &[
    BuildingKind::RoyalSociety,
    BuildingKind::WarDepartment,
    BuildingKind::NationalHistoryMuseum,
];
pub const INFRASTRUCTURE: &[InfrastructureRule] = &[
    InfrastructureRule {
        key: BuildingKind::QueensBibliotheque,
        name: "Queen's Bibliotheque",
        district: DistrictKind::GovernmentPlaza,
        cost: 21700,
        purchase: 0,
        maintenance: 200,
        tier: 2,
        technology: None,
        civic: None,
        prerequisites: T1,
        exclusive: T2,
        effects: &[GovernorTitle],
    },
    InfrastructureRule {
        key: BuildingKind::AncestralHall,
        name: "Ancestral Hall",
        district: DistrictKind::GovernmentPlaza,
        cost: 15000,
        purchase: 0,
        maintenance: 100,
        tier: 1,
        technology: None,
        civic: None,
        prerequisites: &[],
        exclusive: T1,
        effects: &[GovernorTitle, SettlerProduction(50), NewCityBuilder],
    },
    InfrastructureRule {
        key: BuildingKind::AudienceChamber,
        name: "Audience Chamber",
        district: DistrictKind::GovernmentPlaza,
        cost: 15000,
        purchase: 0,
        maintenance: 100,
        tier: 1,
        technology: None,
        civic: None,
        prerequisites: &[],
        exclusive: T1,
        effects: &[
            GovernorTitle,
            GovernorHousing(4),
            GovernorAmenities(2),
            UngovernedLoyalty(-2),
        ],
    },
    InfrastructureRule {
        key: BuildingKind::WarlordsThrone,
        name: "Warlord's Throne",
        district: DistrictKind::GovernmentPlaza,
        cost: 15000,
        purchase: 0,
        maintenance: 100,
        tier: 1,
        technology: None,
        civic: None,
        prerequisites: &[],
        exclusive: T1,
        effects: &[
            GovernorTitle,
            CaptureProduction {
                percent: 20,
                turns: 5,
            },
        ],
    },
    InfrastructureRule {
        key: BuildingKind::ForeignMinistry,
        name: "Foreign Ministry",
        district: DistrictKind::GovernmentPlaza,
        cost: 29000,
        purchase: 0,
        maintenance: 200,
        tier: 2,
        technology: None,
        civic: None,
        prerequisites: T1,
        exclusive: T2,
        effects: &[GovernorTitle, Favor(3), LevyDiscount(50), LevyCombat(4)],
    },
    InfrastructureRule {
        key: BuildingKind::GrandMastersChapel,
        name: "Grand Master's Chapel",
        district: DistrictKind::GovernmentPlaza,
        cost: 29000,
        purchase: 0,
        maintenance: 200,
        tier: 2,
        technology: None,
        civic: None,
        prerequisites: T1,
        exclusive: T2,
        effects: &[GovernorTitle, FaithLandPurchase, PillageFaith],
    },
    InfrastructureRule {
        key: BuildingKind::IntelligenceAgency,
        name: "Intelligence Agency",
        district: DistrictKind::GovernmentPlaza,
        cost: 29000,
        purchase: 0,
        maintenance: 200,
        tier: 2,
        technology: None,
        civic: None,
        prerequisites: T1,
        exclusive: T2,
        effects: &[GovernorTitle, SpyCapacity(1), SpyOffense(1)],
    },
    InfrastructureRule {
        key: BuildingKind::RoyalSociety,
        name: "Royal Society",
        district: DistrictKind::GovernmentPlaza,
        cost: 44000,
        purchase: 0,
        maintenance: 300,
        tier: 3,
        technology: None,
        civic: None,
        prerequisites: T2,
        exclusive: T3,
        effects: &[GovernorTitle, BuilderProject],
    },
    InfrastructureRule {
        key: BuildingKind::WarDepartment,
        name: "War Department",
        district: DistrictKind::GovernmentPlaza,
        cost: 44000,
        purchase: 0,
        maintenance: 300,
        tier: 3,
        technology: None,
        civic: None,
        prerequisites: T2,
        exclusive: T3,
        effects: &[GovernorTitle, KillHealing(20)],
    },
    InfrastructureRule {
        key: BuildingKind::NationalHistoryMuseum,
        name: "National History Museum",
        district: DistrictKind::GovernmentPlaza,
        cost: 44000,
        purchase: 0,
        maintenance: 300,
        tier: 3,
        technology: None,
        civic: None,
        prerequisites: T2,
        exclusive: T3,
        effects: &[GovernorTitle, GreatWorkSlots(4)],
    },
    InfrastructureRule {
        key: BuildingKind::Consulate,
        name: "Consulate",
        district: DistrictKind::DiplomaticQuarter,
        cost: 15000,
        purchase: 60000,
        maintenance: 100,
        tier: 0,
        technology: Some(TechnologyId::Mathematics),
        civic: None,
        prerequisites: &[],
        exclusive: &[],
        effects: &[Influence(200), EnemySpyLevel(1)],
    },
    InfrastructureRule {
        key: BuildingKind::Chancery,
        name: "Chancery",
        district: DistrictKind::DiplomaticQuarter,
        cost: 29000,
        purchase: 116000,
        maintenance: 200,
        tier: 0,
        technology: None,
        civic: Some(CivicId::DiplomaticService),
        prerequisites: &[BuildingKind::Consulate],
        exclusive: &[],
        effects: &[Influence(300), CapturedSpyScience(5000)],
    },
    InfrastructureRule {
        key: BuildingKind::Grove,
        name: "Grove",
        district: DistrictKind::Preserve,
        cost: 15000,
        purchase: 60000,
        maintenance: 0,
        tier: 0,
        technology: None,
        civic: Some(CivicId::Mysticism),
        prerequisites: &[],
        exclusive: &[],
        effects: &[PreserveGrove],
    },
    InfrastructureRule {
        key: BuildingKind::Sanctuary,
        name: "Sanctuary",
        district: DistrictKind::Preserve,
        cost: 44000,
        purchase: 176000,
        maintenance: 0,
        tier: 0,
        technology: None,
        civic: Some(CivicId::Conservation),
        prerequisites: &[BuildingKind::Grove],
        exclusive: &[],
        effects: &[PreserveSanctuary],
    },
];
pub fn infrastructure_rule(key: BuildingKind) -> Option<&'static InfrastructureRule> {
    INFRASTRUCTURE.iter().find(|r| r.key == key)
}
pub(super) fn install(rules: &mut Ruleset) {
    for d in INFRASTRUCTURE {
        if d.key == BuildingKind::QueensBibliotheque {
            continue;
        }
        rules.buildings.insert(
            d.key,
            BuildingDef {
                name: d.name.into(),
                district: d.district,
                cost: d.cost,
                gold_cost: d.purchase,
                maintenance: d.maintenance,
                prerequisite_building: if d.prerequisites.len() == 1 {
                    Some(d.prerequisites[0])
                } else {
                    None
                },
                prerequisite_building_any: if d.prerequisites.len() > 1 {
                    d.prerequisites.to_vec()
                } else {
                    Vec::new()
                },
                mutually_exclusive_buildings: d
                    .exclusive
                    .iter()
                    .copied()
                    .filter(|s| *s != d.key)
                    .collect(),
                requirements: Requirements {
                    technology: d.technology,
                    civic: d.civic,
                    resource: None,
                },
                ..BuildingDef::default()
            },
        );
    }
}
/// Check each declared building ancestor, bounding traversal for malformed cycles.
fn any_building_ancestor(
    rules: &Ruleset,
    mut actual: BuildingKind,
    mut matches: impl FnMut(BuildingKind) -> bool,
) -> bool {
    for _ in 0..=rules.unique_content.buildings.len() {
        if matches(actual) {
            return true;
        }
        let Some(next) = rules
            .unique_content
            .buildings
            .get(actual)
            .and_then(|u| u.replaces)
        else {
            return false;
        };
        actual = next;
    }
    false
}
pub fn government_plaza_district(rules: &Ruleset, key: DistrictKind) -> bool {
    district_has_ancestor(rules, key, DistrictKind::GovernmentPlaza)
}
pub(crate) fn diplomatic_quarter_district(rules: &Ruleset, key: DistrictKind) -> bool {
    district_has_ancestor(rules, key, DistrictKind::DiplomaticQuarter)
}
/// Whether `ancestor` is `actual` or a district it replaces, bounded for malformed cycles.
fn district_has_ancestor(
    rules: &Ruleset,
    mut actual: DistrictKind,
    ancestor: DistrictKind,
) -> bool {
    for _ in 0..=rules.unique_districts.len() {
        if actual == ancestor {
            return true;
        }
        let Some(next) = rules.unique_districts.get(actual).and_then(|u| u.replaces) else {
            return false;
        };
        actual = next;
    }
    false
}
/// A bounded known infrastructure profile, including multistep replacements.
pub fn installed_infrastructure_rule(
    rules: &Ruleset,
    key: BuildingKind,
) -> Option<&'static InfrastructureRule> {
    // If several ancestors have profiles, the first in the table wins.
    let mut first = INFRASTRUCTURE.len();
    any_building_ancestor(rules, key, |ancestor| {
        if let Some(index) = INFRASTRUCTURE[..first]
            .iter()
            .position(|d| d.key == ancestor)
        {
            first = index;
        }
        first == 0
    });
    INFRASTRUCTURE.get(first)
}
pub fn government_tier(rules: &Ruleset, kind: Option<GovernmentKind>) -> u8 {
    kind.and_then(|kind| rules.governments.get(kind))
        .map_or(0, |d| d.tier)
}
pub fn building_allowed(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: BuildingKind,
) -> Result<(), String> {
    building_allowed_with_river(rules, game, city, key, |plot| {
        game.board.get(plot).is_some_and(|p| p.river)
    })
}

pub(crate) fn building_allowed_with_river(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: BuildingKind,
    has_river: impl Fn(PlotId) -> bool,
) -> Result<(), String> {
    super::ordinary_building_allowed_with_river(rules, game, city, key, has_river)?;
    let Some(d) = installed_infrastructure_rule(rules, key) else {
        return Ok(());
    };
    let c = game.cities.get(city).ok_or("unknown infrastructure city")?;
    if d.tier
        > government_tier(
            rules,
            game.players
                .get(c.owner)
                .ok_or("unknown infrastructure owner")?
                .government,
        )
    {
        return Err("government tier too low for building".into());
    }
    if d.tier > 0
        && game
            .cities
            .iter()
            .filter(|(id, other)| *id != city && other.owner == c.owner)
            .any(|(id, _)| super::effects::has_installed_building(rules, game, id, key))
    {
        return Err("government building already exists in empire".into());
    }
    Ok(())
}
pub fn infrastructure_effects<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = (CityId, InfrastructureEffect)> + 'a {
    game.cities
        .iter()
        .filter(move |(_, c)| c.owner == actor)
        .flat_map(move |(id, _)| {
            INFRASTRUCTURE
                .iter()
                .filter(move |d| super::has_building(rules, game, id, d.key))
                .flat_map(move |d| d.effects.iter().copied().map(move |e| (id, e)))
        })
}

pub(crate) fn infrastructure_favor(rules: &Ruleset, game: &Game, actor: PlayerId) -> i64 {
    let building_favor = infrastructure_effects(rules, game, actor)
        .filter_map(|(_, effect)| match effect {
            Favor(amount) => Some(i64::from(amount)),
            _ => None,
        })
        .sum::<i64>();
    let has_quarter = game.cities.iter().any(|(id, city)| {
        city.owner == actor
            && super::city_condition(
                rules,
                game,
                id,
                &CityCondition::District(DistrictKind::DiplomaticQuarter),
            )
    });
    building_favor
        + if has_quarter {
            incoming_mission_favor(game, actor)
        } else {
            0
        }
}

fn incoming_mission_favor(game: &Game, actor: PlayerId) -> i64 {
    use crate::diplomacy::directed_key;

    let state = &game.systems.diplomacy;
    game.players
        .iter()
        .filter(|(partner, player)| {
            let incoming = directed_key(*partner, actor);
            let outgoing = directed_key(actor, *partner);
            *partner != actor
                && player.alive
                && player.kind == PlayerKind::Major
                && state.missions.contains_key(&incoming)
                && !crate::systems::is_at_war(game, actor, *partner)
                && ![incoming, outgoing].iter().any(|key| {
                    state
                        .denouncements
                        .get(key)
                        .is_some_and(|d| d.until > game.turn)
                })
        })
        .count() as i64
}

pub(crate) fn infrastructure_housing_sources(
    evaluation: &mut crate::query::housing::HousingEvaluator<'_, '_>,
) {
    use crate::query::housing::{HousingEffect, HousingSource};
    if evaluation.city.governor.is_none() {
        return;
    }
    let game = evaluation.game;
    let owner = evaluation.city.owner;
    for definition in INFRASTRUCTURE {
        for &effect in definition.effects {
            let GovernorHousing(amount) = effect else {
                continue;
            };
            for (city, _) in game.cities.iter().filter(|(_, city)| city.owner == owner) {
                evaluation.add(
                    HousingSource::GovernmentInfrastructure {
                        city,
                        building: definition.key,
                    },
                    HousingEffect::GovernmentInfrastructure {
                        amount,
                        source: city,
                        building: definition.key,
                    },
                );
            }
        }
    }
}
pub fn infrastructure_housing(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    crate::query::housing::subset_whole(rules, game, city, infrastructure_housing_sources)
}
pub fn infrastructure_amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if c.governor.is_none() {
        return 0;
    }
    infrastructure_effects(rules, game, c.owner)
        .filter_map(|(_, e)| {
            if let GovernorAmenities(n) = e {
                Some(n)
            } else {
                None
            }
        })
        .sum()
}
pub(crate) fn ungoverned_loyalty(rules: &Ruleset, game: &Game, owner: PlayerId) -> i32 {
    ungoverned_loyalty_with(game, owner, |city, key| {
        super::city_condition(rules, game, city, &CityCondition::Building(key))
    })
}

fn ungoverned_loyalty_with(
    game: &Game,
    owner: PlayerId,
    operational_building: impl Fn(CityId, BuildingKind) -> bool,
) -> i32 {
    let Some(player) = game.players.get(owner) else {
        return 0;
    };
    INFRASTRUCTURE
        .iter()
        .filter_map(|definition| {
            let amount = definition.effects.iter().find_map(|effect| match *effect {
                UngovernedLoyalty(amount) => Some(amount),
                _ => None,
            })?;
            player
                .cities
                .iter()
                .copied()
                .any(|city| {
                    game.cities.get(city).is_some_and(|c| c.owner == owner)
                        && operational_building(city, definition.key)
                })
                .then_some(amount)
        })
        .sum()
}

/// Building Loyalty for callers without ruleset context.
pub fn infrastructure_loyalty(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city).filter(|c| c.governor.is_none()) else {
        return 0;
    };
    ungoverned_loyalty_with(game, c.owner, |city, key| {
        game.cities.get(city).is_some_and(|c| {
            c.districts.iter().any(|&id| {
                game.districts
                    .get(id)
                    .is_some_and(|d| d.building_operational(key))
            })
        })
    })
}

pub(crate) fn city_infrastructure_loyalty(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    ungoverned: i32,
) -> i32 {
    let plaza = super::city_condition(
        rules,
        game,
        city,
        &CityCondition::District(DistrictKind::GovernmentPlaza),
    );
    let governed = super::city_condition(rules, game, city, &CityCondition::Governor);
    8 * i32::from(plaza) + if governed { 0 } else { ungoverned }
}
/// The shared capture bonus for the legacy non-unit rate path.
pub fn infrastructure_production_percent(
    _rules: &Ruleset,
    game: &Game,
    city: CityId,
    item: &Production,
) -> i32 {
    if matches!(item, Production::Unit(_)) {
        return 0;
    }
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if game
        .systems
        .ordinary_content
        .capture_production_until
        .get(&c.owner)
        .is_some_and(|until| *until > game.turn)
    {
        20
    } else {
        0
    }
}
pub fn infrastructure_plot_yields(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let Some(p) = game.board.get(plot) else {
        return Yields::ZERO;
    };
    if p.improvement.is_some() || p.district.is_some() || p.city.is_some() || p.wonder.is_some() {
        return Yields::ZERO;
    }
    let mut out = Yields::ZERO;
    for d in c
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .filter(|d| {
            !d.pillaged
                && crate::civilization::is_district(rules, d.kind, DistrictKind::Preserve)
                && game.board.distance(d.plot, plot) == Some(1)
        })
    {
        if d.building_operational(BuildingKind::Grove) {
            if crate::geography::appeal_value(game, plot) >= 4 {
                out += Yields {
                    food: 200,
                    faith: 200,
                    culture: 200,
                    ..Yields::ZERO
                }
            } else if crate::geography::appeal_value(game, plot) >= 2 {
                out += Yields {
                    food: 100,
                    faith: 100,
                    ..Yields::ZERO
                }
            }
        }
        if d.building_operational(BuildingKind::Sanctuary) {
            if crate::geography::appeal_value(game, plot) >= 4 {
                out += Yields {
                    science: 200,
                    gold: 200,
                    production: 200,
                    ..Yields::ZERO
                }
            } else if crate::geography::appeal_value(game, plot) >= 2 {
                out += Yields {
                    science: 100,
                    gold: 100,
                    ..Yields::ZERO
                }
            }
        }
    }
    out
}
/// Grand Master's Chapel Faith awards in hundredths.
#[derive(Clone, Copy, Debug)]
pub struct InfrastructureParameters {
    pub chapel_improvement_faith: i32,
    pub chapel_district_faith: i32,
}
pub const INFRASTRUCTURE_PARAMETERS: InfrastructureParameters = InfrastructureParameters {
    chapel_improvement_faith: 1500,
    chapel_district_faith: 3000,
};
pub fn chapel_pillage_faith(rules: &Ruleset, game: &Game, actor: PlayerId, district: bool) -> i32 {
    if !infrastructure_effects(rules, game, actor)
        .any(|(_, e)| e == InfrastructureEffect::PillageFaith)
    {
        return 0;
    }
    if district {
        INFRASTRUCTURE_PARAMETERS.chapel_district_faith
    } else {
        INFRASTRUCTURE_PARAMETERS.chapel_improvement_faith
    }
}

// Intelligence Agency and Consulate have no ordinary civilization replacements.
// Read their typed ability table without requiring a Ruleset in public spy queries.
fn active_spy_infrastructure(
    game: &Game,
    actor: PlayerId,
) -> impl Iterator<Item = (CityId, InfrastructureEffect)> + '_ {
    game.districts
        .iter()
        .filter(move |(_, d)| {
            !d.pillaged && game.cities.get(d.city).is_some_and(|c| c.owner == actor)
        })
        .flat_map(move |(_, d)| {
            d.operating_buildings()
                .filter_map(|key| infrastructure_rule(key))
                .flat_map(move |definition| {
                    definition
                        .effects
                        .iter()
                        .copied()
                        .map(move |effect| (d.city, effect))
                })
        })
}
/// Extra offensive spy levels from active infrastructure, excluding policy levels.
pub fn spy_building_offense(game: &Game, actor: PlayerId) -> i32 {
    active_spy_infrastructure(game, actor)
        .filter_map(|(_, effect)| {
            if let InfrastructureEffect::SpyOffense(levels) = effect {
                Some(levels)
            } else {
                None
            }
        })
        .sum()
}
/// Consulate security in its own city and the owner's cities with Encampments.
/// The Diplomatic Quarter's separate district-adjacency protection belongs to espionage.
/// This rules-free helper retains the exact-kind lookup used by existing callers.
pub fn spy_city_security(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let encampment = c
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .any(|d| !d.pillaged && d.kind == DistrictKind::Encampment);
    consulate_security(game, city, c.owner, encampment)
}

pub(crate) fn spy_city_security_with_rules(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let encampment = city_condition(
        rules,
        game,
        city,
        &CityCondition::District(DistrictKind::Encampment),
    );
    consulate_security(game, city, c.owner, encampment)
}

fn consulate_security(game: &Game, city: CityId, owner: PlayerId, encampment: bool) -> i32 {
    active_spy_infrastructure(game, owner)
        .filter_map(|(source, effect)| match effect {
            InfrastructureEffect::EnemySpyLevel(levels) if source == city || encampment => {
                Some(levels)
            }
            _ => None,
        })
        .max()
        .unwrap_or(0)
}
/// Science hundredths awarded for a captured/killed spy; rank zero is a Recruit.
/// The authoritative espionage transition applies this amount once.
pub fn spy_capture_science(game: &Game, captor: PlayerId, rank: u8) -> i32 {
    active_spy_infrastructure(game, captor)
        .filter_map(|(_, effect)| {
            if let InfrastructureEffect::CapturedSpyScience(science) = effect {
                Some(science)
            } else {
                None
            }
        })
        .max()
        .unwrap_or(0)
        .saturating_mul(i32::from(rank) + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{civilization::UniqueBuilding, model::BuildingKind::*};

    #[test]
    fn installed_profile_preserves_declaration_precedence_and_bounded_ancestry() {
        let mut rules = Ruleset::stock();
        for (key, parent) in [
            (Granary, Sewer),
            (Sewer, ForeignMinistry),
            (ForeignMinistry, QueensBibliotheque),
            (QueensBibliotheque, ForeignMinistry),
            (Monument, Monument),
        ] {
            rules.unique_content.buildings.insert(
                key,
                UniqueBuilding {
                    constructible: true,
                    replaces: Some(parent),
                    ..UniqueBuilding::default()
                },
            );
        }

        for (key, expected) in [
            (Granary, Some(QueensBibliotheque)),
            (ForeignMinistry, Some(QueensBibliotheque)),
            (Monument, None),
            (Palace, None),
            (WaterMill, None),
        ] {
            assert_eq!(
                installed_infrastructure_rule(&rules, key).map(|profile| profile.key),
                expected,
                "{key}",
            );
        }
    }
}
