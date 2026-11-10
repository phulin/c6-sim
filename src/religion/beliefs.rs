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
    // Remove legacy placeholder effects for choices this implementation rejects.
    for belief in unsupported_beliefs() {
        rules.beliefs.remove(belief.key);
    }
    rules.beliefs.remove("church_property");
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
        ("inquisitor", "Inquisitor", 10000, 75, 3),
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
                gold_cost: 76000,
                yields,
                amenities: i32::from(b.key == "stupa"),
                housing: i32::from(b.key == "gurdwara"),
                prerequisite_building: Some("temple".into()),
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
    if pantheon(game, owner, "earth_goddess") && p.appeal >= 4 {
        y.faith += 100;
    }
    if pantheon(game, owner, "fire_goddess")
        && (p.feature == Some(Feature::Geothermal)
            || game.board.neighbors(plot).iter().any(|id| {
                game.systems
                    .environment
                    .hazards
                    .get(id)
                    .is_some_and(|h| h.volcano)
            }))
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
    let Some(c) = game.cities.get(city) else {
        return y;
    };
    for &id in &c.districts {
        let Some(d) = game.districts.get(id).filter(|d| !d.pillaged) else {
            continue;
        };
        if d.kind == "holy_site" {
            for neighbor in game.board.neighbors(d.plot) {
                let p = game.board.get(neighbor).unwrap();
                if (pantheon(game, c.owner, "sacred_path")
                    && p.feature == Some(Feature::Rainforest))
                    || (pantheon(game, c.owner, "dance_of_the_aurora")
                        && p.terrain == Terrain::Tundra)
                    || (pantheon(game, c.owner, "desert_folklore") && p.terrain == Terrain::Desert)
                {
                    y.faith += 100;
                }
            }
        }
    }
    if building(game, city, "dar_e_mehr")
        && let Some(since) = game.systems.religion.dar_e_mehr_since.get(&city)
    {
        y.faith += (game.world.era as i32 - *since as i32).max(0) * 100;
    }
    let Some(religion) = majority(c) else {
        return y;
    };
    if has(game, religion, "divine_inspiration") {
        y.faith += game
            .world
            .wonders
            .values()
            .filter(|&&id| id == city)
            .count() as i32
            * 400;
    }
    let temples = i32::from(building(game, city, "temple"));
    let shrines = i32::from(building(game, city, "shrine"));
    if has(game, religion, "feed_the_world") {
        y.food += (shrines + temples) * 300;
    }
    if has(game, religion, "choral_music") {
        y.culture += shrines * 200 + temples * 400;
    }
    if has(game, religion, "work_ethic") {
        for &id in &c.districts {
            if let Some(d) = game
                .districts
                .get(id)
                .filter(|d| d.kind == "holy_site" && !d.pillaged)
            {
                let normal = crate::query::district_adjacency(rules, game, d.plot, &d.kind).faith;
                let pantheon = game
                    .board
                    .neighbors(d.plot)
                    .iter()
                    .filter(|&&plot| {
                        let p = game.board.get(plot).unwrap();
                        (pantheon(game, c.owner, "sacred_path")
                            && p.feature == Some(Feature::Rainforest))
                            || (pantheon(game, c.owner, "dance_of_the_aurora")
                                && p.terrain == Terrain::Tundra)
                            || (pantheon(game, c.owner, "desert_folklore")
                                && p.terrain == Terrain::Desert)
                    })
                    .count() as i32
                    * 100;
                y.production += normal + pantheon;
            }
        }
    }
    if has(game, religion, "religious_community") {
        let holy: Vec<_> = c
            .districts
            .iter()
            .filter_map(|id| game.districts.get(*id))
            .filter(|d| d.kind == "holy_site" && !d.pillaged)
            .collect();
        let per_route: i32 = holy
            .iter()
            .map(|d| 200 + 200 * d.buildings.len() as i32)
            .sum();
        let international = game
            .trade_routes
            .iter()
            .filter(|(_, route)| {
                route.origin == city
                    && route.remaining_turns > 0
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
pub fn housing(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let river = pantheon(game, c.owner, "river_goddess")
        && c.districts.iter().any(|id| {
            game.districts.get(*id).is_some_and(|d| {
                !d.pillaged
                    && d.kind == "holy_site"
                    && game.board.get(d.plot).is_some_and(|p| p.river)
            })
        });
    i32::from(river) * 2
        + if majority(c).is_some_and(|r| has(game, r, "feed_the_world")) {
            (i32::from(building(game, city, "shrine")) + i32::from(building(game, city, "temple")))
                * 2
        } else {
            0
        }
}
pub fn amenities(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let river = pantheon(game, c.owner, "river_goddess") && housing(game, city) >= 2;
    i32::from(river) * 2
        + if majority(c).is_some_and(|r| has(game, r, "zen_meditation"))
            && c.districts
                .iter()
                .filter(|id| game.districts.get(**id).is_some_and(|d| !d.pillaged))
                .count()
                >= 2
        {
            1
        } else {
            0
        }
}
pub fn great_person_bonus(game: &Game, city: CityId, class: &str) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if pantheon(game, c.owner, "divine_spark")
        && match class {
            "great_prophet" | "prophet" => holy_site(game, city),
            "great_scientist" | "scientist" => building(game, city, "library"),
            "great_writer" | "writer" => building(game, city, "amphitheater"),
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
pub fn allows_building_faith_purchase(game: &Game, city: CityId, building_key: &str) -> bool {
    let Some(c) = game.cities.get(city) else {
        return false;
    };
    majority(c).is_some_and(|r| has(game, r, "jesuit_education"))
        && matches!(
            building_key,
            "library"
                | "university"
                | "research_lab"
                | "amphitheater"
                | "art_museum"
                | "archaeological_museum"
                | "broadcast_center"
        )
}
pub fn worship_building_allowed(game: &Game, city: CityId, key: &str) -> bool {
    definition(key).is_none_or(|b| {
        b.category != Category::Worship
            || game
                .cities
                .get(city)
                .and_then(majority)
                .is_some_and(|r| has(game, r, key))
    })
}

/// Official choices outside the implemented subset: visible coverage, never legal commands.
pub fn unsupported_beliefs() -> Vec<Belief> {
    use Category::*;
    [
        ("city_patron_goddess", "City Patron Goddess", Pantheon),
        ("god_of_healing", "God of Healing", Pantheon),
        ("god_of_war", "God of War", Pantheon),
        ("god_of_the_forge", "God of the Forge", Pantheon),
        ("goddess_of_protection", "Goddess of Protection", Pantheon),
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
    ]
    .into_iter()
    .map(|(key, name, category)| Belief {
        key,
        name,
        category,
    })
    .collect()
}
