use super::*;
use crate::rules::{BeliefDef, BuildingDef, UnitClass, UnitDef};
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
/// Only selectable beliefs with implemented effects are registered.
pub fn beliefs() -> Vec<Belief> {
    use Category::*;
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
        ("gurdwara", "Gurdwara", Worship),
        ("meeting_house", "Meeting House", Worship),
        ("mosque", "Mosque", Worship),
        ("pagoda", "Pagoda", Worship),
        ("synagogue", "Synagogue", Worship),
        ("wat", "Wat", Worship),
        ("stupa", "Stupa", Worship),
        ("cathedral", "Cathedral", Worship),
        ("dar_e_mehr", "Dar-e Mehr", Worship),
        ("holy_order", "Holy Order", Enhancer),
        ("scripture", "Scripture", Enhancer),
        ("itinerant_preachers", "Itinerant Preachers", Enhancer),
        ("monastic_isolation", "Monastic Isolation", Enhancer),
    ]
    .into_iter()
    .map(|(key, name, category)| Belief {
        key,
        name,
        category,
    })
    .collect()
}
pub fn install_rules(rules: &mut Ruleset) {
    use crate::rules::{Requirements, WonderDef};
    for (key, name, civic, faith) in [
        ("meenakshi_temple", "Meenakshi Temple", "civil_service", 300),
        ("mont_st_michel", "Mont St. Michel", "divine_right", 200),
    ] {
        rules.wonders.entry(key.into()).or_insert(WonderDef {
            name: name.into(),
            cost: 71000,
            yields: Yields {
                faith,
                ..Yields::ZERO
            },
            requirements: Requirements {
                civic: Some(civic.into()),
                ..Default::default()
            },
            ..Default::default()
        });
    }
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
        rules.beliefs.insert(
            b.key.into(),
            BeliefDef {
                name: b.name.into(),
                modifiers: vec![],
            },
        );
    }
    for (kind, name, cost, strength, charges) in [
        ("missionary", "Missionary", 15000, 100, 3),
        ("apostle", "Apostle", 40000, 110, 3),
        ("guru", "Guru", 10000, 90, 3),
        ("inquisitor", "Inquisitor", 10000, 70, 3),
        ("great_prophet", "Great Prophet", 0, 0, 0),
    ] {
        rules.units.insert(
            kind.into(),
            UnitDef {
                name: name.into(),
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
            name: "Warrior Monk".into(),
            class: UnitClass::Melee,
            era: Era::Medieval,
            faith_cost: 20000,
            movement: 3,
            sight: 2,
            melee: 40,
            ..Default::default()
        },
    );
    for b in beliefs()
        .into_iter()
        .filter(|b| b.category == Category::Worship)
    {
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
                mutually_exclusive_buildings: beliefs()
                    .into_iter()
                    .filter(|other| other.category == Category::Worship && other.key != b.key)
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
pub(super) fn plot_yields(rules: &Ruleset, game: &Game, owner: PlayerId, plot: PlotId) -> Yields {
    let mut y = Yields::ZERO;
    let Some(p) = game.board.get(plot) else {
        return y;
    };
    let improvement = p
        .improvement
        .as_ref()
        .filter(|i| !i.pillaged)
        .map(|i| i.kind.as_str());
    if pantheon(game, owner, "god_of_the_sea") && improvement == Some("fishing_boats") {
        y.production += 100;
    }
    if pantheon(game, owner, "god_of_the_open_sky") && improvement == Some("pasture") {
        y.culture += 100;
    }
    if pantheon(game, owner, "goddess_of_the_hunt") && improvement == Some("camp") {
        y.food += 100;
        y.production += 100;
    }
    if pantheon(game, owner, "stone_circles") && improvement == Some("quarry") {
        y.faith += 200;
    }
    if pantheon(game, owner, "religious_idols")
        && improvement == Some("mine")
        && p.resource
            .as_ref()
            .and_then(|key| rules.resources.get(key))
            .is_some_and(|r| {
                matches!(
                    r.class,
                    crate::rules::ResourceClass::Bonus | crate::rules::ResourceClass::Luxury
                )
            })
    {
        y.faith += 200;
    }
    if pantheon(game, owner, "earth_goddess") && crate::geography::appeal(rules, game, plot) >= 4 {
        y.faith += 100;
    }
    if pantheon(game, owner, "fire_goddess")
        && (p.feature == Some(Feature::Geothermal)
            || game
                .systems
                .environment
                .hazards
                .get(&plot)
                .is_some_and(|h| h.volcanic_soil))
    {
        y.faith += 200;
    }
    if pantheon(game, owner, "god_of_craftsmen")
        && improvement.is_some()
        && p.resource.as_deref().is_some_and(|r| {
            matches!(
                r,
                "horses" | "iron" | "niter" | "coal" | "oil" | "aluminum" | "uranium"
            )
        })
    {
        y.production += 100;
        y.faith += 100;
    }
    if pantheon(game, owner, "goddess_of_festivals") && improvement == Some("plantation") {
        y.culture += 100;
    }
    if pantheon(game, owner, "lady_of_the_reeds_and_marshes")
        && (p.feature == Some(Feature::Marsh)
            || p.feature == Some(Feature::Oasis)
            || (p.feature == Some(Feature::Floodplains) && p.terrain == Terrain::Desert))
    {
        y.production += 200;
    }
    y
}
pub(super) fn city_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let mut y = Yields::ZERO;
    if !game.cities.contains(city) {
        return y;
    }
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
    for religion in follower_religions(game, city) {
        y += follower_yields(rules, game, city, religion);
    }
    y
}
fn follower_yields(rules: &Ruleset, game: &Game, city: CityId, religion: ReligionId) -> Yields {
    let mut y = Yields::ZERO;
    let c = game.cities.get(city).unwrap();
    if has(game, religion, "divine_inspiration") {
        y.faith += game
            .world
            .wonders
            .values()
            .filter(|&&id| id == city)
            .count() as i32
            * 400;
    }
    let temples = i32::from(building(rules, game, city, "temple"));
    let shrines = i32::from(building(rules, game, city, "shrine"));
    if has(game, religion, "feed_the_world") {
        y.food += (shrines + temples) * 300;
    }
    if has(game, religion, "choral_music") {
        y.culture += building_faith(rules, game, city, "shrine")
            + building_faith(rules, game, city, "temple");
    }
    if has(game, religion, "work_ethic") {
        for &id in &c.districts {
            if let Some(d) = game.districts.get(id).filter(|d| {
                district_is(rules, &d.kind, "holy_site")
                    && crate::production::district_operational(d)
            }) {
                let normal = crate::query::district_adjacency(rules, game, d.plot, &d.kind).faith;
                y.production += normal;
            }
        }
    }
    if has(game, religion, "religious_community") {
        let holy: Vec<_> = c
            .districts
            .iter()
            .filter_map(|id| game.districts.get(*id))
            .filter(|d| {
                district_is(rules, &d.kind, "holy_site")
                    && crate::production::district_operational(d)
            })
            .collect();
        let per_route: i32 = holy
            .iter()
            .map(|d| 200 + 200 * d.operating_buildings().count() as i32)
            .sum();
        let international = game
            .trade_routes
            .iter()
            .filter(|(_, route)| {
                route.origin == city
                    && game
                        .cities
                        .get(route.destination)
                        .is_some_and(|other| other.owner != c.owner)
            })
            .count() as i32;
        y.gold += per_route * international;
    }
    y
}
/// Auxiliary contextual effects used by the shared yield/economy layer.
pub(crate) fn housing_sources(evaluation: &mut crate::query::housing::HousingEvaluator<'_, '_>) {
    use crate::query::housing::{HousingEffect, HousingSource};
    let rules = evaluation.rules;
    let game = evaluation.game;
    let city = evaluation.city_id;
    let c = evaluation.city;
    if pantheon(game, c.owner, "river_goddess")
        && c.districts.iter().any(|id| {
            game.districts.get(*id).is_some_and(|d| {
                crate::production::district_operational(d)
                    && district_is(rules, &d.kind, "holy_site")
                    && game.board.get(d.plot).is_some_and(|p| p.river)
            })
        })
    {
        evaluation.add(
            HousingSource::Pantheon("river_goddess"),
            HousingEffect::Flat(2),
        );
    }
    if follower_religions(game, city)
        .iter()
        .any(|&r| has(game, r, "feed_the_world"))
    {
        for key in ["shrine", "temple"] {
            if building(rules, game, city, key) {
                evaluation.add(
                    HousingSource::FollowerBelief {
                        belief: "feed_the_world",
                        building: key,
                    },
                    HousingEffect::Flat(2),
                );
            }
        }
    }
}
pub fn housing(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    crate::query::housing::subset_whole(rules, game, city, housing_sources)
}
pub fn amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let river = pantheon(game, c.owner, "river_goddess")
        && c.districts.iter().any(|id| {
            game.districts.get(*id).is_some_and(|d| {
                crate::production::district_operational(d)
                    && district_is(rules, &d.kind, "holy_site")
                    && game.board.get(d.plot).is_some_and(|p| p.river)
            })
        });
    i32::from(river) * 2
        + if follower_religions(game, city)
            .iter()
            .any(|&r| has(game, r, "zen_meditation"))
            && c.districts
                .iter()
                .filter(|id| {
                    game.districts.get(**id).is_some_and(|d| {
                        rules
                            .districts
                            .get(&d.kind)
                            .is_some_and(|def| def.specialty)
                    })
                })
                .count()
                >= 2
        {
            1
        } else {
            0
        }
}
pub fn great_person_bonus(rules: &Ruleset, game: &Game, city: CityId, class: &str) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if pantheon(game, c.owner, "divine_spark")
        && match class {
            "great_prophet" | "prophet" => holy_site(rules, game, city),
            "great_scientist" | "scientist" => building(rules, game, city, "library"),
            "great_writer" | "writer" => building(rules, game, city, "amphitheater"),
            _ => false,
        }
    {
        100
    } else {
        0
    }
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
    if worship_base(rules, building_key).is_some() {
        return worship_building_allowed(rules, game, city, building_key);
    }
    follower_religions(game, city)
        .iter()
        .any(|&r| has(game, r, "jesuit_education"))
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
fn worship_base(rules: &Ruleset, key: &str) -> Option<Belief> {
    beliefs().into_iter().find(|b| {
        b.category == Category::Worship
            && crate::civilization::is_kind(
                rules,
                crate::civilization::ContentKind::Building,
                key,
                b.key,
            )
    })
}
pub fn worship_building_allowed(rules: &Ruleset, game: &Game, city: CityId, key: &str) -> bool {
    worship_base(rules, key).is_none_or(|belief| {
        game.cities
            .get(city)
            .and_then(majority)
            .is_some_and(|r| has(game, r, belief.key))
    })
}

/// Current Gathering Storm roster has consumers for every catalog entry.
pub fn unsupported_beliefs() -> Vec<Belief> {
    Vec::new()
}

fn follower_religions(game: &Game, city: CityId) -> Vec<ReligionId> {
    let Some(c) = game.cities.get(city) else {
        return vec![];
    };
    if game
        .players
        .get(c.owner)
        .is_some_and(|p| p.civilization == "india")
    {
        c.religion_followers
            .iter()
            .filter_map(|(&r, &n)| (n > 0).then_some(r))
            .collect()
    } else {
        majority(c).into_iter().collect()
    }
}
/// Follower benefits apply to city majority, or every represented religion for India.
pub fn follower_belief_active(game: &Game, city: CityId, key: &str) -> bool {
    follower_religions(game, city)
        .into_iter()
        .any(|r| has(game, r, key))
}
