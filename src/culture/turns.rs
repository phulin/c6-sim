use super::*;
pub fn themed(game: &Game, city: CityId, building: &str) -> bool {
    let works: Vec<_> = game
        .systems
        .culture
        .works
        .iter()
        .filter(|w| w.location.city == city && w.location.building == building)
        .collect();
    if works.len() != 3 {
        return false;
    }
    match building {
        "art_museum" => {
            works.iter().all(|w| {
                matches!(w.kind, WorkKind::Art(k) if k!=ArtKind::Unclassified)
                    && w.kind == works[0].kind
            }) && works
                .iter()
                .map(|w| &w.creator)
                .collect::<BTreeSet<_>>()
                .len()
                == 3
        }
        "archaeological_museum" => {
            works
                .iter()
                .all(|w| w.kind == WorkKind::Artifact && w.era == works[0].era)
                && works
                    .iter()
                    .map(|w| w.origin)
                    .collect::<BTreeSet<_>>()
                    .len()
                    == 3
        }
        _ => false,
    }
}
fn work_yields(kind: WorkKind) -> (i32, i32, i32) {
    match kind {
        WorkKind::Writing => (200, 200, 0),
        WorkKind::Art(_) => (300, 300, 0),
        WorkKind::Music => (400, 400, 0),
        WorkKind::Artifact => (300, 300, 0),
        WorkKind::Relic => (0, 800, 400),
    }
}
pub fn city_yields(_rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let mut out = Yields::ZERO;
    for w in game
        .systems
        .culture
        .works
        .iter()
        .filter(|w| w.location.city == city && building(game, city, &w.location.building))
    {
        let (c, _, f) = work_yields(w.kind);
        let m = if themed(game, city, &w.location.building) {
            2
        } else {
            1
        };
        out.culture += c * m;
        out.faith += f * m;
    }
    out
}
pub fn tourism(game: &Game, actor: PlayerId) -> i32 {
    let mut total = 0i32;
    for w in &game.systems.culture.works {
        if owned(game, actor, w.location.city)
            && building(game, w.location.city, &w.location.building)
        {
            total += work_yields(w.kind).1
                * if themed(game, w.location.city, &w.location.building) {
                    2
                } else {
                    1
                };
        }
    }
    total += game
        .world
        .wonders
        .values()
        .filter(|&&c| owned(game, actor, c))
        .count() as i32
        * 200;
    for park in &game.systems.culture.parks {
        if owned(game, actor, park.city) {
            total += park
                .plots
                .iter()
                .filter_map(|p| game.board.get(*p))
                .map(|p| i32::from(p.appeal.max(0)) * 100)
                .sum::<i32>();
        }
    }
    total
        + game
            .board
            .ids()
            .filter(|p| game.board.get(*p).is_some_and(|p| p.owner == Some(actor)))
            .map(|p| crate::civilization::traits::plot_tourism(game, p))
            .sum::<i32>()
}
pub fn record_culture(game: &mut Game, actor: PlayerId, amount: i32) {
    let n = game
        .systems
        .culture
        .lifetime_culture
        .entry(actor)
        .or_default();
    *n = n.saturating_add(i64::from(amount.max(0)));
    if let Some(p) = game.players.get_mut(actor) {
        p.domestic_tourists = (*n / 10000).min(i64::from(u32::MAX)) as u32;
    }
}
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    if !p.alive || p.kind != PlayerKind::Major {
        return vec![];
    }
    let mut points = BTreeMap::<Class, i32>::new();
    for (_, d) in game
        .districts
        .iter()
        .filter(|(_, d)| owned(game, actor, d.city) && !d.pillaged)
    {
        let classes: &[Class] = match rules
            .unique_content
            .get(&d.kind)
            .and_then(|u| u.replaces.as_deref())
            .unwrap_or(d.kind.as_str())
        {
            "campus" => &[Class::Scientist],
            "encampment" => &[Class::General],
            "harbor" => &[Class::Admiral],
            "industrial_zone" => &[Class::Engineer],
            "commercial_hub" => &[Class::Merchant],
            "holy_site" => &[Class::Prophet],
            "theater_square" => &[Class::Writer, Class::Artist, Class::Musician],
            _ => &[],
        };
        for &class in classes {
            *points.entry(class).or_default() += 100;
        }
        for key in &d.buildings {
            let class = match rules
                .unique_content
                .get(key)
                .and_then(|u| u.replaces.as_deref())
                .unwrap_or(key.as_str())
            {
                "library" | "university" | "research_lab" => Some(Class::Scientist),
                "barracks" | "stable" | "armory" => Some(Class::General),
                "lighthouse" | "shipyard" => Some(Class::Admiral),
                "workshop" | "factory" => Some(Class::Engineer),
                "market" | "bank" => Some(Class::Merchant),
                "shrine" | "temple" => Some(Class::Prophet),
                "amphitheater" => Some(Class::Writer),
                "art_museum" | "archaeological_museum" => Some(Class::Artist),
                "broadcast_center" => Some(Class::Musician),
                _ => None,
            };
            if let Some(class) = class {
                *points.entry(class).or_default() += 100;
            }
        }
    }
    for &city in &p.cities {
        for class in Class::ALL {
            *points.entry(class).or_default() +=
                crate::religion::great_person_bonus(game, city, class.key());
        }
    }
    let base = tourism(game, actor);
    let targets: Vec<_> = p
        .met
        .iter()
        .copied()
        .filter(|&id| {
            id != actor
                && game
                    .players
                    .get(id)
                    .is_some_and(|q| q.alive && q.kind == PlayerKind::Major)
        })
        .map(|target| {
            let mut m = 100;
            if game
                .diplomacy
                .relation(actor, target)
                .is_some_and(|r| r.open_borders || r.alliance)
            {
                m += 25
            }
            if game.trade_routes.iter().any(|(_, r)| {
                r.owner == actor
                    && r.remaining_turns > 0
                    && game
                        .cities
                        .get(r.destination)
                        .is_some_and(|c| c.owner == target)
            }) {
                m += 25
            }
            (target, i64::from(base) * m / 100)
        })
        .collect();
    let count = game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
        .count()
        .max(1) as i64;
    let flows = game
        .systems
        .culture
        .tourism_by_target
        .entry(actor)
        .or_default();
    for (target, n) in targets {
        let v = flows.entry(target).or_default();
        *v = v.saturating_add(n);
    }
    // Floor independently for each rival: fractional tourists do not migrate between sources.
    let visiting = flows
        .values()
        .map(|v| v / (20000 * count))
        .sum::<i64>()
        .min(i64::from(u32::MAX)) as u32;
    let points: BTreeMap<_, _> = points
        .into_iter()
        .map(|(class, n)| {
            (
                class,
                n.saturating_mul(100 + crate::congress::great_person_percent(game, class.key()))
                    / 100,
            )
        })
        .collect();
    let p = game.players.get_mut(actor).unwrap();
    p.tourism = base;
    p.visiting_tourists = visiting;
    for (class, n) in points {
        if class == Class::Prophet
            && (p.religion.is_some() || game.world.religions.len() >= ((count + 1) / 2) as usize)
        {
            p.faith = p.faith.saturating_add(n);
        } else {
            *p.great_people_points.entry(class.key().into()).or_default() += n;
        }
    }
    vec![]
}
pub fn has_culture_victory(game: &Game, actor: PlayerId) -> bool {
    let Some(p) = game.players.get(actor) else {
        return false;
    };
    let rivals: Vec<_> = game
        .players
        .iter()
        .filter(|(id, p)| *id != actor && p.alive && p.kind == PlayerKind::Major)
        .collect();
    !rivals.is_empty()
        && rivals
            .iter()
            .all(|(_, q)| p.visiting_tourists > q.domestic_tourists)
}
/// Deterministic approximation: sites appear on eligible unbuilt tiles at Natural History.
pub fn on_round(_rules: &Ruleset, game: &mut Game) -> Vec<String> {
    if !game
        .players
        .iter()
        .any(|(_, p)| p.civics.contains("natural_history"))
    {
        return vec![];
    }
    let origins: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
        .map(|(id, _)| id)
        .collect();
    for (i, p) in game.board.plots.iter().enumerate() {
        let id = PlotId(i as u32);
        if i % 37 == 11
            && !game.systems.culture.excavated.contains(&id)
            && p.city.is_none()
            && p.district.is_none()
            && p.improvement.is_none()
            && !matches!(
                p.terrain,
                Terrain::Coast | Terrain::Ocean | Terrain::Mountain
            )
        {
            game.systems
                .culture
                .sites
                .entry(id)
                .or_insert_with(|| Site {
                    era: Era::Ancient,
                    civilizations: origins.clone(),
                });
        }
    }
    vec![]
}
pub(super) fn park_valid(
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    city: CityId,
    plots: &[PlotId; 4],
) -> bool {
    if !owned(game, actor, city)
        || !game
            .players
            .get(actor)
            .is_some_and(|p| p.civics.contains("conservation"))
        || plots.iter().copied().collect::<BTreeSet<_>>().len() != 4
    {
        return false;
    }
    let Some(c) = game.cities.get(city) else {
        return false;
    };
    if !game.units.get(unit).is_some_and(|u| {
        u.owner == actor
            && u.kind == "naturalist"
            && u.charges > 0
            && u.movement > 0
            && plots.contains(&u.plot)
    }) {
        return false;
    }
    // A four-hex diamond is two mutually adjacent interior plots with two nonadjacent tips.
    let mut degrees: Vec<_> = plots
        .iter()
        .map(|a| {
            plots
                .iter()
                .filter(|b| a != *b && game.board.distance(*a, **b) == Some(1))
                .count()
        })
        .collect();
    degrees.sort();
    degrees == [2, 2, 3, 3]
        && plots.iter().all(|p| {
            c.territory.contains(p)
                && game.board.get(*p).is_some_and(|t| {
                    t.owner == Some(actor)
                        && t.appeal >= 2
                        && t.improvement.is_none()
                        && t.city.is_none()
                        && t.district.is_none()
                        && !matches!(t.terrain, Terrain::Coast | Terrain::Ocean)
                })
                && !game
                    .systems
                    .culture
                    .parks
                    .iter()
                    .any(|park| park.plots.contains(p))
        })
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut out = vec![];
    for &city in &p.cities {
        out.push(Command::PurchaseNaturalist { city });
    }
    for class in Class::ALL {
        for payment in [Payment::Points, Payment::Gold, Payment::Faith] {
            out.push(Command::Recruit { class, payment });
        }
        out.push(Command::Pass { class });
    }
    let allslots: Vec<_> = p.cities.iter().flat_map(|&c| slots(game, c)).collect();
    for (i, _) in game
        .systems
        .culture
        .people
        .iter()
        .enumerate()
        .filter(|(_, x)| x.owner == actor && x.charges > 0)
    {
        for &city in &p.cities {
            out.push(Command::Activate {
                person: i as u32,
                target: Target::City(city),
            });
        }
        for slot in &allslots {
            out.push(Command::Activate {
                person: i as u32,
                target: Target::Slot(slot.clone()),
            });
        }
        for &unit in &p.units {
            out.push(Command::Activate {
                person: i as u32,
                target: Target::Unit(unit),
            });
        }
    }
    for (i, _) in game
        .systems
        .culture
        .works
        .iter()
        .enumerate()
        .filter(|(_, w)| owned(game, actor, w.location.city))
    {
        for to in &allslots {
            out.push(Command::MoveWork {
                work: i as u32,
                to: to.clone(),
            });
        }
        for j in i + 1..game.systems.culture.works.len() {
            out.push(Command::SwapWorks {
                first: i as u32,
                second: j as u32,
            });
        }
    }
    for &unit in &p.units {
        let Some(u) = game.units.get(unit) else {
            continue;
        };
        if u.kind == "archaeologist"
            && let Some(site) = game.systems.culture.sites.get(&u.plot)
        {
            for &origin in &site.civilizations {
                for to in &allslots {
                    out.push(Command::Excavate {
                        unit,
                        site: u.plot,
                        origin,
                        to: to.clone(),
                    });
                }
            }
        }
        if u.kind == "naturalist" {
            for &city in &p.cities {
                for &a in &game.board.neighbors(u.plot) {
                    let neighbors = game.board.neighbors(a);
                    for &b in neighbors.iter().filter(|&&b| b != u.plot) {
                        for &c in game
                            .board
                            .neighbors(b)
                            .iter()
                            .filter(|&&c| c != u.plot && c != a)
                        {
                            out.push(Command::FoundPark {
                                unit,
                                city,
                                plots: [u.plot, a, b, c],
                            });
                        }
                    }
                }
            }
        }
    }
    out.retain(|c| validate(rules, game, actor, c).is_ok());
    out
}
pub fn validate_state(game: &Game) -> Vec<String> {
    let mut errors = vec![];
    let mut used = BTreeSet::new();
    for w in &game.systems.culture.works {
        if !used.insert(w.location.clone()) {
            errors.push("duplicate great work slot".into());
        }
        if !game.cities.contains(w.location.city) || !accepts(&w.location, w.kind) {
            errors.push("invalid great work location".into());
        }
    }
    for person in &game.systems.culture.people {
        let valid = game.players.contains(person.owner)
            && roster()
                .iter()
                .find(|d| d.id == person.definition)
                .is_some_and(|d| {
                    let max = match &d.ability {
                        Ability::Works(w) => w.len() as u32,
                        Ability::FoundReligion => 0,
                        Ability::WonderProduction(_) => 2,
                        _ => 1,
                    };
                    person.charges <= max
                });
        if !valid {
            errors.push("invalid great person identity or charges".into());
        }
    }
    errors
}
pub fn install_rules(rules: &mut Ruleset) {
    for (key, name, district, cost, req, prereq) in [
        (
            "amphitheater",
            "Amphitheater",
            "theater_square",
            15000,
            "drama_and_poetry",
            None,
        ),
        (
            "art_museum",
            "Art Museum",
            "theater_square",
            29000,
            "humanism",
            Some("amphitheater"),
        ),
        (
            "archaeological_museum",
            "Archaeological Museum",
            "theater_square",
            29000,
            "humanism",
            Some("amphitheater"),
        ),
        (
            "broadcast_center",
            "Broadcast Center",
            "theater_square",
            58000,
            "mass_media",
            None,
        ),
    ] {
        rules
            .buildings
            .entry(key.into())
            .or_insert_with(|| BuildingDef {
                name: name.into(),
                district: district.into(),
                cost,
                gold_cost: cost * 4,
                maintenance: 100,
                requirements: Requirements {
                    civic: Some(req.into()),
                    ..Requirements::default()
                },
                prerequisite_building: prereq.map(str::to_string),
                ..BuildingDef::default()
            });
    }
    for (key, civic, cost, faith, charges) in [
        ("archaeologist", "natural_history", 40000, 0, 3),
        ("naturalist", "conservation", 0, 100000, 1),
    ] {
        rules.units.entry(key.into()).or_insert_with(|| UnitDef {
            name: key.into(),
            class: UnitClass::Civilian,
            movement: 400,
            sight: 2,
            cost,
            faith_cost: faith,
            gold_cost: if cost > 0 { cost * 4 } else { 0 },
            charges,
            requirements: Requirements {
                civic: Some(civic.into()),
                ..Requirements::default()
            },
            ..UnitDef::default()
        });
    }
}

pub fn trade_capacity_bonus(game: &Game, actor: PlayerId) -> usize {
    game.systems
        .culture
        .trade_capacity
        .get(&actor)
        .copied()
        .unwrap_or(0) as usize
}

pub fn protected_plot(game: &Game, plot: PlotId) -> bool {
    game.systems
        .culture
        .parks
        .iter()
        .any(|park| park.plots.contains(&plot))
}
