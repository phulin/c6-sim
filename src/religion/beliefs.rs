use super::*;
use crate::civilization::{
    infrastructure,
    traits::{Trait, has as has_trait},
};
use crate::culture::Class;
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::modifier::{
    AdjacentPlotCondition, Adjustments, CityItemProductionModifier, DistrictAdjacencyRecipient,
    DistrictAdjacencyYieldCopy, DistrictAdjacencyYieldModifier, DistrictYieldModifier,
    DistrictYieldOperation, DistrictYieldRecipient, ItemProductionModifier, ItemProductionSelector,
    Operation, Recipient, RecipientCondition, RecipientFacts, RecipientKind, Rule,
    TradeRouteCondition, TradeRouteContext, Value, Values, YieldChannel, city_district_yields,
};
use crate::ordinary_content::{CityCondition, operating_building_definitions};
use crate::rules::{BeliefDef, BuildingDef, UnitClass, UnitDef};
use std::{collections::BTreeMap, sync::LazyLock};
fn stock_pantheon_plot_rule(id: BeliefId) -> Option<&'static Rule> {
    use crate::{modifier::Condition, rules::ResourceClass::*};
    use RecipientCondition::{
        AnyOf, AppealAtLeast, ExtractingResourceClass, Fact, HasFeature, OperatingImprovement,
        ResourceClass, VolcanicSoil,
    };
    use Value::{Culture, Faith, Food, Production};

    static RULES: LazyLock<BTreeMap<BeliefId, Rule>> = LazyLock::new(|| {
        let rule = |conditions, yields: &[Value]| Rule {
            recipient: RecipientKind::OwnedPlot,
            conditions,
            operations: yields.iter().copied().map(Operation::Add).collect(),
        };
        let improvement_yields = |kind: ImprovementKind, yields: &[Value]| {
            rule(vec![OperatingImprovement(kind)], yields)
        };
        BTreeMap::from([
            (
                BeliefId::GodOfTheSea,
                improvement_yields(ImprovementKind::FishingBoats, &[Production(100)]),
            ),
            (
                BeliefId::GodOfTheOpenSky,
                improvement_yields(ImprovementKind::Pasture, &[Culture(100)]),
            ),
            (
                BeliefId::GoddessOfTheHunt,
                improvement_yields(ImprovementKind::Camp, &[Food(100), Production(100)]),
            ),
            (
                BeliefId::StoneCircles,
                improvement_yields(ImprovementKind::Quarry, &[Faith(200)]),
            ),
            (
                BeliefId::GoddessOfFestivals,
                improvement_yields(ImprovementKind::Plantation, &[Culture(100)]),
            ),
            (
                BeliefId::ReligiousIdols,
                rule(
                    vec![
                        OperatingImprovement(ImprovementKind::Mine),
                        AnyOf(vec![
                            vec![ResourceClass(Bonus)],
                            vec![ResourceClass(Luxury)],
                        ]),
                    ],
                    &[Faith(200)],
                ),
            ),
            (
                BeliefId::GodOfCraftsmen,
                rule(
                    vec![ExtractingResourceClass(Strategic)],
                    &[Production(100), Faith(100)],
                ),
            ),
            (
                BeliefId::EarthGoddess,
                rule(vec![AppealAtLeast(4)], &[Faith(100)]),
            ),
            (
                BeliefId::FireGoddess,
                rule(
                    vec![AnyOf(vec![
                        vec![HasFeature(Feature::Geothermal)],
                        vec![VolcanicSoil],
                    ])],
                    &[Faith(200)],
                ),
            ),
            (
                BeliefId::LadyOfTheReedsAndMarshes,
                rule(
                    vec![AnyOf(vec![
                        vec![HasFeature(Feature::Marsh)],
                        vec![HasFeature(Feature::Oasis)],
                        vec![
                            HasFeature(Feature::Floodplains),
                            Fact(Condition::Terrain(Terrain::Desert)),
                        ],
                    ])],
                    &[Production(200)],
                ),
            ),
        ])
    });
    RULES.get(&id)
}

fn stock_pantheon_adjacency_modifier(
    id: BeliefId,
) -> Option<&'static DistrictAdjacencyYieldModifier> {
    use AdjacentPlotCondition as Adjacent;

    static MODIFIERS: LazyLock<BTreeMap<BeliefId, DistrictAdjacencyYieldModifier>> =
        LazyLock::new(|| {
            [
                (BeliefId::SacredPath, Adjacent::Feature(Feature::Rainforest)),
                (
                    BeliefId::DanceOfTheAurora,
                    Adjacent::Terrain(Terrain::Tundra),
                ),
                (BeliefId::DesertFolklore, Adjacent::Terrain(Terrain::Desert)),
            ]
            .into_iter()
            .map(|(key, adjacent)| {
                (
                    key,
                    DistrictAdjacencyYieldModifier {
                        recipient: DistrictAdjacencyRecipient::OwnedDistrictFamily(
                            DistrictKind::HolySite,
                        ),
                        adjacent,
                        operation: Operation::Add(Value::Faith(100)),
                    },
                )
            })
            .collect()
        });
    MODIFIERS.get(&id)
}

pub(crate) fn pantheon_adjacency_modifiers<'a>(
    rules: &'a Ruleset,
    pantheon: Option<&BeliefKey>,
    kind: DistrictKind,
    family: DistrictKind,
) -> impl Iterator<Item = &'a DistrictAdjacencyYieldModifier> {
    let modifiers = pantheon
        .map(|key| {
            rules
                .beliefs
                .get(key.as_str())
                .map(|belief| belief.adjacency_modifiers.as_slice())
                .filter(|modifiers| !modifiers.is_empty())
                .unwrap_or_else(|| {
                    key.id()
                        .and_then(stock_pantheon_adjacency_modifier)
                        .map(std::slice::from_ref)
                        .unwrap_or_default()
                })
        })
        .unwrap_or_default();
    let family = if kind == family || modifiers.is_empty() {
        family
    } else {
        rules
            .unique_districts
            .get(family)
            .and_then(|declaration| declaration.replaces)
            .and_then(|parent| infrastructure::district_root(rules, parent).ok())
            .unwrap_or(family)
    };
    modifiers
        .iter()
        .filter(move |modifier| modifier.applies_to(family))
}

fn stock_city_belief_rules(id: BeliefId) -> &'static [Rule] {
    use Operation::Add;
    use RecipientCondition::{City, CityOperatingDistrictOnRiver, CityPlacedSpecialtyDistricts};
    use Value::{Amenities, GreatPersonPoints, Housing};

    fn rule(condition: RecipientCondition, operations: Vec<Operation>) -> Rule {
        Rule {
            recipient: RecipientKind::City,
            conditions: vec![condition],
            operations,
        }
    }

    static RIVER_GODDESS: LazyLock<[Rule; 1]> = LazyLock::new(|| {
        [rule(
            CityOperatingDistrictOnRiver(DistrictKind::HolySite),
            vec![Add(Housing(2)), Add(Amenities(2))],
        )]
    });
    static ZEN_MEDITATION: LazyLock<[Rule; 1]> = LazyLock::new(|| {
        [rule(
            CityPlacedSpecialtyDistricts(2),
            vec![Add(Amenities(1))],
        )]
    });
    static DIVINE_SPARK: LazyLock<[Rule; 3]> = LazyLock::new(|| {
        let points = |condition, class| {
            rule(
                City(condition),
                vec![Add(GreatPersonPoints { class, amount: 100 })],
            )
        };
        [
            points(
                CityCondition::District(DistrictKind::HolySite),
                Class::Prophet,
            ),
            points(
                CityCondition::Building(BuildingKind::Library),
                Class::Scientist,
            ),
            points(
                CityCondition::Building(BuildingKind::Amphitheater),
                Class::Writer,
            ),
        ]
    });
    static CHORAL_MUSIC: LazyLock<[Rule; 2]> = LazyLock::new(|| {
        [BuildingKind::Shrine, BuildingKind::Temple].map(|key| Rule {
            recipient: RecipientKind::CityPerOperatingBuilding,
            conditions: vec![RecipientCondition::BuildingFamily(key.into())],
            operations: vec![Add(Value::IntrinsicBuildingYield {
                source: YieldChannel::Faith,
                target: YieldChannel::Culture,
            })],
        })
    });
    static DIVINE_INSPIRATION: LazyLock<[Rule; 1]> = LazyLock::new(|| {
        [Rule {
            recipient: RecipientKind::CityPerCompletedWonder,
            conditions: vec![],
            operations: vec![Add(Value::Faith(400))],
        }]
    });
    match id {
        BeliefId::RiverGoddess => RIVER_GODDESS.as_slice(),
        BeliefId::ZenMeditation => ZEN_MEDITATION.as_slice(),
        BeliefId::DivineSpark => DIVINE_SPARK.as_slice(),
        BeliefId::ChoralMusic => CHORAL_MUSIC.as_slice(),
        BeliefId::DivineInspiration => DIVINE_INSPIRATION.as_slice(),
        _ => &[],
    }
}

fn stock_follower_district_rule(id: BeliefId) -> Option<&'static Rule> {
    static WORK_ETHIC: LazyLock<Rule> = LazyLock::new(|| Rule {
        recipient: RecipientKind::District,
        conditions: vec![RecipientCondition::DistrictFamily(DistrictKind::HolySite)],
        operations: vec![Operation::Add(Value::DistrictAdjacencyYieldCopy(
            DistrictAdjacencyYieldCopy {
                source: YieldChannel::Faith,
                target: YieldChannel::Production,
            },
        ))],
    });
    match id {
        BeliefId::WorkEthic => Some(&WORK_ETHIC),
        _ => None,
    }
}

fn stock_trade_route_belief_rules(id: BeliefId) -> &'static [Rule] {
    static RELIGIOUS_COMMUNITY: LazyLock<[Rule; 2]> = LazyLock::new(|| {
        let rule = |recipient| Rule {
            recipient,
            conditions: vec![
                RecipientCondition::TradeRoute(TradeRouteCondition::OriginIsSourceCity),
                RecipientCondition::TradeRoute(TradeRouteCondition::International),
                RecipientCondition::TradeRouteDistrictFamily(DistrictKind::HolySite),
            ],
            operations: vec![Operation::Add(Value::Gold(200))],
        };
        [
            rule(RecipientKind::TradeRouteOriginPerOperatingDistrict),
            rule(RecipientKind::TradeRouteOriginPerOperatingBuilding),
        ]
    });
    match id {
        BeliefId::ReligiousCommunity => RELIGIOUS_COMMUNITY.as_slice(),
        _ => &[],
    }
}

pub(super) fn stock_pantheon_production_modifier(
    id: BeliefId,
) -> Option<&'static CityItemProductionModifier> {
    static CITY_PATRON_GODDESS: LazyLock<CityItemProductionModifier> =
        LazyLock::new(|| CityItemProductionModifier {
            conditions: vec![RecipientCondition::NoCompletedSpecialtyDistrict],
            item: ItemProductionModifier {
                selector: ItemProductionSelector::AllDistricts,
                operation: Operation::AddPercent(Value::Production(25)),
            },
        });
    static MONUMENT_TO_THE_GODS: LazyLock<CityItemProductionModifier> =
        LazyLock::new(|| CityItemProductionModifier {
            conditions: vec![],
            item: ItemProductionModifier {
                selector: ItemProductionSelector::Wonders {
                    from: Era::Ancient,
                    through: Era::Classical,
                },
                operation: Operation::AddPercent(Value::Production(15)),
            },
        });
    match id {
        BeliefId::CityPatronGoddess => Some(&CITY_PATRON_GODDESS),
        BeliefId::MonumentToTheGods => Some(&MONUMENT_TO_THE_GODS),
        _ => None,
    }
}

pub fn install_rules(rules: &mut Ruleset) {
    // Remove legacy placeholder effects for choices this implementation rejects.
    for belief in unsupported_beliefs() {
        rules.beliefs.remove(belief.key);
    }
    for key in [
        "church_property",
        "burial_grounds",
        "goddess_of_harvest",
        "oral_tradition",
        "goddess_of_protection",
    ] {
        rules.beliefs.remove(key);
    }
    for &id in BeliefId::ALL {
        let b = id.definition();
        let modifier_rules = if id == BeliefId::FeedTheWorld {
            [BuildingKind::Shrine, BuildingKind::Temple]
                .into_iter()
                .filter(|&key| rules.buildings.contains_key(key))
                .map(|key| Rule {
                    recipient: RecipientKind::City,
                    conditions: vec![RecipientCondition::City(CityCondition::Building(key))],
                    operations: vec![
                        Operation::Add(Value::Food(300)),
                        Operation::Add(Value::Housing(2)),
                    ],
                })
                .collect()
        } else {
            stock_pantheon_plot_rule(id)
                .into_iter()
                .chain(stock_city_belief_rules(id))
                .chain(stock_trade_route_belief_rules(id))
                .chain(stock_follower_district_rule(id))
                .filter(|rule| {
                    rule.conditions.iter().all(|condition| match condition {
                        RecipientCondition::OperatingImprovement(kind) => {
                            rules.improvements.contains_key(*kind)
                        }
                        RecipientCondition::CityOperatingDistrictOnRiver(kind)
                        | RecipientCondition::TradeRouteDistrictFamily(kind)
                        | RecipientCondition::DistrictFamily(kind) => {
                            rules.districts.contains_key(*kind)
                        }
                        RecipientCondition::City(condition) => {
                            crate::ordinary_content::city_condition_references_valid(
                                rules, condition,
                            )
                        }
                        RecipientCondition::BuildingFamily(kind) => {
                            rules.buildings.contains_key(*kind)
                        }
                        _ => true,
                    })
                })
                .cloned()
                .collect()
        };
        rules.beliefs.insert(
            b.key.into(),
            BeliefDef {
                name: b.name.into(),
                modifier_rules,
                item_production_modifiers: stock_pantheon_production_modifier(id)
                    .cloned()
                    .into_iter()
                    .collect(),
                adjacency_modifiers: stock_pantheon_adjacency_modifier(id)
                    .filter(|modifier| modifier.is_valid(rules))
                    .cloned()
                    .into_iter()
                    .collect(),
                founder_yield_modifiers: crate::modifier::stock_founder_yield_modifiers(b.key)
                    .iter()
                    .filter(|modifier| modifier.is_valid(rules))
                    .cloned()
                    .collect(),
                ..Default::default()
            },
        );
    }
    let inquisitor_strength = { 75 };
    for (kind, name, cost, strength, charges) in [
        ("missionary", "Missionary", 15000, 100, 3),
        ("apostle", "Apostle", 40000, 110, 3),
        ("guru", "Guru", 10000, 90, 3),
        ("inquisitor", "Inquisitor", 10000, inquisitor_strength, 3),
        ("great_prophet", "Great Prophet", 0, 0, 0),
    ] {
        rules.units.insert(
            kind.into(),
            UnitDef {
                worker: Default::default(),
                name: name.into(),
                acquisition: if kind == "great_prophet" {
                    crate::rules::UnitAcquisition::GrantedOnly
                } else {
                    crate::rules::UnitAcquisition::PurchaseOnly
                },
                class: if kind == "great_prophet" {
                    UnitClass::Civilian
                } else {
                    UnitClass::Religious
                },
                faith_cost: cost,
                movement: 4,
                sight: 2,
                melee: strength,
                charges,
                can_spread_religion: matches!(kind, "missionary" | "apostle"),
                ..Default::default()
            },
        );
    }
    rules.units.insert(
        "warrior_monk".into(),
        UnitDef {
            can_fortify: true,
            worker: Default::default(),
            attack_modes: vec![crate::rules::AttackMode::Melee],
            name: "Warrior Monk".into(),
            acquisition: crate::rules::UnitAcquisition::PurchaseOnly,
            class: UnitClass::Melee,
            era: Era::Medieval,
            faith_cost: 20000,
            movement: 3,
            sight: 2,
            melee: 40,
            ..Default::default()
        },
    );
    for (id, building) in WORSHIP_BUILDINGS {
        let mut yields = Yields {
            faith: 300,
            ..Yields::ZERO
        };
        match id {
            BeliefId::Gurdwara => yields.food = 200,
            BeliefId::MeetingHouse => yields.production = 200,
            BeliefId::Wat => yields.science = 200,
            BeliefId::Synagogue => yields.faith = 500,
            _ => {}
        }
        rules.buildings.insert(
            building,
            BuildingDef {
                name: id.definition().name.into(),
                district: DistrictKind::HolySite,
                cost: 19000,
                gold_cost: 0,
                yields,
                amenities: i32::from(id == BeliefId::Stupa),
                housing: i32::from(id == BeliefId::Gurdwara),
                prerequisite_building: Some(BuildingKind::Temple),
                mutually_exclusive_buildings: WORSHIP_BUILDINGS
                    .into_iter()
                    .filter_map(|(_, kind)| (kind != building).then_some(kind))
                    .collect(),
                ..Default::default()
            },
        );
    }
}

pub(super) const WORSHIP_BUILDINGS: [(BeliefId, BuildingKind); 9] = [
    (BeliefId::Gurdwara, BuildingKind::Gurdwara),
    (BeliefId::MeetingHouse, BuildingKind::MeetingHouse),
    (BeliefId::Mosque, BuildingKind::Mosque),
    (BeliefId::Pagoda, BuildingKind::Pagoda),
    (BeliefId::Synagogue, BuildingKind::Synagogue),
    (BeliefId::Wat, BuildingKind::Wat),
    (BeliefId::Stupa, BuildingKind::Stupa),
    (BeliefId::Cathedral, BuildingKind::Cathedral),
    (BeliefId::DarEMehr, BuildingKind::DarEMehr),
];

pub(crate) fn worship_building(id: BeliefId) -> Option<BuildingKind> {
    WORSHIP_BUILDINGS
        .into_iter()
        .find_map(|(belief, building)| (belief == id).then_some(building))
}

pub(crate) fn is_worship_building(building: BuildingKind) -> bool {
    worship_id(building).is_some()
}

fn worship_id(kind: BuildingKind) -> Option<BeliefId> {
    WORSHIP_BUILDINGS
        .into_iter()
        .find_map(|(id, building)| (building == kind).then_some(id))
}

pub(super) fn pantheon(game: &Game, owner: PlayerId, id: BeliefId) -> bool {
    game.players
        .get(owner)
        .and_then(|player| player.pantheon.as_ref())
        .and_then(BeliefKey::id)
        == Some(id)
}

fn active_pantheon<'r, 'g>(
    rules: &'r Ruleset,
    game: &'g Game,
    owner: PlayerId,
) -> Option<(&'g BeliefKey, &'r BeliefDef)> {
    let key = game.players.get(owner)?.pantheon.as_ref()?;
    Some((key, rules.beliefs.get(key.as_str())?))
}

pub(super) fn plot_yields(rules: &Ruleset, game: &Game, owner: PlayerId, plot: PlotId) -> Yields {
    let Some((key, belief)) = active_pantheon(rules, game, owner) else {
        return Yields::ZERO;
    };
    let modifiers = if belief.modifier_rules.is_empty() {
        // Older rulesets omit typed rules for the stock plot-yield Pantheons.
        let Some(rule) = key.id().and_then(stock_pantheon_plot_rule) else {
            return Yields::ZERO;
        };
        std::slice::from_ref(rule)
    } else {
        &belief.modifier_rules
    };
    crate::modifier::pantheon_plot_yields(rules, game, owner, plot, modifiers)
}

fn matching_city_belief_rules<'a: 'f, 'f>(
    rules: &'f Ruleset,
    game: &'f Game,
    city: CityId,
    candidates: impl Iterator<Item = (&'static str, &'a Rule)> + 'f,
) -> impl Iterator<Item = (&'static str, &'a Rule)> + 'f {
    let facts = std::cell::LazyCell::new(move || {
        RecipientFacts::resolve(rules, game, Recipient::City(city))
    });
    candidates.filter(move |(_, rule)| {
        facts
            .as_ref()
            .is_some_and(|facts| facts.matches_local_city_rule(game, rule))
    })
}

fn selected_city_rules<'a>(
    id: BeliefId,
    belief: &'a BeliefDef,
    recipient: RecipientKind,
    selects: fn(Operation) -> bool,
) -> impl Iterator<Item = &'a Rule> + use<'a> {
    let selects_rule = move |rule: &&Rule| {
        rule.recipient == recipient && rule.operations.iter().copied().any(selects)
    };
    let mut remaining = belief.modifier_rules.iter();
    let first = remaining.find(selects_rule);
    // Legacy definitions may declare other effects while relying on this stock city channel.
    if first.is_none() {
        remaining = stock_city_belief_rules(id).iter();
    }
    first.into_iter().chain(remaining.filter(selects_rule))
}

fn pantheon_city_rules<'a>(
    rules: &'a Ruleset,
    game: &Game,
    owner: PlayerId,
    selects: fn(Operation) -> bool,
) -> impl Iterator<Item = (&'static str, &'a Rule)> + use<'a> {
    active_pantheon(rules, game, owner)
        .and_then(|(key, belief)| {
            let id = key.id().filter(|id| id.category() == Category::Pantheon)?;
            Some((id, belief))
        })
        .into_iter()
        .flat_map(move |(id, belief)| {
            selected_city_rules(id, belief, RecipientKind::City, selects)
                .map(move |rule| (id.key(), rule))
        })
}

pub(super) fn city_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let mut y = Yields::ZERO;
    let Some(c) = game.cities.get(city) else {
        return y;
    };
    let surviving = game.systems.religion.surviving_dar_e_mehr.contains(&city)
        && game.cities.get(city).is_some_and(|c| {
            c.districts.iter().any(|id| {
                game.districts.get(*id).is_some_and(|d| {
                    d.pillaged && d.buildings.is_unpillaged(BuildingKind::DarEMehr)
                })
            })
        });
    if surviving {
        y.faith += 300;
    }
    if (building(rules, game, city, BuildingKind::DarEMehr) || surviving)
        && let Some(since) = game.systems.religion.dar_e_mehr_since.get(&city)
    {
        y.faith += (game.world.era as i32 - *since as i32).max(0) * 100;
    }
    let benefits = FollowerBenefits::new(rules, game, c);
    benefits.add_completed_wonder_yields(city, &mut y);
    for (_, _, adjustments) in benefits.building_modifiers(
        city,
        |operation| matches!(operation, Operation::Add(value) if value.is_yield()),
    ) {
        y += adjustments.add.yields;
    }
    benefits.add_intrinsic_building_yields(city, &mut y);
    y += city_district_yields(rules, game, c, benefits.district_yield_modifiers());
    y
}

pub(crate) fn add_follower_trade_yields(
    rules: &Ruleset,
    game: &Game,
    origin: &City,
    route: TradeRouteContext,
    out: &mut Yields,
) {
    if !route.is_international() || origin.religion_followers.is_empty() {
        return;
    }
    let benefits = FollowerBenefits::new(rules, game, origin);
    for (id, belief) in benefits.active_definitions() {
        let mut remaining = belief.modifier_rules.iter();
        let first = remaining.find(|rule| rule.counts_trade_route_infrastructure());
        // Older definitions omit the stock Trade Route channel, even if they have city rules.
        if first.is_none() {
            remaining = stock_trade_route_belief_rules(id).iter();
        }
        for rule in first
            .into_iter()
            .chain(remaining.filter(|rule| rule.counts_trade_route_infrastructure()))
        {
            route.add_counted_gold_rule(rules, game, rule, out);
        }
    }
}

/// Auxiliary contextual effects used by the shared yield/economy layer.
pub(crate) fn housing_sources(evaluation: &mut crate::query::housing::HousingEvaluator<'_, '_>) {
    use crate::query::housing::{HousingEffect, HousingSource};
    let rules = evaluation.rules;
    let game = evaluation.game;
    let city = evaluation.city_id;
    let c = evaluation.city;
    for (key, rule) in matching_city_belief_rules(
        rules,
        game,
        city,
        pantheon_city_rules(rules, game, c.owner, |operation| {
            matches!(operation, Operation::Add(Value::Housing(_)))
        }),
    ) {
        evaluation.add(
            HousingSource::Pantheon(key),
            HousingEffect::Flat(Adjustments::from_operations(&rule.operations).add.housing),
        );
    }
    let benefits = FollowerBenefits::new(rules, game, c);
    for (belief, building, adjustments) in benefits.building_modifiers(city, |operation| {
        matches!(operation, Operation::Add(Value::Housing(_)))
    }) {
        evaluation.add(
            HousingSource::FollowerBelief { belief, building },
            HousingEffect::Flat(adjustments.add.housing),
        );
    }
}
pub fn housing(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    crate::query::housing::subset_whole(rules, game, city, housing_sources)
}
pub fn amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let follower = FollowerBenefits::new(rules, game, c);
    let selects = |operation| matches!(operation, Operation::Add(Value::Amenities(_)));
    matching_city_belief_rules(
        rules,
        game,
        city,
        pantheon_city_rules(rules, game, c.owner, selects)
            .chain(follower.modifier_rules(RecipientKind::City, selects)),
    )
    .map(|(_, rule)| Adjustments::from_operations(&rule.operations).add.amenities)
    .fold(0, i32::saturating_add)
}

pub(crate) fn great_person_points<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
) -> impl Iterator<Item = (Class, i32)> + 'a {
    let candidates = game.cities.get(city).into_iter().flat_map(|city| {
        pantheon_city_rules(rules, game, city.owner, |operation| {
            operation.great_person_points().is_some()
        })
    });
    matching_city_belief_rules(rules, game, city, candidates).flat_map(|(_, rule)| {
        rule.operations
            .iter()
            .filter_map(|operation| operation.great_person_points())
    })
}

pub fn great_person_bonus(rules: &Ruleset, game: &Game, city: CityId, class: &str) -> i32 {
    let class = class.strip_prefix("great_").unwrap_or(class);
    great_person_points(rules, game, city)
        .filter_map(|(kind, amount)| (kind.key() == class).then_some(amount))
        .fold(0, i32::saturating_add)
}
pub fn border_growth_percent(game: &Game, owner: PlayerId) -> i32 {
    if pantheon(game, owner, BeliefId::ReligiousSettlements) {
        15
    } else {
        0
    }
}
pub fn population_growth_percent(game: &Game, city: CityId) -> i32 {
    if game
        .cities
        .get(city)
        .is_some_and(|c| pantheon(game, c.owner, BeliefId::FertilityRites))
    {
        10
    } else {
        0
    }
}
pub fn allows_building_faith_purchase(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    building_key: BuildingKind,
) -> bool {
    if !game.cities.contains(city) {
        return false;
    }
    if let Some(belief) = worship_base(rules, building_key) {
        return city_has_worship_belief(game, city, belief);
    }
    follower_belief_active(rules, game, city, "jesuit_education")
        && [
            BuildingKind::Library,
            BuildingKind::University,
            BuildingKind::ResearchLab,
            BuildingKind::Amphitheater,
            BuildingKind::ArtMuseum,
            BuildingKind::ArchaeologicalMuseum,
            BuildingKind::BroadcastCenter,
        ]
        .iter()
        .any(|base| crate::civilization::is_building(rules, building_key, *base))
}

pub(crate) fn righteousness_worship_discount(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    building: BuildingKind,
) -> i32 {
    let eligible = || {
        let belief = worship_base(rules, building)?;
        let id = majority(game.cities.get(city)?)?;
        let faith = game.world.religions.get(id)?;
        faith.beliefs.contains_id(belief).then_some(())?;
        let founder = game.players.get(faith.founder)?;
        has_trait(rules, founder, Trait::Righteousness).then_some(90)
    };
    eligible().unwrap_or_default()
}

fn worship_base(rules: &Ruleset, key: BuildingKind) -> Option<BeliefId> {
    infrastructure::fold_building_ancestors(rules, key, None, |best, kind| {
        if let Some(id) = worship_id(kind) {
            *best = Some(best.map_or(id, |best: BeliefId| best.min(id)));
        }
    })
    .ok()?
    .1
}
fn city_has_worship_belief(game: &Game, city: CityId, belief: BeliefId) -> bool {
    game.cities
        .get(city)
        .and_then(majority)
        .is_some_and(|religion| has(game, religion, belief))
}
pub fn worship_building_allowed(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: BuildingKind,
) -> bool {
    worship_base(rules, key).is_none_or(|belief| city_has_worship_belief(game, city, belief))
}

/// Current Gathering Storm roster has consumers for every catalog entry.
pub fn unsupported_beliefs() -> Vec<Belief> {
    Vec::new()
}

pub(crate) fn represented_religions<'a>(
    game: &'a Game,
    city: &'a City,
) -> impl Iterator<Item = &'a Religion> + Clone {
    city.religion_followers
        .iter()
        .filter_map(|(&id, &count)| (count > 0).then(|| game.world.religions.get(id)).flatten())
}

struct FollowerBenefits<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    city: &'a City,
    majority: Option<&'a Religion>,
    dharma: bool,
}

impl<'a> FollowerBenefits<'a> {
    fn new(rules: &'a Ruleset, game: &'a Game, city: &'a City) -> Self {
        let dharma = !city.religion_followers.is_empty()
            && game
                .players
                .get(city.owner)
                .is_some_and(|p| has_trait(rules, p, Trait::Dharma));
        Self {
            rules,
            game,
            city,
            majority: if dharma {
                None
            } else {
                majority(city).and_then(|id| game.world.religions.get(id))
            },
            dharma,
        }
    }

    fn active_religions(&self) -> impl Iterator<Item = &'a Religion> + Clone {
        self.majority.into_iter().chain(
            self.dharma
                .then(|| represented_religions(self.game, self.city))
                .into_iter()
                .flatten(),
        )
    }

    fn includes(&self, id: BeliefId) -> bool {
        id.category() == Category::Follower
            && self
                .active_religions()
                .any(|religion| religion.beliefs.contains_id(id))
            && self.rules.beliefs.contains_key(id.key())
    }

    fn active_definitions(&self) -> impl Iterator<Item = (BeliefId, &'a BeliefDef)> + Clone {
        let mut seen = BeliefSet::default();
        self.active_religions()
            .flat_map(|religion| religion.beliefs.iter_ids())
            .filter(|id| id.category() == Category::Follower)
            .filter(move |&id| !self.dharma || seen.insert_id(id))
            .filter_map(|id| Some((id, self.rules.beliefs.get(id.key())?)))
    }

    fn district_yield_modifiers(&self) -> impl Iterator<Item = DistrictYieldModifier> + Clone {
        self.active_definitions().flat_map(|(id, belief)| {
            let mut authored = belief
                .modifier_rules
                .iter()
                .filter_map(Rule::follower_district_adjacency_copy);
            let first = authored.next();
            // Older definitions can supply rules in other channels and omit this stock rule.
            let fallback = if first.is_none() {
                stock_follower_district_rule(id).and_then(Rule::follower_district_adjacency_copy)
            } else {
                None
            };
            first
                .into_iter()
                .chain(authored)
                .chain(fallback)
                .map(|(family, copy)| DistrictYieldModifier {
                    recipient: DistrictYieldRecipient::OperationalFamily(family),
                    operation: DistrictYieldOperation::CopyAdjacency {
                        source: copy.source,
                        target: copy.target,
                    },
                })
        })
    }

    fn modifier_rules(
        &self,
        recipient: RecipientKind,
        selects: fn(Operation) -> bool,
    ) -> impl Iterator<Item = (&'static str, &'a Rule)> {
        self.active_definitions().flat_map(move |(id, installed)| {
            selected_city_rules(id, installed, recipient, selects).map(move |rule| (id.key(), rule))
        })
    }

    fn building_modifiers(
        &self,
        city: CityId,
        selects: fn(Operation) -> bool,
    ) -> impl Iterator<Item = (&'a str, BuildingKind, Adjustments)> {
        matching_city_belief_rules(
            self.rules,
            self.game,
            city,
            self.modifier_rules(RecipientKind::City, selects)
                .filter(|(_, rule)| rule.follower_building().is_some()),
        )
        .filter_map(|(belief, rule)| {
            let building = rule.follower_building()?;
            let adjustments = Adjustments::from_operations(&rule.operations);
            Some((belief, building, adjustments))
        })
    }

    fn add_completed_wonder_yields(&self, city: CityId, out: &mut Yields) {
        let mut per_wonder = Yields::ZERO;
        for (_, rule) in self.modifier_rules(
            RecipientKind::CityPerCompletedWonder,
            |operation| matches!(operation, Operation::Add(value) if value.is_yield()),
        ) {
            if rule.conditions.is_empty() {
                per_wonder += Adjustments::from_operations(&rule.operations).add.yields;
            }
        }
        if per_wonder != Yields::ZERO {
            for _ in self.game.world.wonders.values().filter(|&&id| id == city) {
                *out += per_wonder;
            }
        }
    }

    fn add_intrinsic_building_yields(&self, city: CityId, out: &mut Yields) {
        let modifiers: Vec<_> = self
            .modifier_rules(RecipientKind::CityPerOperatingBuilding, |operation| {
                matches!(
                    operation,
                    Operation::Add(Value::IntrinsicBuildingYield { .. })
                )
            })
            .filter_map(|(_, rule)| Some((rule.operating_building_family()?, &rule.operations)))
            .collect();
        if modifiers.is_empty() {
            return;
        }
        let mut bonus = Values::default();
        for (_, _, actual, def) in operating_building_definitions(self.rules, self.game, city) {
            for &(family, operations) in &modifiers {
                if crate::civilization::is_building(self.rules, actual, family) {
                    for &operation in operations {
                        if let Operation::Add(Value::IntrinsicBuildingYield { source, target }) =
                            operation
                        {
                            bonus.add(target.value(source.amount(def.yields)));
                        }
                    }
                }
            }
        }
        *out += bonus.yields;
    }
}

/// Each installed follower belief contributes once from eligible religions.
pub fn follower_belief_active(rules: &Ruleset, game: &Game, city: CityId, key: &str) -> bool {
    BeliefId::from_key(key)
        .zip(game.cities.get(city))
        .is_some_and(|(id, c)| FollowerBenefits::new(rules, game, c).includes(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worship_replacement_uses_the_first_catalog_match_in_a_valid_chain() {
        let mut rules = Ruleset::default();
        install_rules(&mut rules);
        assert_eq!(
            worship_base(&rules, BuildingKind::Mosque).unwrap(),
            BeliefId::Mosque
        );
        assert!(worship_base(&rules, BuildingKind::Palace).is_none());

        let replacement = |parent: BuildingKind| crate::civilization::UniqueBuilding {
            constructible: true,
            civilization: None,
            leader: None,
            replaces: Some(parent.into()),
        };
        rules
            .buildings
            .insert(BuildingKind::Shrine, BuildingDef::default());
        for (key, parent) in [
            (BuildingKind::Shrine, BuildingKind::Mosque),
            (BuildingKind::Mosque, BuildingKind::Gurdwara),
            (BuildingKind::Gurdwara, BuildingKind::Wat),
        ] {
            rules
                .unique_content
                .buildings
                .insert(key.into(), replacement(parent));
        }
        assert_eq!(
            worship_base(&rules, BuildingKind::Shrine).unwrap(),
            BeliefId::Gurdwara
        );

        let wat = rules.buildings.remove(BuildingKind::Wat).unwrap();
        assert!(worship_base(&rules, BuildingKind::Wat).is_none());
        assert!(worship_base(&rules, BuildingKind::Shrine).is_none());
        rules.buildings.insert(BuildingKind::Wat, wat);

        rules
            .unique_content
            .buildings
            .insert(BuildingKind::Wat, replacement(BuildingKind::Mosque));
        assert!(worship_base(&rules, BuildingKind::Shrine).is_none());
    }
}
