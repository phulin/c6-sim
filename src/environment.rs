//! Public-documentation-inspired, approximate Gathering Storm environment and ages.
use crate::{ids::*, model::*, rules::Ruleset, yields::Yields};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
mod disasters;
pub use disasters::*;
mod ages;
mod power;
pub use ages::*;
pub use power::*;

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
    HicSuntDracones,
    ReformTheCoinage,
    HeartbeatOfSteam,
    ToArms,
    BodyguardOfLies,
    WishYouWereHere,
    SkyAndStars,
    AutomatonWarfare,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    ChooseDedication { dedication: Dedication },
    ClaimUnitReward { kind: String, plot: PlotId },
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
    #[serde(default)]
    pub golden_ages: u32,
    #[serde(default)]
    pub dark_ages: u32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HazardMetadata {
    pub lowland: Option<u8>,
    pub volcano: bool,
    #[serde(default)]
    pub volcanic_soil: bool,
    pub fertility: Yields,
    #[serde(default)]
    pub weather_fertility: Yields,
    pub drought_until: u32,
    #[serde(default)]
    pub fire_until: u32,
    #[serde(default)]
    pub fallout_until: u32,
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
    ForestFire,
    Blizzard,
    Sandstorm,
    Tornado,
    Hurricane,
    NuclearAccident,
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
    HistoricMoment {
        player: PlayerId,
        moment: HistoricMoment,
        points: i32,
    },
    EraScore {
        player: PlayerId,
        points: i32,
        reason: String,
    },
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub weather: Vec<ActiveWeather>,
    pub next_moment_event: u64,
    pub pending_unit_rewards: BTreeMap<PlayerId, Vec<String>>,
    pub co2_per_point: i32,
    pub initial_removable_features: u32,
    pub cleared_features: u32,
    pub power_context: BTreeMap<PlayerId, String>,
    pub reactor_age: BTreeMap<DistrictId, u32>,
    pub historic_moments: BTreeMap<PlayerId, BTreeSet<String>>,
    pub world_firsts: BTreeSet<String>,
    /// 100 is Standard. This independent timing/threshold scale is public.
    pub speed_percent: u32,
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
                volcano: crate::geography::volcano_profile(game, id).is_some_and(|v| v.active)
                    || p.terrain == Terrain::Mountain && hash % 11 == 0,
                ..Default::default()
            },
        );
    }
    game.systems.environment.hazards = hazards;
    game.systems.environment.initial_removable_features = game
        .board
        .plots
        .iter()
        .filter(|p| {
            matches!(
                p.feature,
                Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
            )
        })
        .count() as u32;
    // Custom dimensions use nearest stock map area; explicit setup may override.
    let area = game.board.width * game.board.height;
    game.systems.environment.co2_per_point = [
        (1144u32, 250_000),
        (2376, 500_000),
        (3404, 750_000),
        (4536, 1_000_000),
        (5760, 1_250_000),
        (6996, 1_500_000),
    ]
    .into_iter()
    .min_by_key(|(size, _)| size.abs_diff(area))
    .unwrap()
    .1;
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
pub fn power_building(key: &str) -> (u32, Yields) {
    match key {
        "electronics_factory" => (
            2,
            Yields {
                production: 500,
                ..Yields::ZERO
            },
        ),
        "factory" => (
            2,
            Yields {
                production: 300,
                ..Yields::ZERO
            },
        ),
        "airport" => (
            3,
            Yields {
                production: 200,
                ..Yields::ZERO
            },
        ),
        "film_studio" => (
            3,
            Yields {
                culture: 400,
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
        "stadium" | "aquatic_center" => (2, Yields::ZERO),
        _ => (0, Yields::ZERO),
    }
}
/// Immutable dispatch preview; no fuel or random state is consumed.
fn dispatch_power(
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
    let mut surplus = BTreeMap::new();
    for (city, c) in game.cities.iter().filter(|(_, c)| c.owner == actor) {
        let demand = buildings(game, city)
            .map(|b| power_building(b).0)
            .sum::<u32>();
        let mut supplied = renewable_power(game, city).min(demand);
        for (plant, resource, per) in [
            ("nuclear_power_plant", "uranium", 16),
            ("oil_power_plant", "oil", 4),
            ("coal_power_plant", "coal", 4),
        ] {
            let plants: Vec<_> = game
                .districts
                .iter()
                .filter(|(_, d)| {
                    !d.pillaged
                        && d.buildings.contains(plant)
                        && game
                            .cities
                            .get(d.city)
                            .is_some_and(|source| source.owner == actor)
                        && game.board.distance(d.plot, c.plot).is_some_and(|n| {
                            n <= 6 + crate::diplomacy::citystate_regional_range(game, actor)
                        })
                })
                .map(|(id, d)| (id, d.city))
                .collect();
            for (source, source_city) in plants {
                let per =
                    per + crate::diplomacy::industrialist_power_per_resource(game, source_city);
                let available = fuel.get(resource).copied().unwrap_or(0).max(0) as u32;
                let spare = surplus.entry(source).or_insert(0u32);
                let from_spare = (*spare).min(demand - supplied);
                supplied += from_spare;
                *spare -= from_spare;
                if supplied < demand {
                    let burn = (demand - supplied).div_ceil(per).min(available);
                    *fuel.entry(resource.into()).or_default() -= burn as i32;
                    if burn > 0 {
                        *used.entry(resource.into()).or_default() += burn as i32;
                    }
                    let generated = burn * per;
                    let allocated = generated.min(demand - supplied);
                    supplied += allocated;
                    *spare += generated - allocated;
                }
                if supplied == demand {
                    break;
                }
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
    let power = effective_power(game, city);
    let mut remaining = power.supplied;
    let mut result = Yields::ZERO;
    for b in buildings(game, city) {
        let (need, mut extra) = power_building(b);
        if remaining >= need {
            remaining -= need;
            if need > 0
                && game
                    .players
                    .get(c.owner)
                    .is_some_and(|p| p.civilization == "england")
            {
                for value in [
                    &mut extra.food,
                    &mut extra.production,
                    &mut extra.gold,
                    &mut extra.science,
                    &mut extra.culture,
                    &mut extra.faith,
                ] {
                    if *value > 0 {
                        *value += 400;
                    }
                }
            }
            if let Some(definition) = _rules.buildings.get(b) {
                let family = _rules
                    .unique_content
                    .get(&definition.district)
                    .and_then(|content| content.replaces.as_deref())
                    .unwrap_or(&definition.district);
                extra = crate::query::apply_yield_percent(
                    extra,
                    crate::ordinary_content::building_yield_percent(_rules, game, city, family),
                );
            }
            result += extra;
        }
    }
    if buildings(game, city).any(|b| b == "electronics_factory")
        && game
            .players
            .get(c.owner)
            .is_some_and(|p| p.technologies.contains("electricity"))
    {
        result.culture += 400;
    }
    result += regional_yields(_rules, game, city);
    for (_, d) in game
        .districts
        .iter()
        .filter(|(_, d)| d.city == city && !d.pillaged && d.buildings.contains("coal_power_plant"))
    {
        result.production +=
            crate::query::district_adjacency(_rules, game, d.plot, &d.kind).production;
    }
    if let Some(era) = game.systems.environment.eras.get(&c.owner)
        && matches!(era.age, Age::Golden | Age::Heroic)
    {
        for (_, d) in game
            .districts
            .iter()
            .filter(|(_, d)| d.city == city && !d.pillaged)
        {
            if era.dedications.contains(&Dedication::HeartbeatOfSteam) && d.kind == "campus" {
                result.production +=
                    crate::query::district_adjacency(_rules, game, d.plot, &d.kind).science;
            }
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
    if h.drought_until > game.turn {
        if !drought_food_protected(game, plot) {
            y.food -= 200;
        }
        y.production -= 100;
    }
    if h.fire_until > game.turn || h.fallout_until > game.turn || flood_at(game, plot) {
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
    if let Command::ClaimUnitReward { kind, plot } = cmd {
        if !game
            .systems
            .environment
            .pending_unit_rewards
            .get(&actor)
            .is_some_and(|rewards| rewards.contains(kind))
        {
            return Err("unit reward is not pending".into());
        }
        if !unit_reward_plots(_rules, game, actor, kind).contains(plot) {
            return Err("reward placement is not available".into());
        }
        return Ok(());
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
    let Command::ChooseDedication { dedication } = cmd else {
        unreachable!("reward branch handled above")
    };
    if !available_dedications(game.world.era).contains(dedication) {
        return Err("dedication unavailable in this world era".into());
    }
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
    if let Command::ClaimUnitReward { kind, plot } = cmd {
        return claim_unit_reward(_rules, game, actor, &kind, plot);
    }
    let Command::ChooseDedication { dedication } = cmd else {
        unreachable!("reward branch handled above")
    };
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
                baseline.push(format!("industrial-building:{}:{b}", id.0));
                baseline.push(format!("aerodrome-building:{}:{b}", id.0));
            }
        }
    }
    let e = game.systems.environment.eras.entry(actor).or_default();
    e.milestones.extend(baseline);
    e.dedication = Some(dedication);
    e.dedications.insert(dedication);
    e.remaining_dedications = e.remaining_dedications.saturating_sub(1);
    e.pending_dedication = e.remaining_dedications > 0;
    dedication_chosen(_rules, game, actor, dedication);
    vec!["dedication chosen".into()]
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let mut commands: Vec<_> = available_dedications(game.world.era)
        .into_iter()
        .map(|dedication| Command::ChooseDedication { dedication })
        .filter(|c| validate(rules, game, actor, c).is_ok())
        .collect();
    if let Some(rewards) = game.systems.environment.pending_unit_rewards.get(&actor) {
        for kind in rewards {
            for plot in unit_reward_plots(rules, game, actor, kind) {
                commands.push(Command::ClaimUnitReward {
                    kind: kind.clone(),
                    plot,
                });
            }
        }
    }
    commands
}
pub fn award_era_score(game: &mut Game, actor: PlayerId, points: i32, reason: &str) {
    let taj = points >= 2
        && game
            .world
            .wonders
            .get("taj_mahal")
            .and_then(|city| game.cities.get(*city))
            .is_some_and(|c| c.owner == actor);
    let points = points + i32::from(taj);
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
    advance_reactors(game, actor);
    dedication_upkeep(_rules, game, actor);
    let (power, used) = preview_power(game, actor);
    if used.values().any(|n| *n > 0)
        && let Some((city, _)) = power.iter().next()
    {
        historic_moment(game, actor, HistoricMoment::PowerConnected { city: *city });
    }
    game.systems.environment.power.extend(power);
    let mut emissions = 0;
    if let Some(p) = game.players.get_mut(actor) {
        for (resource, amount) in used {
            *p.resources.entry(resource.clone()).or_default() -= amount;
            emissions += amount
                * match resource.as_str() {
                    "coal" => 3280,
                    "oil" => 1960,
                    _ => 768,
                };
        }
    }
    *game.systems.environment.emissions.entry(actor).or_default() += emissions;
    game.world.co2 = game.world.co2.saturating_add(emissions);
    game.systems
        .environment
        .power_context
        .insert(actor, power_context(game, actor));
    let mut milestones = Vec::new();
    let dedication = game
        .systems
        .environment
        .eras
        .get(&actor)
        .filter(|e| {
            matches!(e.age, Age::Normal | Age::Dark)
                || game
                    .players
                    .get(actor)
                    .is_some_and(|p| p.civilization == "georgia")
        })
        .and_then(|e| e.dedication);
    if let Some(p) = game.players.get(actor) {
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
                if dedication == Some(Dedication::HeartbeatOfSteam) {
                    for b in &d.buildings {
                        if _rules
                            .buildings
                            .get(b)
                            .and_then(|def| def.requirements.technology.as_ref())
                            .and_then(|t| _rules.technologies.get(t))
                            .is_some_and(|t| t.era >= Era::Industrial)
                        {
                            milestones.push((format!("industrial-building:{}:{b}", id.0), 2));
                        }
                    }
                }
                if dedication == Some(Dedication::SkyAndStars) && d.kind == "aerodrome" {
                    for b in &d.buildings {
                        milestones.push((format!("aerodrome-building:{}:{b}", id.0), 1));
                    }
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
    let volcano_profile = (kind == DisasterKind::Volcano)
        .then(|| crate::geography::volcano_profile(game, epicenter))
        .flatten();
    let affected = disaster_footprint(game, kind, epicenter);
    let mut victims = BTreeSet::new();
    let mut cities_hit = BTreeSet::new();
    for &id in &affected {
        let owning_city = game
            .cities
            .iter()
            .find(|(_, c)| c.territory.contains(&id))
            .map(|(cid, _)| cid);
        let egypt = kind == DisasterKind::Flood
            && game
                .board
                .get(id)
                .and_then(|p| p.owner)
                .and_then(|owner| game.players.get(owner))
                .is_some_and(|p| p.civilization == "egypt");
        let (dam_protected, bath_protected) = if kind == DisasterKind::Flood {
            river_flood_protection(game, id)
        } else {
            (false, false)
        };
        let protected = egypt || dam_protected || bath_protected;
        let bath_faith = bath_protected
            && game
                .world
                .wonders
                .get("great_bath")
                .and_then(|city| game.cities.get(*city))
                .is_some_and(|c| c.territory.contains(&id));
        let infrastructure_immune = protected
            || kind == DisasterKind::Drought
            || owning_city
                .is_some_and(|cid| crate::diplomacy::environmental_damage_immune(game, cid));
        let plot_owner = game.board.get(id).and_then(|p| p.owner);
        let plot_civilization = plot_owner
            .and_then(|p| game.players.get(p))
            .map(|p| p.civilization.as_str())
            .unwrap_or("")
            .to_owned();
        let unit_damage: BTreeMap<UnitId, i32> = game
            .units
            .iter()
            .filter(|(_, u)| u.plot == id)
            .map(|(uid, u)| {
                let player = game.players.get(u.owner);
                let immune = player.is_some_and(|p| {
                    kind == DisasterKind::Blizzard && p.civilization == "russia"
                        || matches!(kind, DisasterKind::Hurricane | DisasterKind::Storm)
                            && p.civilization == "japan"
                            && p.leader == "hojo_tokimune"
                });
                let doubled = plot_owner.is_some_and(|owner| {
                    owner != u.owner && crate::systems::is_at_war(game, u.owner, owner)
                }) && (kind == DisasterKind::Blizzard
                    && plot_civilization == "russia"
                    || matches!(kind, DisasterKind::Hurricane | DisasterKind::Storm)
                        && plot_civilization == "japan");
                (
                    uid,
                    if immune {
                        0
                    } else {
                        severity as i32 * 20 * if doubled { 2 } else { 1 }
                    },
                )
            })
            .collect();
        if !infrastructure_immune
            && volcano_profile.is_none_or(|v| v.district_damage)
            && let Some(did) = game.board.get(id).and_then(|p| p.district)
            && game
                .districts
                .get(did)
                .is_some_and(crate::production::district_operational)
        {
            crate::religion::on_natural_disaster_district_pillaged(game, did);
        }
        let p = game.board.get_mut(id).unwrap();
        if !infrastructure_immune && let Some(i) = p.improvement.as_mut() {
            if (!i.pillaged || (kind == DisasterKind::Volcano && severity == 3))
                && let Some(owner) = p.owner
            {
                victims.insert(owner);
            }
            i.pillaged = true;
        }
        if !infrastructure_immune {
            p.pillaged = true;
        }
        if !infrastructure_immune
            && volcano_profile.is_none_or(|v| v.district_damage)
            && let Some(d) = p.district.and_then(|d| game.districts.get_mut(d))
            && crate::production::district_completed(d)
        {
            if !d.pillaged
                && let Some(city) = game.cities.get(d.city)
            {
                victims.insert(city.owner);
            }
            d.pillaged = true;
        }
        if !infrastructure_immune
            && (kind == DisasterKind::Volcano && severity == 3 || kind == DisasterKind::ForestFire)
        {
            if !p
                .improvement
                .as_ref()
                .is_some_and(|i| i.kind == "rock_hewn_church")
            {
                p.improvement = None;
            }
            if kind != DisasterKind::ForestFire {
                p.feature = None;
            }
        }
        let h = game.systems.environment.hazards.entry(id).or_default();
        if kind == DisasterKind::Volcano {
            h.volcanic_soil = true;
        }
        if bath_faith {
            h.fertility.faith += 100;
        }
        match kind {
            DisasterKind::Drought => {
                if !protected {
                    if game.systems.environment.climate_phase >= 5 {
                        h.fertility = h.fertility - h.weather_fertility;
                        h.weather_fertility = Yields::ZERO;
                    }
                    h.drought_until = game.turn.saturating_add(
                        10 * speed_percent_raw(game.systems.environment.speed_percent) / 100,
                    );
                }
            }
            DisasterKind::ForestFire => {
                if !protected {
                    h.fire_until = game.turn.saturating_add(3);
                }
            }
            DisasterKind::NuclearAccident => {
                h.fallout_until = game.turn.saturating_add(10);
            }
            DisasterKind::Flood
            | DisasterKind::Volcano
            | DisasterKind::Storm
            | DisasterKind::Hurricane
            | DisasterKind::Sandstorm
                if (kind == DisasterKind::Volcano
                    || game.systems.environment.climate_phase < 4) =>
            {
                h.fertility.food = (h.fertility.food
                    + if kind == DisasterKind::Flood && (dam_protected || bath_protected) {
                        50
                    } else {
                        volcano_profile.map_or(100, |v| v.fertility_food)
                    })
                .min(500);
                if matches!(
                    kind,
                    DisasterKind::Storm | DisasterKind::Hurricane | DisasterKind::Sandstorm
                ) {
                    h.weather_fertility.food =
                        (h.weather_fertility.food + 100).min(h.fertility.food);
                }
                if kind == DisasterKind::Volcano {
                    h.fertility.production = (h.fertility.production
                        + volcano_profile.map_or(100, |v| v.fertility_production))
                    .min(500);
                }
            }
            DisasterKind::Storm | DisasterKind::Hurricane | DisasterKind::Sandstorm
                if game.systems.environment.climate_phase >= 5 =>
            {
                h.fertility = h.fertility - h.weather_fertility;
                h.weather_fertility = Yields::ZERO;
            }
            _ => (),
        }
        if kind != DisasterKind::Drought
            && !protected
            && let Some(cid) = p.city.or(if kind == DisasterKind::ForestFire {
                owning_city
            } else {
                None
            })
            && cities_hit.insert(cid)
            && let Some(city) = game.cities.get_mut(cid)
        {
            let before = (city.hp, city.population, city.food);
            city.hp = (city.hp - severity as i32 * 15).max(1);
            if severity >= 2 {
                city.population = city
                    .population
                    .saturating_sub(volcano_profile.map_or(1, |v| v.population_loss))
                    .max(1);
            }
            city.food = city.food.max(0) / 2;
            if city.hp < before.0 || city.population < before.1 || city.food < before.2 {
                victims.insert(city.owner);
            }
        }
        for (uid, u) in game
            .units
            .iter_mut()
            .filter(|(_, u)| kind != DisasterKind::Drought && !protected && u.plot == id)
        {
            if u.hp > 0 && unit_damage.get(&uid).copied().unwrap_or(0) > 0 {
                victims.insert(u.owner);
            }
            u.hp -= unit_damage.get(&uid).copied().unwrap_or(0);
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
        .filter_map(|(&id, h)| {
            h.lowland
                .filter(|level| phase >= flood_phase(*level))
                .map(|_| id)
        })
        .collect();
    for id in ids {
        let protected = game.cities.iter().any(|(cid, c)| {
            c.territory.contains(&id) && buildings(game, cid).any(|b| b == "flood_barrier")
        });
        if protected {
            if let Some(h) = game.systems.environment.hazards.get_mut(&id)
                && !h.submerged
            {
                h.flooded = false;
            }
            continue;
        }
        if let Some(did) = game.board.get(id).and_then(|p| p.district)
            && game
                .districts
                .get(did)
                .is_some_and(crate::production::district_operational)
        {
            crate::religion::on_natural_disaster_district_pillaged(game, did);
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
        if let Some(d) = p.district.and_then(|d| game.districts.get_mut(d))
            && crate::production::district_completed(d)
        {
            d.pillaged = true;
        }
        // Public rules: City Centers cannot be submerged.
        if phase >= submerge_phase(h.lowland.unwrap()) && p.city.is_none() {
            h.submerged = true;
            h.fertility = Yields::ZERO;
            h.weather_fertility = Yields::ZERO;
            h.volcanic_soil = false;
            h.drought_until = 0;
            h.fire_until = 0;
            p.terrain = Terrain::Coast;
            p.feature = None;
            p.resource = None;
            p.improvement = None;
            p.wonder = None;
            p.road = 0;
            if let Some(did) = p.district.take()
                && let Some(d) = game.districts.remove(did)
            {
                if let Some(c) = game.cities.get_mut(d.city) {
                    c.districts.retain(|id| *id != did);
                }
                crate::production::district_removed(game, did, &d);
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
    advance_weather(game);
    let phase = climate_phase_for_emissions(game);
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
        && (elapsed >= 40 * speed_percent(game) / 100
            || (elapsed >= 20 * speed_percent(game) / 100
                && !majors.is_empty()
                && advanced * 2 >= majors.len()))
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
            if matches!(e.age, Age::Golden | Age::Heroic) {
                e.golden_ages += 1;
            }
            if e.age == Age::Dark {
                e.dark_ages += 1;
            }
            e.start_score = score;
            let shift = 5 * (e.golden_ages as i32 - e.dark_ages as i32);
            e.dark_threshold = (12 + cities + shift).max(0);
            e.golden_threshold = (24 + cities + shift).max(e.dark_threshold + 1);
            e.pending_dedication = true;
            e.remaining_dedications = if e.age == Age::Heroic { 3 } else { 1 };
            e.dedication = None;
            e.dedications.clear();
            crate::engine::emit_game_event(
                game,
                crate::engine::GameEvent::EraChanged { actor: id, era },
            );
        }
        game.systems.environment.events.push(Event::EraChanged {
            turn: game.turn,
            era,
        });
    }
    // Exactly one chance draw, then one candidate draw and one severity draw on success.
    let phase = game.systems.environment.climate_phase;
    let chance = 8 + u32::from(phase) * 2;
    if game.rng.gameplay.below(100).unwrap() < chance {
        let candidates = disaster_candidates(game);
        if let Some(index) = game.rng.gameplay.below(candidates.len() as u32) {
            let (kind, id) = candidates[index as usize];
            let severity = game.rng.gameplay.below(3).unwrap() + 1;
            resolve_disaster(game, kind, id, severity);
            if matches!(
                kind,
                DisasterKind::Hurricane
                    | DisasterKind::Blizzard
                    | DisasterKind::Sandstorm
                    | DisasterKind::Tornado
            ) {
                game.systems.environment.weather.push(ActiveWeather {
                    kind,
                    plot: id,
                    severity,
                    remaining: 2,
                    direction: (id.0 as usize) % 6,
                });
            }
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
    let state = &game.systems.environment;
    if state.speed_percent > 1000
        || state.co2_per_point < 0
        || state.weather.iter().any(|w| {
            game.board.get(w.plot).is_none()
                || w.remaining > 2
                || w.direction >= 6
                || !(1..=3).contains(&w.severity)
        })
    {
        return Err("invalid environment simulation parameters".into());
    }
    if state.pending_unit_rewards.iter().any(|(actor, rewards)| {
        game.players.get(*actor).is_none() || rewards.iter().any(|k| k != "giant_death_robot")
    }) {
        return Err("invalid pending environment reward".into());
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
            80,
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
    if let Some(d) = rules.buildings.get_mut("flood_barrier") {
        d.gold_cost = 0;
        d.maintenance = 100;
    }
    rules
        .buildings
        .entry("hydroelectric_dam".into())
        .or_insert(BuildingDef {
            name: "Hydroelectric Dam".into(),
            district: "dam".into(),
            cost: 44000,
            gold_cost: 176000,
            maintenance: 100,
            requirements: req("electricity"),
            ..Default::default()
        });
    if let Some(d) = rules.buildings.get_mut("coal_power_plant") {
        d.yields = Yields::ZERO;
    }
    if let Some(d) = rules.buildings.get_mut("nuclear_power_plant") {
        d.yields = Yields {
            production: 400,
            science: 300,
            ..Yields::ZERO
        };
    }
    for (key, name, cost, tech) in [
        (
            "recommission_nuclear_reactor",
            "Recommission Nuclear Reactor",
            400,
            "nuclear_fission",
        ),
        (
            "convert_to_coal_power",
            "Convert to Coal Power",
            300,
            "industrialization",
        ),
        (
            "convert_to_oil_power",
            "Convert to Oil Power",
            300,
            "electricity",
        ),
        (
            "convert_to_nuclear_power",
            "Convert to Nuclear Power",
            300,
            "nuclear_fission",
        ),
    ] {
        rules
            .projects
            .entry(key.into())
            .or_insert(crate::rules::ProjectDef {
                name: name.into(),
                cost: cost * 100,
                district: Some("industrial_zone".into()),
                requirements: req(tech),
                ..Default::default()
            });
    }
    rules
        .projects
        .entry("carbon_recapture".into())
        .or_insert(crate::rules::ProjectDef {
            name: "Carbon Recapture".into(),
            cost: 40000,
            district: Some("industrial_zone".into()),
            requirements: Requirements {
                civic: Some("global_warming_mitigation".into()),
                ..Default::default()
            },
            ..Default::default()
        });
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

pub fn golden_dedication(game: &Game, actor: PlayerId, dedication: Dedication) -> bool {
    game.systems.environment.eras.get(&actor).is_some_and(|e| {
        matches!(e.age, Age::Golden | Age::Heroic) && e.dedications.contains(&dedication)
    })
}
pub fn unit_movement_bonus(game: &Game, actor: PlayerId, kind: &str) -> i32 {
    if (kind == "builder" && golden_dedication(game, actor, Dedication::Monumentality))
        || (matches!(kind, "missionary" | "apostle" | "inquisitor" | "guru")
            && golden_dedication(game, actor, Dedication::Exodus))
    {
        2
    } else {
        0
    }
}
pub fn unit_charge_bonus(game: &Game, actor: PlayerId, kind: &str) -> u32 {
    if matches!(kind, "missionary" | "apostle" | "inquisitor" | "guru")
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
    let georgia = game
        .players
        .get(actor)
        .is_some_and(|p| p.civilization == "georgia");
    let e = game.systems.environment.eras.entry(actor).or_default();
    let first = e.milestones.insert(format!("converted:{}", city.0));
    let eligible = (matches!(e.age, Age::Normal | Age::Dark) || georgia)
        && e.dedications.contains(&Dedication::Exodus);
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
    let own = power_breakdown(game, city);
    let mall = i32::from(own.powered_buildings.contains("shopping_mall"));
    let mut stadium = 0;
    let mut aquatics = 0;
    let extra = crate::diplomacy::citystate_regional_range(game, c.owner);
    for (_, d) in game.districts.iter().filter(|(_, d)| {
        !d.pillaged
            && game
                .cities
                .get(d.city)
                .is_some_and(|source| source.owner == c.owner)
    }) {
        let powered = power_breakdown(game, d.city);
        if d.buildings.contains("stadium")
            && game
                .board
                .distance(d.plot, c.plot)
                .is_some_and(|n| n <= 6 + extra)
            && powered.powered_buildings.contains("stadium")
        {
            stadium = 2;
        }
        if d.buildings.contains("aquatic_center")
            && game
                .board
                .distance(d.plot, c.plot)
                .is_some_and(|n| n <= 9 + extra)
            && powered.powered_buildings.contains("aquatic_center")
        {
            aquatics = 2;
        }
    }
    mall + stadium + aquatics
}
