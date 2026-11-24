use super::*;
use crate::civilization::{
    ContentKind, infrastructure,
    traits::{Trait, has as has_trait},
};
use crate::culture::Class;
use crate::modifier::{
    AdjacentPlotCondition, Adjustments, CityItemProductionModifier, DistrictAdjacencyRecipient,
    DistrictAdjacencyYieldCopy, DistrictAdjacencyYieldModifier, DistrictYieldModifier,
    DistrictYieldOperation, DistrictYieldRecipient, ItemProductionModifier,
    ItemProductionSelector, Operation, Recipient, RecipientCondition, RecipientFacts,
    RecipientKind, Rule, TradeRouteCondition, TradeRouteContext, Value, Values,
    YieldChannel, city_district_yields,
};
use crate::ordinary_content::{CityCondition, operating_building_definitions};
use crate::rules::{BeliefDef, BuildingDef, UnitClass, UnitDef};
use std::{collections::BTreeMap, sync::LazyLock};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Category {
    Pantheon,
    Founder,
    Follower,
    Worship,
    Enhancer,
}
#[derive(Clone, Copy, Debug)]
pub struct Belief {
    pub key: &'static str,
    pub name: &'static str,
    pub category: Category,
}
const fn worship(key: &'static str, name: &'static str) -> Belief {
    Belief {
        key,
        name,
        category: Category::Worship,
    }
}

const WORSHIP_BELIEFS: &[Belief] = &[
    worship("gurdwara", "Gurdwara"),
    worship("meeting_house", "Meeting House"),
    worship("mosque", "Mosque"),
    worship("pagoda", "Pagoda"),
    worship("synagogue", "Synagogue"),
    worship("wat", "Wat"),
    worship("stupa", "Stupa"),
    worship("cathedral", "Cathedral"),
    worship("dar_e_mehr", "Dar-e Mehr"),
];

fn definitions() -> impl Iterator<Item = Belief> {
    use Category::*;
    let belief = |(key, name, category)| Belief {
        key,
        name,
        category,
    };
    [
        ("city_patron_goddess", "City Patron Goddess", Pantheon),
        ("god_of_healing", "God of Healing", Pantheon),
        ("god_of_war", "God of War", Pantheon),
        ("god_of_the_forge", "God of the Forge", Pantheon),
        ("initiation_rites", "Initiation Rites", Pantheon),
        ("monument_to_the_gods", "Monument to the Gods", Pantheon),
        ("papal_primacy", "Papal Primacy", Founder),
        ("holy_waters", "Holy Waters", Enhancer),
        ("reliquaries", "Reliquaries", Follower),
        ("warrior_monks", "Warrior Monks", Follower),
        ("crusade", "Crusade", Enhancer),
        ("defender_of_the_faith", "Defender of the Faith", Enhancer),
        ("missionary_zeal", "Missionary Zeal", Enhancer),
        ("religious_colonization", "Religious Colonization", Enhancer),
        ("divine_spark", "Divine Spark", Pantheon),
        ("religious_settlements", "Religious Settlements", Pantheon),
        ("fertility_rites", "Fertility Rites", Pantheon),
        ("god_of_the_sea", "God of the Sea", Pantheon),
        ("god_of_the_open_sky", "God of the Open Sky", Pantheon),
        ("goddess_of_the_hunt", "Goddess of the Hunt", Pantheon),
        ("stone_circles", "Stone Circles", Pantheon),
        ("religious_idols", "Religious Idols", Pantheon),
        ("river_goddess", "River Goddess", Pantheon),
        ("earth_goddess", "Earth Goddess", Pantheon),
        ("fire_goddess", "Fire Goddess", Pantheon),
        ("sacred_path", "Sacred Path", Pantheon),
        ("dance_of_the_aurora", "Dance of the Aurora", Pantheon),
        ("desert_folklore", "Desert Folklore", Pantheon),
        ("god_of_craftsmen", "God of Craftsmen", Pantheon),
        ("goddess_of_festivals", "Goddess of Festivals", Pantheon),
        (
            "lady_of_the_reeds_and_marshes",
            "Lady of the Reeds and Marshes",
            Pantheon,
        ),
        ("tithe", "Tithe", Founder),
        (
            "cross_cultural_dialogue",
            "Cross-Cultural Dialogue",
            Founder,
        ),
        ("world_church", "World Church", Founder),
        ("pilgrimage", "Pilgrimage", Founder),
        ("stewardship", "Stewardship", Founder),
        ("lay_ministry", "Lay Ministry", Founder),
        ("sacred_places", "Sacred Places", Founder),
        ("religious_unity", "Religious Unity", Founder),
        ("feed_the_world", "Feed the World", Follower),
        ("divine_inspiration", "Divine Inspiration", Follower),
        ("work_ethic", "Work Ethic", Follower),
        ("religious_community", "Religious Community", Follower),
        ("zen_meditation", "Zen Meditation", Follower),
        ("choral_music", "Choral Music", Follower),
        ("jesuit_education", "Jesuit Education", Follower),
    ]
    .iter()
    .copied()
    .map(belief)
    .chain(WORSHIP_BELIEFS.iter().copied())
    .chain(
        [
            ("holy_order", "Holy Order", Enhancer),
            ("scripture", "Scripture", Enhancer),
            ("itinerant_preachers", "Itinerant Preachers", Enhancer),
            ("monastic_isolation", "Monastic Isolation", Enhancer),
        ]
        .iter()
        .copied()
        .map(belief),
    )
}
/// Only selectable beliefs with implemented effects are registered.
pub fn beliefs() -> Vec<Belief> {
    definitions().collect()
}

pub(super) fn definition(key: &str) -> Option<Belief> {
    definitions().find(|belief| belief.key == key)
}

fn stock_pantheon_plot_rule(key: &str) -> Option<&'static Rule> {
    use crate::{modifier::Condition, rules::ResourceClass::*};
    use RecipientCondition::{
        AnyOf, AppealAtLeast, ExtractingResourceClass, Fact, HasFeature, OperatingImprovement,
        ResourceClass, VolcanicSoil,
    };
    use Value::{Culture, Faith, Food, Production};

    static RULES: LazyLock<BTreeMap<&str, Rule>> = LazyLock::new(|| {
        let rule = |conditions, yields: &[Value]| Rule {
            recipient: RecipientKind::OwnedPlot,
            conditions,
            operations: yields.iter().copied().map(Operation::Add).collect(),
        };
        let improvement_yields =
            |kind: &str, yields: &[Value]| rule(vec![OperatingImprovement(kind.into())], yields);
        BTreeMap::from([
            (
                "god_of_the_sea",
                improvement_yields("fishing_boats", &[Production(100)]),
            ),
            (
                "god_of_the_open_sky",
                improvement_yields("pasture", &[Culture(100)]),
            ),
            (
                "goddess_of_the_hunt",
                improvement_yields("camp", &[Food(100), Production(100)]),
            ),
            ("stone_circles", improvement_yields("quarry", &[Faith(200)])),
            (
                "goddess_of_festivals",
                improvement_yields("plantation", &[Culture(100)]),
            ),
            (
                "religious_idols",
                rule(
                    vec![
                        OperatingImprovement("mine".into()),
                        AnyOf(vec![
                            vec![ResourceClass(Bonus)],
                            vec![ResourceClass(Luxury)],
                        ]),
                    ],
                    &[Faith(200)],
                ),
            ),
            (
                "god_of_craftsmen",
                rule(
                    vec![ExtractingResourceClass(Strategic)],
                    &[Production(100), Faith(100)],
                ),
            ),
            ("earth_goddess", rule(vec![AppealAtLeast(4)], &[Faith(100)])),
            (
                "fire_goddess",
                rule(
                    vec![AnyOf(vec![
                        vec![HasFeature(Feature::Geothermal)],
                        vec![VolcanicSoil],
                    ])],
                    &[Faith(200)],
                ),
            ),
            (
                "lady_of_the_reeds_and_marshes",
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
    RULES.get(key)
}

fn stock_pantheon_adjacency_modifier(key: &str) -> Option<&'static DistrictAdjacencyYieldModifier> {
    use AdjacentPlotCondition as Adjacent;

    static MODIFIERS: LazyLock<BTreeMap<&str, DistrictAdjacencyYieldModifier>> =
        LazyLock::new(|| {
            [
                ("sacred_path", Adjacent::Feature(Feature::Rainforest)),
                ("dance_of_the_aurora", Adjacent::Terrain(Terrain::Tundra)),
                ("desert_folklore", Adjacent::Terrain(Terrain::Desert)),
            ]
            .into_iter()
            .map(|(key, adjacent)| {
                (
                    key,
                    DistrictAdjacencyYieldModifier {
                        recipient: DistrictAdjacencyRecipient::OwnedDistrictFamily(
                            "holy_site".into(),
                        ),
                        adjacent,
                        operation: Operation::Add(Value::Faith(100)),
                    },
                )
            })
            .collect()
        });
    MODIFIERS.get(key)
}

pub(crate) fn pantheon_adjacency_modifiers<'a>(
    rules: &'a Ruleset,
    pantheon: Option<&str>,
    kind: &str,
    family: &'a str,
) -> impl Iterator<Item = &'a DistrictAdjacencyYieldModifier> {
    let modifiers = pantheon
        .map(|key| {
            rules
                .beliefs
                .get(key)
                .map(|belief| belief.adjacency_modifiers.as_slice())
                .filter(|modifiers| !modifiers.is_empty())
                .unwrap_or_else(|| {
                    stock_pantheon_adjacency_modifier(key)
                        .map(std::slice::from_ref)
                        .unwrap_or_default()
                })
        })
        .unwrap_or_default();
    let family = if kind == family || modifiers.is_empty() {
        family
    } else {
        rules
            .unique_content
            .get(family)
            .and_then(|declaration| declaration.replaces.as_deref())
            .and_then(|parent| infrastructure::root(rules, ContentKind::District, parent).ok())
            .unwrap_or(family)
    };
    modifiers
        .iter()
        .filter(move |modifier| modifier.applies_to(family))
}

fn stock_city_belief_rules(key: &str) -> &'static [Rule] {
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
            CityOperatingDistrictOnRiver("holy_site".into()),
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
            points(CityCondition::District("holy_site".into()), Class::Prophet),
            points(CityCondition::Building("library".into()), Class::Scientist),
            points(
                CityCondition::Building("amphitheater".into()),
                Class::Writer,
            ),
        ]
    });
    static CHORAL_MUSIC: LazyLock<[Rule; 2]> = LazyLock::new(|| {
        ["shrine", "temple"].map(|key| Rule {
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
    match key {
        "river_goddess" => RIVER_GODDESS.as_slice(),
        "zen_meditation" => ZEN_MEDITATION.as_slice(),
        "divine_spark" => DIVINE_SPARK.as_slice(),
        "choral_music" => CHORAL_MUSIC.as_slice(),
        "divine_inspiration" => DIVINE_INSPIRATION.as_slice(),
        _ => &[],
    }
}

fn stock_follower_district_rule(key: &str) -> Option<&'static Rule> {
    static WORK_ETHIC: LazyLock<Rule> = LazyLock::new(|| Rule {
        recipient: RecipientKind::District,
        conditions: vec![RecipientCondition::DistrictFamily("holy_site".into())],
        operations: vec![Operation::Add(Value::DistrictAdjacencyYieldCopy(
            DistrictAdjacencyYieldCopy {
                source: YieldChannel::Faith,
                target: YieldChannel::Production,
            },
        ))],
    });
    match key {
        "work_ethic" => Some(&WORK_ETHIC),
        _ => None,
    }
}

fn stock_trade_route_belief_rules(key: &str) -> &'static [Rule] {
    static RELIGIOUS_COMMUNITY: LazyLock<[Rule; 2]> = LazyLock::new(|| {
        let rule = |recipient| Rule {
            recipient,
            conditions: vec![
                RecipientCondition::TradeRoute(TradeRouteCondition::OriginIsSourceCity),
                RecipientCondition::TradeRoute(TradeRouteCondition::International),
                RecipientCondition::TradeRouteDistrictFamily("holy_site".into()),
            ],
            operations: vec![Operation::Add(Value::Gold(200))],
        };
        [
            rule(RecipientKind::TradeRouteOriginPerOperatingDistrict),
            rule(RecipientKind::TradeRouteOriginPerOperatingBuilding),
        ]
    });
    match key {
        "religious_community" => RELIGIOUS_COMMUNITY.as_slice(),
        _ => &[],
    }
}

pub(super) fn stock_pantheon_production_modifier(
    key: &str,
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
    match key {
        "city_patron_goddess" => Some(&CITY_PATRON_GODDESS),
        "monument_to_the_gods" => Some(&MONUMENT_TO_THE_GODS),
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
    for b in beliefs() {
        let modifier_rules = if b.key == "feed_the_world" {
            ["shrine", "temple"]
                .into_iter()
                .filter(|&key| rules.buildings.contains_key(key))
                .map(|key| Rule {
                    recipient: RecipientKind::City,
                    conditions: vec![RecipientCondition::City(CityCondition::Building(
                        key.into(),
                    ))],
                    operations: vec![
                        Operation::Add(Value::Food(300)),
                        Operation::Add(Value::Housing(2)),
                    ],
                })
                .collect()
        } else {
            stock_pantheon_plot_rule(b.key)
                .into_iter()
                .chain(stock_city_belief_rules(b.key))
                .chain(stock_trade_route_belief_rules(b.key))
                .chain(stock_follower_district_rule(b.key))
                .filter(|rule| {
                    rule.conditions.iter().all(|condition| match condition {
                        RecipientCondition::OperatingImprovement(kind) => {
                            rules.improvements.contains_key(kind)
                        }
                        RecipientCondition::CityOperatingDistrictOnRiver(kind)
                        | RecipientCondition::TradeRouteDistrictFamily(kind)
                        | RecipientCondition::DistrictFamily(kind) => {
                            rules.districts.contains_key(kind)
                        }
                        RecipientCondition::City(condition) => {
                            crate::ordinary_content::city_condition_references_valid(
                                rules, condition,
                            )
                        }
                        RecipientCondition::BuildingFamily(kind) => {
                            rules.buildings.contains_key(kind)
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
                item_production_modifiers: stock_pantheon_production_modifier(b.key)
                    .cloned()
                    .into_iter()
                    .collect(),
                adjacency_modifiers: stock_pantheon_adjacency_modifier(b.key)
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
    let inquisitor_strength = if rules.id == crate::content::STOCK_RULESET_ID {
        75
    } else {
        70
    };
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
    for b in WORSHIP_BELIEFS {
        let mut yields = Yields {
            faith: 300,
            ..Yields::ZERO
        };
        match b.key {
            "gurdwara" => yields.food = 200,
            "meeting_house" => yields.production = 200,
            "wat" => yields.science = 200,
            "synagogue" => yields.faith = 500,
            _ => {}
        }
        rules.buildings.insert(
            b.key.into(),
            BuildingDef {
                name: b.name.into(),
                district: "holy_site".into(),
                cost: 19000,
                gold_cost: 0,
                yields,
                amenities: i32::from(b.key == "stupa"),
                housing: i32::from(b.key == "gurdwara"),
                prerequisite_building: Some("temple".into()),
                mutually_exclusive_buildings: WORSHIP_BELIEFS
                    .iter()
                    .filter(|other| other.key != b.key)
                    .map(|other| other.key.into())
                    .collect(),
                ..Default::default()
            },
        );
    }
}
fn pantheon(game: &Game, owner: PlayerId, key: &str) -> bool {
    game.players
        .get(owner)
        .is_some_and(|p| p.pantheon.as_deref() == Some(key))
}
fn active_pantheon<'a>(
    rules: &'a Ruleset,
    game: &Game,
    owner: PlayerId,
) -> Option<(&'a str, &'a BeliefDef)> {
    let key = game.players.get(owner)?.pantheon.as_deref()?;
    let (key, definition) = rules.beliefs.get_key_value(key)?;
    Some((key, definition))
}

pub(super) fn plot_yields(rules: &Ruleset, game: &Game, owner: PlayerId, plot: PlotId) -> Yields {
    let Some((key, belief)) = active_pantheon(rules, game, owner) else {
        return Yields::ZERO;
    };
    let modifiers = if belief.modifier_rules.is_empty() {
        // Older rulesets omit typed rules for the stock plot-yield Pantheons.
        let Some(rule) = stock_pantheon_plot_rule(key) else {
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
    key: &str,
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
        remaining = stock_city_belief_rules(key).iter();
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
        .into_iter()
        .flat_map(move |(key, belief)| {
            let catalog = std::cell::LazyCell::new(move || {
                definition(key).filter(|belief| belief.category == Category::Pantheon)
            });
            selected_city_rules(key, belief, RecipientKind::City, selects)
                .filter_map(move |rule| Some((catalog.as_ref()?.key, rule)))
        })
}

fn follower_catalog_key(key: &str) -> Option<&'static str> {
    static KEYS: LazyLock<Vec<&str>> = LazyLock::new(|| {
        definitions()
            .filter(|belief| belief.category == Category::Follower)
            .map(|belief| belief.key)
            .collect()
    });
    KEYS.iter().copied().find(|candidate| *candidate == key)
}

pub(super) fn city_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let mut y = Yields::ZERO;
    let Some(c) = game.cities.get(city) else {
        return y;
    };
    let surviving = game.systems.religion.surviving_dar_e_mehr.contains(&city)
        && game.cities.get(city).is_some_and(|c| {
            c.districts.iter().any(|id| {
                game.districts
                    .get(*id)
                    .is_some_and(|d| d.pillaged && d.buildings.is_unpillaged("dar_e_mehr"))
            })
        });
    if surviving {
        y.faith += 300;
    }
    if (building(rules, game, city, "dar_e_mehr") || surviving)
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
    for (key, belief) in benefits.active_definitions() {
        let mut remaining = belief.modifier_rules.iter();
        let first = remaining.find(|rule| rule.counts_trade_route_infrastructure());
        // Older definitions omit the stock Trade Route channel, even if they have city rules.
        if first.is_none() {
            remaining = stock_trade_route_belief_rules(key).iter();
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
    if pantheon(game, owner, "religious_settlements") {
        15
    } else {
        0
    }
}
pub fn population_growth_percent(game: &Game, city: CityId) -> i32 {
    if game
        .cities
        .get(city)
        .is_some_and(|c| pantheon(game, c.owner, "fertility_rites"))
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
    building_key: &str,
) -> bool {
    if !game.cities.contains(city) {
        return false;
    }
    if let Some(belief) = worship_base(rules, building_key) {
        return city_has_worship_belief(game, city, belief);
    }
    follower_belief_active(rules, game, city, "jesuit_education")
        && [
            "library",
            "university",
            "research_lab",
            "amphitheater",
            "art_museum",
            "archaeological_museum",
            "broadcast_center",
        ]
        .iter()
        .any(|base| {
            crate::civilization::is_kind(
                rules,
                crate::civilization::ContentKind::Building,
                building_key,
                base,
            )
        })
}

pub(crate) fn righteousness_worship_discount(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    building: &str,
) -> i32 {
    let eligible = || {
        let belief = worship_base(rules, building)?;
        let id = majority(game.cities.get(city)?)?;
        let faith = game.world.religions.get(id)?;
        faith.beliefs.contains(belief.key).then_some(())?;
        let founder = game.players.get(faith.founder)?;
        has_trait(rules, founder, Trait::Righteousness).then_some(90)
    };
    eligible().unwrap_or_default()
}

fn worship_base(rules: &Ruleset, key: &str) -> Option<Belief> {
    let catalog_position = |key: &str| WORSHIP_BELIEFS.iter().position(|belief| belief.key == key);
    // A key without a replacement declaration can match only itself.
    if !rules.unique_content.contains_key(key) {
        let index = catalog_position(key)?;
        return rules
            .buildings
            .contains_key(key)
            .then_some(WORSHIP_BELIEFS[index]);
    }
    // Validate the chain through its root before looking for the earliest catalog match.
    infrastructure::root(rules, ContentKind::Building, key).ok()?;
    std::iter::successors(Some(key), |&ancestor| {
        rules.unique_content.get(ancestor)?.replaces.as_deref()
    })
    .filter_map(catalog_position)
    .min()
    .map(|index| WORSHIP_BELIEFS[index])
}
fn city_has_worship_belief(game: &Game, city: CityId, belief: Belief) -> bool {
    game.cities
        .get(city)
        .and_then(majority)
        .is_some_and(|religion| has(game, religion, belief.key))
}
pub fn worship_building_allowed(rules: &Ruleset, game: &Game, city: CityId, key: &str) -> bool {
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

    fn includes(&self, key: &str) -> bool {
        self.active_religions()
            .any(|religion| religion.beliefs.contains(key))
            && self.rules.beliefs.contains_key(key)
            && definition(key).is_some_and(|belief| belief.category == Category::Follower)
    }

    fn active_definitions(&self) -> impl Iterator<Item = (&'static str, &'a BeliefDef)> + Clone {
        let mut seen = BTreeSet::new();
        self.active_religions()
            .flat_map(|religion| &religion.beliefs)
            .filter_map(|key| follower_catalog_key(key))
            .filter(move |&key| !self.dharma || seen.insert(key))
            .filter_map(|key| Some((key, self.rules.beliefs.get(key)?)))
    }

    fn district_yield_modifiers(&self) -> impl Iterator<Item = DistrictYieldModifier<'a>> + Clone {
        self.active_definitions().flat_map(|(key, belief)| {
            let mut authored = belief
                .modifier_rules
                .iter()
                .filter_map(Rule::follower_district_adjacency_copy);
            let first = authored.next();
            // Older definitions can supply rules in other channels and omit this stock rule.
            let fallback = if first.is_none() {
                stock_follower_district_rule(key).and_then(Rule::follower_district_adjacency_copy)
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
        self.active_definitions().flat_map(move |(key, installed)| {
            selected_city_rules(key, installed, recipient, selects).map(move |rule| (key, rule))
        })
    }

    fn building_modifiers(
        &self,
        city: CityId,
        selects: fn(Operation) -> bool,
    ) -> impl Iterator<Item = (&'a str, &'a str, Adjustments)> {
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
                if crate::civilization::is_kind(self.rules, ContentKind::Building, actual, family) {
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
    game.cities
        .get(city)
        .is_some_and(|c| FollowerBenefits::new(rules, game, c).includes(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::civilization::UniqueContent;

    #[test]
    fn worship_replacement_uses_the_first_catalog_match_in_a_valid_chain() {
        let mut rules = Ruleset::default();
        install_rules(&mut rules);
        assert_eq!(worship_base(&rules, "mosque").unwrap().key, "mosque");
        assert!(worship_base(&rules, "not_a_building").is_none());

        let replacement = |kind, parent: &str| UniqueContent {
            constructible: true,
            kind,
            civilization: None,
            leader: None,
            replaces: Some(parent.into()),
        };
        rules
            .buildings
            .insert("new_worship".into(), BuildingDef::default());
        for (key, parent) in [
            ("new_worship", "mosque"),
            ("mosque", "gurdwara"),
            ("gurdwara", "wat"),
        ] {
            rules
                .unique_content
                .insert(key.into(), replacement(ContentKind::Building, parent));
        }
        assert_eq!(worship_base(&rules, "new_worship").unwrap().key, "gurdwara");

        let wat = rules.buildings.remove("wat").unwrap();
        assert!(worship_base(&rules, "wat").is_none());
        assert!(worship_base(&rules, "new_worship").is_none());
        rules.buildings.insert("wat".into(), wat);

        rules
            .unique_content
            .insert("wat".into(), replacement(ContentKind::Unit, "mosque"));
        assert!(worship_base(&rules, "new_worship").is_none());
        rules
            .unique_content
            .insert("wat".into(), replacement(ContentKind::Building, "mosque"));
        assert!(worship_base(&rules, "new_worship").is_none());
    }
}
