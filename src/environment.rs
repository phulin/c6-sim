//! Public-documentation-inspired, approximate Gathering Storm environment and ages.
use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Age {
    Dark,
    #[default]
    Normal,
    Golden,
    Heroic,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Dedication {
    FreeInquiry,
    PenBrushVoice,
    Monumentality,
    Exodus,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    ChooseDedication { dedication: Dedication },
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlayerEra {
    pub age: Age,
    pub start_score: i32,
    pub dark_threshold: i32,
    pub golden_threshold: i32,
    pub pending_dedication: bool,
    pub dedication: Option<Dedication>,
    pub dedications: BTreeSet<Dedication>,
    pub remaining_dedications: u8,
    pub milestones: BTreeSet<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HazardMetadata {
    pub lowland: Option<u8>,
    pub volcano: bool,
    pub fertility: Yields,
    pub drought_until: u32,
    pub flooded: bool,
    pub submerged: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Power {
    pub demand: u32,
    pub supplied: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisasterKind {
    Flood,
    Drought,
    Storm,
    Volcano,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    Disaster {
        turn: u32,
        kind: DisasterKind,
        epicenter: PlotId,
        severity: u32,
        affected: Vec<PlotId>,
    },
    SeaRise {
        turn: u32,
        phase: u8,
        affected: Vec<PlotId>,
    },
    EraChanged {
        turn: u32,
        era: Era,
    },
    EraScore {
        player: PlayerId,
        points: i32,
        reason: String,
    },
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub hazards: BTreeMap<PlotId, HazardMetadata>,
    pub power: BTreeMap<CityId, Power>,
    pub emissions: BTreeMap<PlayerId, i32>,
    pub eras: BTreeMap<PlayerId, PlayerEra>,
    pub events: Vec<Event>,
    pub climate_phase: u8,
    pub world_era_started: u32,
}

/// Seed-derived metadata consumes none of the three random streams.
pub fn init_game(game: &mut Game) {
    let mut hazards = BTreeMap::new();
    for id in game.board.ids() {
        let p = game.board.get(id).unwrap();
        let hash = game
            .seed
            .wrapping_add(u64::from(id.0).wrapping_mul(0x9e3779b97f4a7c15));
        let coastal = !crate::query::is_water(p)
            && p.terrain != Terrain::Mountain
            && !p.hills
            && game
                .board
                .neighbors(id)
                .iter()
                .any(|n| crate::query::is_water(game.board.get(*n).unwrap()));
        hazards.insert(
            id,
            HazardMetadata {
                lowland: (coastal && hash % 3 == 0).then_some(((hash >> 17) % 3 + 1) as u8),
                volcano: p.terrain == Terrain::Mountain && hash % 11 == 0,
                ..Default::default()
            },
        );
    }
    game.systems.environment.hazards = hazards;
    for (id, p) in game.players.iter() {
        if p.kind == PlayerKind::Major {
            game.systems.environment.eras.insert(
                id,
                PlayerEra {
                    start_score: p.era_score,
                    dark_threshold: 12,
                    golden_threshold: 24,
                    ..Default::default()
                },
            );
        }
    }
}
fn buildings(game: &Game, city: CityId) -> impl Iterator<Item = &str> {
    game.districts
        .iter()
        .filter(move |(_, d)| d.city == city && !d.pillaged)
        .flat_map(|(_, d)| d.buildings.iter().map(String::as_str))
}
fn power_building(key: &str) -> (u32, Yields) {
    match key {
        "factory" => (
            2,
            Yields {
                production: 300,
                ..Yields::ZERO
            },
        ),
        "research_lab" => (
            3,
            Yields {
                science: 500,
                ..Yields::ZERO
            },
        ),
        "broadcast_center" => (
            3,
            Yields {
                culture: 400,
                ..Yields::ZERO
            },
        ),
        "stock_exchange" => (
            3,
            Yields {
                gold: 700,
                ..Yields::ZERO
            },
        ),
        "food_market" => (
            1,
            Yields {
                food: 200,
                ..Yields::ZERO
            },
        ),
        "shopping_mall" => (
            1,
            Yields {
                gold: 200,
                ..Yields::ZERO
            },
        ),
        "stadium" | "aquatics_center" => (2, Yields::ZERO),
        _ => (0, Yields::ZERO),
    }
}
/// Immutable dispatch preview; no fuel or random state is consumed.
pub fn preview_power(
    game: &Game,
    actor: PlayerId,
) -> (BTreeMap<CityId, Power>, BTreeMap<String, i32>) {
    let mut result = BTreeMap::new();
    let mut fuel = game
        .players
        .get(actor)
        .map(|p| p.resources.clone())
        .unwrap_or_default();
    let mut used = BTreeMap::new();
    for (city, c) in game.cities.iter().filter(|(_, c)| c.owner == actor) {
        let demand = buildings(game, city)
            .map(|b| power_building(b).0)
            .sum::<u32>();
        let renewable = c
            .territory
            .iter()
            .filter_map(|id| game.board.get(*id))
            .filter_map(|p| p.improvement.as_ref())
            .filter(|i| !i.pillaged)
            .map(|i| match i.kind.as_str() {
                "solar_farm" | "wind_farm" | "offshore_wind_farm" => 2,
                "geothermal_plant" => 4,
                _ => 0,
            })
            .sum::<u32>();
        let mut supplied = renewable.min(demand);
        for (plant, resource, per) in [
            ("nuclear_power_plant", "uranium", 16),
            ("oil_power_plant", "oil", 4),
            ("coal_power_plant", "coal", 4),
        ] {
            let connected = game.districts.iter().any(|(_, d)| {
                !d.pillaged
                    && d.buildings.contains(plant)
                    && game
                        .cities
                        .get(d.city)
                        .is_some_and(|source| source.owner == actor)
                    && game.board.distance(d.plot, c.plot).is_some_and(|n| n <= 6)
            });
            if connected && supplied < demand {
                let available = fuel.get(resource).copied().unwrap_or(0).max(0) as u32;
                let burn = (demand - supplied).div_ceil(per).min(available);
                *fuel.entry(resource.into()).or_default() -= burn as i32;
                *used.entry(resource.into()).or_default() += burn as i32;
                supplied = demand.min(supplied + burn * per);
            }
        }
        result.insert(city, Power { demand, supplied });
    }
    (result, used)
}
pub fn city_yield_adjustment(_rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let preview;
    let power = if let Some(p) = game.systems.environment.power.get(&city) {
        p
    } else {
        preview = preview_power(game, c.owner).0;
        &preview[&city]
    };
    let mut remaining = power.supplied;
    let mut result = Yields::ZERO;
    for b in buildings(game, city) {
        let (need, extra) = power_building(b);
        if remaining >= need {
            remaining -= need;
            result += extra;
        }
    }
    if let Some(era) = game.systems.environment.eras.get(&c.owner)
        && matches!(era.age, Age::Golden | Age::Heroic)
    {
        for (_, d) in game
            .districts
            .iter()
            .filter(|(_, d)| d.city == city && !d.pillaged)
        {
            if era.dedications.contains(&Dedication::FreeInquiry)
                && matches!(d.kind.as_str(), "commercial_hub" | "harbor")
            {
                result.science +=
                    crate::query::district_adjacency(_rules, game, d.plot, &d.kind).gold;
            }
            if era.dedications.contains(&Dedication::PenBrushVoice)
                && _rules
                    .districts
                    .get(&d.kind)
                    .is_some_and(|def| def.specialty)
            {
                result.culture += 100;
            }
        }
    }
    result
}
pub fn plot_yield_adjustment(game: &Game, plot: PlotId) -> Yields {
    let Some(h) = game.systems.environment.hazards.get(&plot) else {
        return Yields::ZERO;
    };
    let mut y = h.fertility;
    if h.drought_until > game.turn || h.flooded || h.submerged {
        y.food -= 200;
        y.production -= 100;
    }
    y
}
pub fn validate(
    _rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    if !game
        .players
        .get(actor)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
    {
        return Err("living major required".into());
    }
    if !game
        .systems
        .environment
        .eras
        .get(&actor)
        .is_some_and(|e| e.pending_dedication)
    {
        return Err("no pending dedication".into());
    }
    let Command::ChooseDedication { dedication } = cmd;
    if game
        .systems
        .environment
        .eras
        .get(&actor)
        .is_some_and(|e| e.dedications.contains(dedication))
    {
        return Err("dedication already chosen".into());
    }
    Ok(())
}
pub fn apply(_rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    let Command::ChooseDedication { dedication } = cmd;
    let mut baseline = Vec::new();
    if let Some(p) = game.players.get(actor) {
        for t in &p.boosted_techs {
            baseline.push(format!("eureka:{t}"));
        }
        for t in &p.boosted_civics {
            baseline.push(format!("inspiration:{t}"));
        }
        for (id, d) in game
            .districts
            .iter()
            .filter(|(_, d)| game.cities.get(d.city).is_some_and(|c| c.owner == actor))
        {
            baseline.push(format!("dedication-district:{}", id.0));
            for b in &d.buildings {
                baseline.push(format!("science-building:{}:{b}", id.0));
                baseline.push(format!("greatwork-building:{}:{b}", id.0));
            }
        }
    }
    let e = game.systems.environment.eras.entry(actor).or_default();
    e.milestones.extend(baseline);
    e.dedication = Some(dedication);
    e.dedications.insert(dedication);
    e.remaining_dedications = e.remaining_dedications.saturating_sub(1);
    e.pending_dedication = e.remaining_dedications > 0;
    vec!["dedication chosen".into()]
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    [
        Dedication::FreeInquiry,
        Dedication::PenBrushVoice,
        Dedication::Monumentality,
        Dedication::Exodus,
    ]
    .into_iter()
    .map(|dedication| Command::ChooseDedication { dedication })
    .filter(|c| validate(rules, game, actor, c).is_ok())
    .collect()
}
pub fn award_era_score(game: &mut Game, actor: PlayerId, points: i32, reason: &str) {
    if let Some(p) = game.players.get_mut(actor) {
        p.era_score = p.era_score.saturating_add(points);
    }
    game.systems.environment.events.push(Event::EraScore {
        player: actor,
        points,
        reason: reason.into(),
    });
}
pub fn on_player_turn(_rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let (power, used) = preview_power(game, actor);
    game.systems.environment.power.extend(power);
    let mut emissions = 0;
    if let Some(p) = game.players.get_mut(actor) {
        for (resource, amount) in used {
            *p.resources.entry(resource.clone()).or_default() -= amount;
            emissions += amount
                * match resource.as_str() {
                    "coal" => 820,
                    "oil" => 490,
                    _ => 12,
                };
        }
    }
    *game.systems.environment.emissions.entry(actor).or_default() += emissions;
    game.world.co2 = game.world.co2.saturating_add(emissions);
    let mut milestones = Vec::new();
    let dedication = game
        .systems
        .environment
        .eras
        .get(&actor)
        .filter(|e| matches!(e.age, Age::Normal | Age::Dark))
        .and_then(|e| e.dedication);
    if let Some(p) = game.players.get(actor) {
        for t in &p.technologies {
            if let Some(def) = _rules.technologies.get(t) {
                milestones.push((format!("tech-era:{:?}", def.era), 1));
            }
        }
        for t in &p.civics {
            if let Some(def) = _rules.civics.get(t) {
                milestones.push((format!("civic-era:{:?}", def.era), 1));
            }
        }
        if dedication == Some(Dedication::FreeInquiry) {
            for t in &p.boosted_techs {
                milestones.push((format!("eureka:{t}"), 1));
            }
        }
        if dedication == Some(Dedication::PenBrushVoice) {
            for t in &p.boosted_civics {
                milestones.push((format!("inspiration:{t}"), 1));
            }
        }
        for &city in &p.cities {
            for (id, d) in game.districts.iter().filter(|(_, d)| d.city == city) {
                if dedication == Some(Dedication::Monumentality)
                    && _rules
                        .districts
                        .get(&d.kind)
                        .is_some_and(|def| def.specialty)
                {
                    milestones.push((format!("dedication-district:{}", id.0), 1));
                }
                if dedication == Some(Dedication::PenBrushVoice) {
                    for b in &d.buildings {
                        if matches!(
                            b.as_str(),
                            "amphitheater"
                                | "art_museum"
                                | "archaeological_museum"
                                | "broadcast_center"
                                | "palace"
                        ) {
                            milestones.push((format!("greatwork-building:{}:{b}", id.0), 1));
                        }
                    }
                }
                if dedication == Some(Dedication::FreeInquiry) {
                    for b in &d.buildings {
                        if _rules
                            .buildings
                            .get(b)
                            .is_some_and(|def| def.yields.science > 0)
                        {
                            milestones.push((format!("science-building:{}:{b}", id.0), 1));
                        }
                    }
                }
            }
        }
    }
    if golden_dedication(game, actor, Dedication::Exodus)
        && let Some(p) = game.players.get_mut(actor)
    {
        *p.great_people_points.entry("prophet".into()).or_default() += 400;
    }
    for (key, city) in &game.world.wonders {
        if game.cities.get(*city).is_some_and(|c| c.owner == actor) {
            milestones.push((format!("wonder:{key}"), 3));
        }
    }
    for (key, points) in milestones {
        if game
            .systems
            .environment
            .eras
            .entry(actor)
            .or_default()
            .milestones
            .insert(key.clone())
        {
            award_era_score(game, actor, points, &key);
        }
    }
    vec![]
}

/// Deterministic damage once an event has been selected. This helper consumes no RNG.
pub fn resolve_disaster(game: &mut Game, kind: DisasterKind, epicenter: PlotId, severity: u32) {
    if game.board.get(epicenter).is_none() {
        return;
    }
    let severity = severity.clamp(1, 3);
    let mut affected = vec![epicenter];
    affected.extend(game.board.neighbors(epicenter));
    affected.sort();
    affected.dedup();
    affected.retain(|id| {
        game.board.get(*id).is_some_and(|p| match kind {
            DisasterKind::Flood => p.river || p.feature == Some(Feature::Floodplains),
            DisasterKind::Drought => !crate::query::is_water(p) && p.terrain != Terrain::Mountain,
            DisasterKind::Storm | DisasterKind::Volcano => true,
        })
    });
    let mut victims = BTreeSet::new();
    for &id in &affected {
        let protected = kind == DisasterKind::Flood
            && game.cities.iter().any(|(cid, c)| {
                c.territory.contains(&id)
                    && game
                        .districts
                        .iter()
                        .any(|(_, d)| d.city == cid && d.kind == "dam" && !d.pillaged)
            });
        if protected {
            continue;
        }
        let p = game.board.get_mut(id).unwrap();
        if let Some(i) = p.improvement.as_mut() {
            if (!i.pillaged || (kind == DisasterKind::Volcano && severity == 3))
                && let Some(owner) = p.owner
            {
                victims.insert(owner);
            }
            i.pillaged = true;
        }
        p.pillaged = true;
        if let Some(d) = p.district.and_then(|d| game.districts.get_mut(d)) {
            if !d.pillaged
                && let Some(city) = game.cities.get(d.city)
            {
                victims.insert(city.owner);
            }
            d.pillaged = true;
        }
        if kind == DisasterKind::Volcano && severity == 3 {
            p.improvement = None;
            p.feature = None;
        }
        let h = game.systems.environment.hazards.entry(id).or_default();
        match kind {
            DisasterKind::Drought => h.drought_until = game.turn.saturating_add(3 + severity),
            DisasterKind::Flood | DisasterKind::Volcano | DisasterKind::Storm
                if game.systems.environment.climate_phase < 7 =>
            {
                h.fertility.food = (h.fertility.food + 100).min(500);
                if kind == DisasterKind::Volcano {
                    h.fertility.production = (h.fertility.production + 100).min(500);
                }
            }
            DisasterKind::Storm if game.systems.environment.climate_phase >= 7 => {
                h.fertility = Yields::ZERO
            }
            _ => (),
        }
        if kind != DisasterKind::Drought
            && let Some(city) = p.city.and_then(|c| game.cities.get_mut(c))
        {
            let before = (city.hp, city.population, city.food);
            city.hp = (city.hp - severity as i32 * 15).max(1);
            if severity >= 2 {
                city.population = city.population.saturating_sub(1).max(1);
            }
            city.food = city.food.max(0) / 2;
            if city.hp < before.0 || city.population < before.1 || city.food < before.2 {
                victims.insert(city.owner);
            }
        }
        for (_, u) in game
            .units
            .iter_mut()
            .filter(|(_, u)| kind != DisasterKind::Drought && u.plot == id)
        {
            if u.hp > 0 {
                victims.insert(u.owner);
            }
            u.hp -= severity as i32 * 20;
        }
    }
    let dead: Vec<_> = game
        .units
        .iter()
        .filter(|(_, u)| u.hp <= 0)
        .map(|(id, u)| (id, u.owner))
        .collect();
    for (unit, owner) in dead {
        game.units.remove(unit);
        if let Some(p) = game.players.get_mut(owner) {
            p.units.retain(|id| *id != unit);
        }
    }
    for victim in victims {
        crate::congress::disaster(game, victim);
    }
    game.systems.environment.events.push(Event::Disaster {
        turn: game.turn,
        kind,
        epicenter,
        severity,
        affected,
    });
}
fn sea_rise(game: &mut Game, phase: u8) {
    let mut affected = Vec::new();
    let ids: Vec<_> = game
        .systems
        .environment
        .hazards
        .iter()
        .filter_map(|(&id, h)| h.lowland.filter(|level| phase >= *level * 2).map(|_| id))
        .collect();
    for id in ids {
        let protected = game.cities.iter().any(|(cid, c)| {
            c.territory.contains(&id) && buildings(game, cid).any(|b| b == "flood_barrier")
        });
        if protected {
            continue;
        }
        let h = game.systems.environment.hazards.get_mut(&id).unwrap();
        if h.submerged {
            continue;
        }
        h.flooded = true;
        affected.push(id);
        let p = game.board.get_mut(id).unwrap();
        p.pillaged = true;
        if let Some(i) = p.improvement.as_mut() {
            i.pillaged = true;
        }
        if let Some(d) = p.district.and_then(|d| game.districts.get_mut(d)) {
            d.pillaged = true;
        }
        // City centers remain habitable: city destruction/evacuation is deliberately unsupported.
        if phase > h.lowland.unwrap() * 2 && p.city.is_none() {
            h.submerged = true;
            p.terrain = Terrain::Coast;
            p.feature = None;
            p.resource = None;
            p.improvement = None;
            p.wonder = None;
            p.road = 0;
            if let Some(did) = p.district.take()
                && let Some(d) = game.districts.remove(did)
                && let Some(c) = game.cities.get_mut(d.city)
            {
                c.districts.retain(|id| *id != did);
            }
        }
    }
    game.systems.environment.events.push(Event::SeaRise {
        turn: game.turn,
        phase,
        affected,
    });
}
const ERAS: [Era; 9] = [
    Era::Ancient,
    Era::Classical,
    Era::Medieval,
    Era::Renaissance,
    Era::Industrial,
    Era::Modern,
    Era::Atomic,
    Era::Information,
    Era::Future,
];
pub fn on_round(_rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let phase = (game.world.co2.max(0) / 10_000).min(7) as u8;
    if phase > game.systems.environment.climate_phase {
        for level in game.systems.environment.climate_phase + 1..=phase {
            sea_rise(game, level);
        }
        game.systems.environment.climate_phase = phase;
        game.world.climate = i32::from(phase);
    }
    let current = ERAS.iter().position(|e| *e == game.world.era).unwrap_or(0);
    let majors: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .map(|(id, p)| (id, p.era))
        .collect();
    let advanced = majors
        .iter()
        .filter(|(_, era)| *era > game.world.era)
        .count();
    let elapsed = game
        .turn
        .saturating_sub(game.systems.environment.world_era_started);
    if current < 8
        && (elapsed >= 40 || (elapsed >= 20 && !majors.is_empty() && advanced * 2 >= majors.len()))
    {
        let era = ERAS[current + 1];
        game.world.era = era;
        game.systems.environment.world_era_started = game.turn;
        for (id, _) in majors {
            let score = game.players.get(id).unwrap().era_score;
            let cities = game.players.get(id).unwrap().cities.len() as i32;
            let e = game.systems.environment.eras.entry(id).or_default();
            let earned = score - e.start_score;
            let golden = earned >= e.golden_threshold;
            e.age = if golden {
                if e.age == Age::Dark {
                    Age::Heroic
                } else {
                    Age::Golden
                }
            } else if earned < e.dark_threshold {
                Age::Dark
            } else {
                Age::Normal
            };
            e.start_score = score;
            e.dark_threshold = 12 + cities;
            e.golden_threshold = 24 + cities;
            e.pending_dedication = true;
            e.remaining_dedications = if e.age == Age::Heroic { 3 } else { 1 };
            e.dedication = None;
            e.dedications.clear();
        }
        game.systems.environment.events.push(Event::EraChanged {
            turn: game.turn,
            era,
        });
    }
    // Exactly one chance draw, then one candidate draw and one severity draw on success.
    let chance = 8 + u32::from(phase) * 2;
    if game.rng.gameplay.below(100).unwrap() < chance {
        let mut candidates = Vec::new();
        for id in game.board.ids() {
            let p = game.board.get(id).unwrap();
            if p.river || p.feature == Some(Feature::Floodplains) {
                candidates.push((DisasterKind::Flood, id));
            }
            if matches!(
                p.terrain,
                Terrain::Grassland | Terrain::Plains | Terrain::Desert
            ) && !p.river
            {
                candidates.push((DisasterKind::Drought, id));
            }
            if crate::query::is_water(p) {
                candidates.push((DisasterKind::Storm, id));
            }
            if game
                .systems
                .environment
                .hazards
                .get(&id)
                .is_some_and(|h| h.volcano)
            {
                candidates.push((DisasterKind::Volcano, id));
            }
        }
        if let Some(index) = game.rng.gameplay.below(candidates.len() as u32) {
            let (kind, id) = candidates[index as usize];
            let severity = game.rng.gameplay.below(3).unwrap() + 1;
            resolve_disaster(game, kind, id, severity);
        }
    }
    vec![]
}
pub fn validate_state(_rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (id, h) in &game.systems.environment.hazards {
        if game.board.get(*id).is_none() || h.lowland.is_some_and(|n| !(1..=3).contains(&n)) {
            return Err("invalid environment hazard metadata".into());
        }
    }
    if game.systems.environment.climate_phase > 7 {
        return Err("invalid climate phase".into());
    }
    Ok(())
}

/// Add missing public-content infrastructure. Existing catalog entries retain their yields.
pub fn install_rules(rules: &mut Ruleset) {
    use crate::rules::{BuildingDef, ImprovementDef, Requirements};
    let req = |tech: &str| Requirements {
        technology: Some(tech.into()),
        ..Default::default()
    };
    for (key, name, district, cost, tech, prior, yields) in [
        (
            "oil_power_plant",
            "Oil Power Plant",
            "industrial_zone",
            360,
            "electricity",
            Some("factory"),
            Yields {
                production: 300,
                ..Yields::ZERO
            },
        ),
        (
            "flood_barrier",
            "Flood Barrier",
            "city_center",
            300,
            "computers",
            None,
            Yields::ZERO,
        ),
    ] {
        rules.buildings.entry(key.into()).or_insert(BuildingDef {
            name: name.into(),
            district: district.into(),
            cost: cost * 100,
            gold_cost: cost * 400,
            prerequisite_building: prior.map(str::to_owned),
            requirements: req(tech),
            yields,
            ..Default::default()
        });
    }
    for (key, name, tech, terrains, hills) in [
        (
            "solar_farm",
            "Solar Farm",
            "satellites",
            vec![Terrain::Grassland, Terrain::Plains, Terrain::Desert],
            false,
        ),
        (
            "wind_farm",
            "Wind Farm",
            "composites",
            vec![
                Terrain::Grassland,
                Terrain::Plains,
                Terrain::Desert,
                Terrain::Tundra,
            ],
            true,
        ),
        (
            "offshore_wind_farm",
            "Offshore Wind Farm",
            "composites",
            vec![Terrain::Coast],
            false,
        ),
        (
            "geothermal_plant",
            "Geothermal Plant",
            "synthetic_materials",
            vec![
                Terrain::Grassland,
                Terrain::Plains,
                Terrain::Desert,
                Terrain::Tundra,
            ],
            false,
        ),
    ] {
        rules
            .improvements
            .entry(key.into())
            .or_insert(ImprovementDef {
                name: name.into(),
                yields: Yields {
                    production: 100,
                    ..Yields::ZERO
                },
                valid_terrains: terrains,
                requires_hills: hills,
                requirements: req(tech),
                ..Default::default()
            });
    }
}

fn golden_dedication(game: &Game, actor: PlayerId, dedication: Dedication) -> bool {
    game.systems.environment.eras.get(&actor).is_some_and(|e| {
        matches!(e.age, Age::Golden | Age::Heroic) && e.dedications.contains(&dedication)
    })
}
pub fn unit_movement_bonus(game: &Game, actor: PlayerId, kind: &str) -> i32 {
    if (kind == "builder" && golden_dedication(game, actor, Dedication::Monumentality))
        || (matches!(kind, "missionary" | "apostle" | "inquisitor")
            && golden_dedication(game, actor, Dedication::Exodus))
    {
        2
    } else {
        0
    }
}
pub fn unit_charge_bonus(game: &Game, actor: PlayerId, kind: &str) -> u32 {
    if matches!(kind, "missionary" | "apostle" | "inquisitor")
        && golden_dedication(game, actor, Dedication::Exodus)
    {
        2
    } else {
        0
    }
}
pub fn purchase_cost(
    game: &Game,
    actor: PlayerId,
    unit: &crate::rules::UnitDef,
    faith: bool,
) -> Option<i32> {
    let monument = golden_dedication(game, actor, Dedication::Monumentality);
    let civilian = unit.class == crate::rules::UnitClass::Civilian;
    let base = if faith {
        if unit.faith_cost > 0 {
            unit.faith_cost
        } else if monument && civilian {
            unit.cost * 2
        } else {
            return None;
        }
    } else {
        unit.gold_cost
    };
    if base <= 0 {
        return None;
    }
    Some(if monument && (unit.can_found || unit.can_improve) {
        base * 70 / 100
    } else {
        base
    })
}

pub fn religion_converted(game: &mut Game, actor: PlayerId, city: CityId) {
    let e = game.systems.environment.eras.entry(actor).or_default();
    let first = e.milestones.insert(format!("converted:{}", city.0));
    let eligible =
        matches!(e.age, Age::Normal | Age::Dark) && e.dedication == Some(Dedication::Exodus);
    if first && eligible {
        award_era_score(game, actor, 2, "first religious conversion");
    }
}

pub fn improvement_allowed(game: &Game, plot: PlotId, kind: &str) -> bool {
    let Some(p) = game.board.get(plot) else {
        return false;
    };
    match kind {
        "geothermal_plant" => p.feature == Some(Feature::Geothermal),
        "solar_farm" => !p.hills && !crate::query::is_water(p),
        "wind_farm" => p.hills && !crate::query::is_water(p),
        "offshore_wind_farm" => p.terrain == Terrain::Coast,
        _ => true,
    }
}
pub fn research_boost_bonus(game: &Game, actor: PlayerId, civic: bool) -> i32 {
    if golden_dedication(
        game,
        actor,
        if civic {
            Dedication::PenBrushVoice
        } else {
            Dedication::FreeInquiry
        },
    ) {
        10
    } else {
        0
    }
}

pub fn city_amenities(_rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let preview;
    let power = if let Some(p) = game.systems.environment.power.get(&city) {
        p
    } else {
        preview = preview_power(game, c.owner).0;
        &preview[&city]
    };
    let mut remaining = power.supplied;
    let mut total = 0;
    for b in buildings(game, city) {
        let need = power_building(b).0;
        if remaining >= need {
            remaining -= need;
            total += match b {
                "stadium" | "aquatics_center" => 2,
                "shopping_mall" => 1,
                _ => 0,
            };
        }
    }
    total
}
