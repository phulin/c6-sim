//! Tourism is stored in hundredths, with independent lifetime pressure per opponent.
use super::*;
use crate::congress::{WorkTourismEffect, work_tourism_effect};
use crate::modifier::{TourismPolicyScope, policy_tourism_percents};
use crate::ordinary_content::{
    TourismSource, no_religious_tourism_penalty, wonder_tourism_effects,
};

pub fn themed(game: &Game, city: CityId, building: &str) -> bool {
    let works: Vec<_> = game
        .systems
        .culture
        .works
        .iter()
        .enumerate()
        .filter(|(i, _)| !game.systems.culture.destroyed_works.contains(&(*i as u32)))
        .map(|(_, w)| w)
        .filter(|w| w.location.city() == Some(city) && w.location.building() == Some(building))
        .collect();
    collection_themed(game, city, building, &works, || {
        slot_capacity(&slots(game, city), building)
    })
}

fn slot_capacity(slots: &[Slot], building: &str) -> usize {
    slots.iter().filter(|s| s.building == building).count()
}

fn collection_themed(
    game: &Game,
    city: CityId,
    building: &str,
    works: &[&Work],
    capacity: impl FnOnce() -> usize,
) -> bool {
    if naturally_themed(building, works) {
        return true;
    }
    works.len() >= 2
        && game
            .cities
            .get(city)
            .and_then(|c| game.players.get(c.owner))
            .is_some_and(|p| p.leader == "kristina")
        && ((matches!(
            building,
            "art_museum"
                | "archaeological_museum"
                | "queens_bibliotheque"
                | "national_history_museum"
        ) && works.len() >= 3)
            || game.world.wonders.get(building) == Some(&city))
        && works.len() == capacity()
}

fn naturally_themed(building: &str, works: &[&Work]) -> bool {
    let [first, second, third] = works else {
        return false;
    };
    match building {
        "art_museum" => {
            matches!(first.kind, WorkKind::Art(k) if k != ArtKind::Unclassified)
                && second.kind == first.kind
                && third.kind == first.kind
                && first.creator != second.creator
                && first.creator != third.creator
                && second.creator != third.creator
        }
        "archaeological_museum" => {
            works
                .iter()
                .all(|w| w.kind == WorkKind::Artifact && w.era == first.era)
                && first.origin != second.origin
                && first.origin != third.origin
                && second.origin != third.origin
        }
        _ => false,
    }
}
fn work_yields(kind: WorkKind) -> (i32, i32, i32) {
    match kind {
        WorkKind::Writing => (200, 200, 0),
        WorkKind::Art(_) => (300, 200, 0),
        WorkKind::Artifact => (300, 300, 0),
        WorkKind::Music => (400, 400, 0),
        WorkKind::Relic => (0, 800, 400),
        WorkKind::Product => (0, 100, 0),
    }
}
fn work_base_yields(w: &Work) -> (i32, i32, i32) {
    match (w.kind, w.creator.as_str()) {
        (
            WorkKind::Writing,
            "sun_tzu" | "valmiki" | "rumi" | "beatrix_potter" | "gabriela_mistral",
        ) => (400, 400, 0),
        (WorkKind::Art(_), "kamal_ud_din_behzad" | "hasegawa_tohaku" | "wassily_kandinsky") => {
            (300, 400, 0)
        }
        _ => work_yields(w.kind),
    }
}
#[derive(Default)]
struct WorkCollection<'a> {
    operational: bool,
    live: Vec<&'a Work>,
    first_creator_slot: BTreeMap<&'a str, u8>,
    themed: bool,
}

struct WorkYieldFacts<'a> {
    id: u32,
    slot: &'a Slot,
    kind: WorkKind,
    theming: i32,
    yields: (i32, i32, i32),
}

fn work_yield_facts(
    game: &Game,
    includes_city: impl Fn(CityId) -> bool,
) -> impl Iterator<Item = WorkYieldFacts<'_>> {
    let culture = &game.systems.culture;
    let mut collections = BTreeMap::<_, WorkCollection<'_>>::new();
    let mut live = Vec::new();
    for (id, work) in culture.works.iter().enumerate() {
        let Some(slot) = work.location.slot().filter(|s| includes_city(s.city)) else {
            continue;
        };
        let key = slot.building.as_str();
        let collection = collections
            .entry((slot.city, key))
            .or_insert_with(|| WorkCollection {
                operational: building(game, slot.city, key),
                ..Default::default()
            });
        if !collection.operational {
            continue;
        }
        // The same-artist reduction uses earlier physical slots, including
        // destroyed records. Theming and yields use only live works.
        if key == "art_museum" {
            let first = collection
                .first_creator_slot
                .entry(work.creator.as_str())
                .or_insert(slot.index);
            *first = (*first).min(slot.index);
        }
        if !culture.destroyed_works.contains(&(id as u32)) {
            collection.live.push(work);
            live.push((id as u32, work, slot));
        }
    }

    let mut city_slots = BTreeMap::new();
    for (&(city, key), collection) in &mut collections {
        collection.themed = collection_themed(game, city, key, &collection.live, || {
            slot_capacity(
                city_slots.entry(city).or_insert_with(|| slots(game, city)),
                key,
            )
        });
    }

    // Keep the original Work ID order for per-work yield and Tourism arithmetic.
    live.into_iter().map(move |(id, work, slot)| {
        let collection = &collections[&(slot.city, slot.building.as_str())];
        let yields = if matches!(work.kind, WorkKind::Art(_))
            && collection
                .first_creator_slot
                .get(work.creator.as_str())
                .is_some_and(|&first| first < slot.index)
        {
            (100, 100, 0)
        } else {
            work_base_yields(work)
        };
        WorkYieldFacts {
            id,
            slot,
            kind: work.kind,
            theming: if collection.themed { 2 } else { 1 },
            yields,
        }
    })
}
fn reliquaries(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    if crate::religion::follower_belief_active(rules, game, city, "reliquaries") {
        3
    } else {
        1
    }
}
pub fn city_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let mut out = crate::culture::person_city_yields(rules, game, city);
    if game.systems.culture.works.is_empty() {
        return out;
    }
    for WorkYieldFacts {
        id,
        kind,
        theming: m,
        yields: (c, _, f),
        ..
    } in work_yield_facts(game, |id| id == city)
    {
        out += product_yields(game, id);
        out.culture += c * m;
        if let Some(owner) = game
            .cities
            .get(city)
            .and_then(|c| game.players.get(c.owner))
        {
            use crate::civilization::traits::{Trait, has};
            if has(rules, owner, Trait::Nkisi)
                && matches!(
                    kind,
                    WorkKind::Relic | WorkKind::Artifact | WorkKind::Art(ArtKind::Sculpture)
                )
            {
                // Nkisi is a work yield: theming doubles every bonus, while
                // Reliquaries triples only Relic Faith (including this bonus).
                out.food += 200 * m;
                out.production += 200 * m;
                out.gold += 400 * m;
                out.faith += 100
                    * m
                    * if kind == WorkKind::Relic {
                        reliquaries(rules, game, city)
                    } else {
                        1
                    };
            }
            if has(rules, owner, Trait::LithuanianUnion) && kind == WorkKind::Relic {
                out.gold += 400;
                out.culture += 200;
                out.faith += 200;
            }
            if owner.leader == "sundiata_keita" && kind == WorkKind::Writing {
                out.gold += 400;
                out.production += 200;
            }
        }
        out.faith += f
            * m
            * if kind == WorkKind::Relic {
                reliquaries(rules, game, city)
            } else {
                1
            };
    }
    out
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct TourismSources {
    pub secular: i64,
    pub religious: i64,
}
fn era_number(era: Era) -> i32 {
    match era {
        Era::Ancient => 0,
        Era::Classical => 1,
        Era::Medieval => 2,
        Era::Renaissance => 3,
        Era::Industrial => 4,
        Era::Modern => 5,
        Era::Atomic => 6,
        Era::Information => 7,
        Era::Future => 8,
    }
}
pub fn tourism_sources(rules: &Ruleset, game: &Game, actor: PlayerId) -> TourismSources {
    let mut sources = tourism_sources_in(rules, game, actor, TourismScope::Empire);
    if let Some(partner) = crate::diplomacy::cultural_alliance_partner(game, actor) {
        // Start from the ally's own sources so neither partner re-shares Tourism.
        let ally = tourism_sources_in(rules, game, partner, TourismScope::Empire);
        let secular = ally.secular + adjacency_tourism(rules, game, partner);
        let divisor = i64::from(crate::diplomacy::TOURISM_SHARE_DIVISOR);
        sources.secular += secular.max(0) / divisor;
        sources.religious += ally.religious.max(0) / divisor;
    }
    sources
}
pub fn tourism_sources_in_city(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
) -> TourismSources {
    tourism_sources_in(rules, game, actor, TourismScope::City(city))
}

#[derive(Clone, Copy)]
enum TourismScope {
    Empire,
    City(CityId),
}

#[derive(Clone, Copy, Default)]
struct CityTourismBonuses {
    religious: i64,
    relics: i64,
    national_parks: i64,
    improvements: i64,
    seaside_resorts: i64,
}

fn tourism_sources_in(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    scope: TourismScope,
) -> TourismSources {
    let Some(p) = game.players.get(actor) else {
        return TourismSources::default();
    };
    if matches!(scope, TourismScope::City(city) if !owned(game, actor, city)) {
        return TourismSources::default();
    }
    let mut out = TourismSources::default();
    let (mut art_tourism, mut music_tourism) = (0, 0);
    for (source, percent) in
        policy_tourism_percents(rules, game, actor, TourismPolicyScope::SourceOutput)
    {
        match source {
            TourismSource::ArtAndArtifacts => art_tourism += i64::from(percent),
            TourismSource::Music => music_tourism += i64::from(percent),
            _ => {}
        }
    }
    let included = |city: CityId| !matches!(scope, TourismScope::City(id) if id != city);
    let mut city_bonuses = BTreeMap::<CityId, CityTourismBonuses>::new();
    let mut empire_seaside_percent = 100;
    for (city, source, percent) in wonder_tourism_effects(rules, game, actor) {
        let percent = i64::from(percent);
        match (city, source) {
            (Some(city), TourismSource::Religious) => {
                city_bonuses.entry(city).or_default().religious += percent;
            }
            (Some(city), TourismSource::Relics) => {
                city_bonuses.entry(city).or_default().relics += percent;
            }
            (Some(city), TourismSource::NationalParks) => {
                city_bonuses.entry(city).or_default().national_parks += percent;
            }
            (Some(city), TourismSource::Improvements) => {
                city_bonuses.entry(city).or_default().improvements += percent;
            }
            (Some(city), TourismSource::SeasideResorts) => {
                city_bonuses.entry(city).or_default().seaside_resorts += percent;
            }
            (None, TourismSource::SeasideResorts) => empire_seaside_percent += percent,
            _ => {}
        }
    }
    for WorkYieldFacts {
        slot,
        kind,
        theming,
        yields: (_, base, _),
        ..
    } in work_yield_facts(game, |city| included(city) && owned(game, actor, city))
    {
        let base = i64::from(base);
        let mut percent = 100
            + i64::from(crate::diplomacy::great_work_tourism_percent(
                game, slot.city, kind,
            ));
        match kind {
            WorkKind::Art(_) | WorkKind::Artifact => percent += art_tourism,
            WorkKind::Music => percent += music_tourism,
            WorkKind::Writing if p.technologies.contains("printing") => percent += 100,
            _ => {}
        }
        if kind == WorkKind::Artifact {
            percent += i64::from(empire_bonus(game, actor, EmpireBonusKind::ArtifactTourism));
        }
        if kind == WorkKind::Relic {
            // Reliquaries and local Religious Tourism bonuses both modify the base.
            percent += i64::from(reliquaries(rules, game, slot.city) - 1) * 100;
            if let Some(bonuses) = city_bonuses.get(&slot.city) {
                percent += bonuses.religious + bonuses.relics;
            }
        }
        let local = base * i64::from(theming) * percent / 100;
        let n = match work_tourism_effect(game, kind) {
            Some(WorkTourismEffect::BasePercent(bonus)) => local + base * i64::from(bonus) / 100,
            Some(WorkTourismEffect::OutputPercent(bonus)) => {
                local.saturating_mul(100 + i64::from(bonus)) / 100
            }
            Some(WorkTourismEffect::Prohibited) => continue,
            None => local,
        };
        if kind == WorkKind::Relic {
            out.religious += n;
        } else {
            out.secular += n;
        }
    }
    for (key, &city) in &game.world.wonders {
        if included(city) && owned(game, actor, city) {
            let mut percent = 100;
            percent += crate::environment::governed_wonder_tourism_percent(game, city) - 100;
            // Grand Tour doubles wonder tourism, independently from production bonuses.
            if matches!(p.civilization.as_str(), "france" | "civilization_france") {
                percent += 100;
            }
            let unlock_era = rules.wonder_unlock_era(key).unwrap_or(Era::Ancient);
            out.secular +=
                i64::from((2 + (era_number(p.era) - era_number(unlock_era)).max(0)) * percent);
        }
    }
    let park_percent = i64::from(crate::environment::park_tourism_percent(game, actor));
    for park in &game.systems.culture.parks {
        if included(park.city) && owned(game, actor, park.city) {
            let n = park
                .plots
                .iter()
                .map(|p| i64::from(crate::geography::appeal_value(game, *p).max(0)) * 100)
                .sum::<i64>();
            let local = city_bonuses.get(&park.city).map_or(0, |b| b.national_parks);
            out.secular += n * (park_percent + local) / 100;
        }
    }
    // Public ability wording scopes Flight Tourism to cities near the current
    // capital. Use current ownership, not founder identity, and count all known
    // operational districts (including City Centers), before global modifiers.
    let bakuhan_capital = (p.technologies.contains("flight")
        && crate::civilization::traits::has(rules, p, crate::civilization::traits::Trait::Bakuhan))
    .then(|| p.capital.and_then(|id| game.cities.get(id)))
    .flatten()
    .filter(|capital| capital.owner == actor)
    .map(|capital| capital.plot);
    for (_, d) in game
        .districts
        .iter()
        .filter(|(_, d)| !d.pillaged && included(d.city) && owned(game, actor, d.city))
    {
        if crate::production::district_operational(d)
            && rules.districts.contains_key(&d.kind)
            && bakuhan_capital.is_some_and(|capital| {
                game.cities.get(d.city).is_some_and(|city| {
                    game.board
                        .distance(capital, city.plot)
                        .is_some_and(|distance| distance <= 6)
                })
            })
        {
            out.secular += 100;
        }
        out.secular += i64::from(match d.kind.as_str() {
            "campus" => empire_bonus(game, actor, EmpireBonusKind::CampusTourism),
            "industrial_zone" => empire_bonus(game, actor, EmpireBonusKind::IndustrialTourism),
            _ => 0,
        });
        // Convert current Culture adjacency, excluding building and city Culture.
        // Ordinary global and per-rival Tourism modifiers apply downstream once.
        if p.technologies.contains("flight")
            && crate::production::district_operational(d)
            && rules
                .districts
                .get(&d.kind)
                .is_some_and(|def| def.flight_culture_adjacency_tourism)
        {
            out.secular += i64::from(
                crate::query::district_adjacency(rules, game, d.plot, &d.kind)
                    .culture
                    .max(0),
            );
        }
    }
    for (_, r) in game.world.religions.iter() {
        if let Some(city) = r
            .holy_city
            .filter(|&c| included(c) && owned(game, actor, c))
        {
            let local = city_bonuses.get(&city).map_or(0, |b| b.religious);
            out.religious += 800 * (100 + local) / 100;
        }
    }
    if p.civics.contains("conservation") {
        for &c in p
            .cities
            .iter()
            .filter(|&&c| included(c) && owned(game, actor, c))
        {
            for (wall, n) in [
                ("ancient_walls", 100),
                ("medieval_walls", 200),
                ("renaissance_walls", 300),
            ] {
                if building(game, c, wall) {
                    out.secular += n;
                }
            }
        }
    }
    out.secular += improvement_tourism(
        rules,
        game,
        actor,
        p,
        scope,
        &city_bonuses,
        empire_seaside_percent,
    );
    for &city in p.cities.iter().filter(|&&city| included(city)) {
        if owned(game, actor, city) {
            out.secular += i64::from(crate::ordinary_content::building_tourism(rules, game, city));
            out.secular += i64::from(crate::environment::renewable_power_tourism(
                rules, game, city,
            )) * 100;
            out.secular += i64::from(crate::congress::competition_tourism(rules, game, city));
        }
    }
    let global = global_tourism_percent(rules, game, actor);
    out.secular = out.secular * i64::from(global.max(0)) / 100;
    out.religious = out.religious * i64::from(global.max(0)) / 100;
    out
}

fn improvement_tourism(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
    scope: TourismScope,
    city_bonuses: &BTreeMap<CityId, CityTourismBonuses>,
    empire_seaside_percent: i64,
) -> i64 {
    let scoped_city = match scope {
        TourismScope::Empire => None,
        TourismScope::City(city) => Some(city),
    };
    let has_flight = player.technologies.contains("flight");
    // Attribute each plot to its first eligible city if territories overlap.
    let mut counted = BTreeSet::new();
    let mut total = 0;
    for &city in &player.cities {
        let Some(c) = game.cities.get(city).filter(|c| c.owner == actor) else {
            continue;
        };
        let included = scoped_city.is_none_or(|id| id == city);
        let bonuses = city_bonuses.get(&city).copied().unwrap_or_default();
        let seaside_percent = empire_seaside_percent + bonuses.seaside_resorts;
        let improvement_percent = 100 + bonuses.improvements;
        for &plot in &c.territory {
            let Some(tile) = game.board.get(plot).filter(|t| t.owner == Some(actor)) else {
                continue;
            };
            let Some(improvement) = tile.improvement.as_ref().filter(|i| !i.pillaged) else {
                continue;
            };
            // The affiliated city's three-tile radius applies even when no
            // citizen can work the improvement, as with a Ski Resort.
            if game.board.distance(c.plot, plot).is_none_or(|d| d > 3)
                || crate::air::fallout_at(game, plot)
                || crate::environment::flood_at(game, plot)
                || !counted.insert(plot)
                || !included
            {
                continue;
            }
            let direct = if improvement.kind == "seaside_resort" {
                i64::from(crate::geography::appeal_value(game, plot).max(0)) * seaside_percent
            } else {
                i64::from(crate::civilization::traits::plot_tourism(game, plot))
            };
            let definition = rules.improvements.get(&improvement.kind);
            let base = definition.map_or(0, |d| d.tourism);
            let flight = definition
                .and_then(|d| d.flight_tourism_source)
                .filter(|_| has_flight)
                .map_or(0, |source| {
                    flight_improvement_tourism(rules, game, city, plot, tile, source)
                });
            let adjacency = crate::query::improvement_adjacency::effects(rules, game, plot).1;
            let tourism = direct + i64::from(base) + i64::from(flight) + i64::from(adjacency);
            total += tourism * improvement_percent / 100;
        }
        if scoped_city == Some(city) {
            break;
        }
    }
    total
}

/// Pure Flight conversion from the same tile composition used by citizen yields.
/// Does not require a working citizen or continuing access to the construction unlock.
fn flight_improvement_tourism(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
    tile: &Plot,
    source: FlightTourismSource,
) -> i32 {
    if crate::geography::natural_wonder_at(game, plot).is_some()
        || tile.city.is_some()
        || tile.district.is_some()
        || tile.wonder.is_some()
        || crate::production::wonder_site_reserved(game, plot)
    {
        return 0;
    }
    let yields = crate::query::flight_plot_yields(rules, game, city, plot);
    match source {
        FlightTourismSource::Culture => yields.culture,
        FlightTourismSource::Faith => yields.faith,
    }
    .max(0)
}

/// Apply empire bonuses together, once per source, before rival modifiers.
fn global_tourism_percent(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    let Some(p) = game.players.get(actor) else {
        return 100;
    };
    (100 + crate::government::tourism_percent(rules, game, actor)
        + if p.technologies.contains("computers") {
            25
        } else {
            0
        }
        + if p.civics.contains("environmentalism") {
            25
        } else {
            0
        })
    .max(0)
}

/// Kenzo Tange's city district tourism uses the authoritative adjacency query.
pub(super) fn adjacency_tourism(rules: &Ruleset, game: &Game, actor: PlayerId) -> i64 {
    let mut total = 0i64;
    for (_, d) in game
        .districts
        .iter()
        .filter(|(_, d)| !d.pillaged && owned(game, actor, d.city))
    {
        let multiplier = city_bonus(game, d.city, CityBonusKind::AdjacencyTourism);
        if multiplier == 0 {
            continue;
        }
        let yields = crate::query::district_adjacency(rules, game, d.plot, &d.kind);
        let mut n = i64::from(
            yields.food
                + yields.production
                + yields.science
                + yields.culture
                + yields.faith
                + yields.gold / 2,
        ) * i64::from(multiplier);
        n = n * i64::from(global_tourism_percent(rules, game, actor)) / 100;
        total += n;
    }
    total
}
pub fn tourism_with_rules(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    (i64::from(tourism(rules, game, actor)) + adjacency_tourism(rules, game, actor))
        .clamp(0, i64::from(i32::MAX)) as i32
}
pub fn tourism_to_with_rules(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
) -> i64 {
    tourism_pressure(rules, game, actor, target, || {
        (
            tourism_sources(rules, game, actor),
            adjacency_tourism(rules, game, actor),
        )
    })
}
pub fn tourism(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    let s = tourism_sources(rules, game, actor);
    (s.secular + s.religious).clamp(0, i64::from(i32::MAX)) as i32
}
/// Recurring Tourism's rival-specific trade modifier.
fn trade_tourism_percent(rules: &Ruleset, game: &Game, actor: PlayerId, target: PlayerId) -> i64 {
    let Some(player) = game.players.get(actor) else {
        return 0;
    };
    let has_route_to = |owner, partner| {
        game.trade_routes.iter().any(|(_, route)| {
            route.owner == owner
                && game
                    .cities
                    .get(route.destination)
                    .is_some_and(|city| city.owner == partner)
                && route.is_operating(game)
        })
    };
    let outgoing = has_route_to(actor, target);
    let trade_partner = outgoing || has_route_to(target, actor);
    if !trade_partner {
        return 0;
    }

    use crate::civilization::traits::{Trait, has};
    let base = if has(rules, player, Trait::Bakuhan) {
        0
    } else {
        25
    };
    // The ordinary bonus uses either direction. Approximate Online Communities
    // and the Great Merchant increases using their published outbound wording.
    if !outgoing {
        return base;
    }
    base + i64::from(empire_bonus(game, actor, EmpireBonusKind::TradeTourism))
        + policy_tourism_percents(rules, game, actor, TourismPolicyScope::OutboundTradeRoute)
            .map(|(_, percent)| i64::from(percent))
            .sum::<i64>()
}
fn advanced_government(k: &str) -> bool {
    matches!(
        k,
        "democracy"
            | "fascism"
            | "communism"
            | "digital_democracy"
            | "synthetic_technocracy"
            | "corporate_libertarianism"
    )
}
pub fn government_tourism_percent(a: &str, b: &str) -> i32 {
    if a == b {
        0
    } else {
        match (advanced_government(a), advanced_government(b)) {
            (true, true) => -40,
            (true, false) | (false, true) => -20,
            _ => 0,
        }
    }
}
fn majority_religion(game: &Game, actor: PlayerId) -> Option<ReligionId> {
    crate::religion::empire_majority(game, actor)
}

pub fn tourism_to(rules: &Ruleset, game: &Game, actor: PlayerId, target: PlayerId) -> i64 {
    tourism_pressure(rules, game, actor, target, || {
        (tourism_sources(rules, game, actor), 0)
    })
}

pub(super) fn tourism_pressure(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
    sources: impl FnOnce() -> (TourismSources, i64),
) -> i64 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    let Some(q) = game.players.get(target) else {
        return 0;
    };
    if actor == target || q.kind != PlayerKind::Major {
        return 0;
    }
    let (mut sources, adjacency) = sources();
    if q.era >= Era::Modern {
        for &city in &p.cities {
            if building(game, city, "film_studio") {
                let bonus = tourism_sources_in_city(rules, game, actor, city);
                sources.secular += bonus.secular;
                sources.religious += bonus.religious;
            }
        }
    }
    if p.religion.is_some() && p.religion != majority_religion(game, target) {
        sources.religious /= 2;
    }
    // Custom rulesets may still define the key formerly recognized by Tourism.
    let has_enlightenment = q.civics.contains("enlightenment")
        || (q.civics.contains("the_enlightenment")
            && rules.civics.contains_key("the_enlightenment"));
    if has_enlightenment && !no_religious_tourism_penalty(rules, game, actor) {
        sources.religious /= 2;
    }
    let mut percent = 100 + i64::from(government_tourism_percent(&p.government, &q.government));
    // Permission is directional: the destination must open its borders to the source.
    if crate::diplomacy::has_open_borders(rules, game, target, actor) {
        percent += 25;
    }
    percent += trade_tourism_percent(rules, game, actor, target);
    // Space Tourism is a receiving-side adjustment to recurring rival pressure.
    if !q.policies.is_empty() {
        percent +=
            policy_tourism_percents(rules, game, target, TourismPolicyScope::IncomingFromRival)
                .map(|(_, percent)| i64::from(percent))
                .sum::<i64>();
    }
    let percent = percent.max(0);
    ((sources.secular + sources.religious) * percent / 100).max(0) + adjacency * percent / 100
}
pub fn record_culture(game: &mut Game, actor: PlayerId, amount: i32) {
    let n = game
        .systems
        .culture
        .lifetime_culture
        .entry(actor)
        .or_default();
    *n = n.saturating_add(i64::from(amount.max(0)));
}
pub fn tourist_threshold(game: &Game) -> i64 {
    let major_count = game.systems.culture.initial_major_count.unwrap_or_else(|| {
        game.players
            .iter()
            .filter(|(_, p)| p.kind == PlayerKind::Major)
            .count() as u32
    });
    (20000 * i64::from(crate::environment::speed_percent(game)) / 100)
        .saturating_mul(i64::from(major_count.max(1)))
}
pub fn accrue_tourism(game: &mut Game, actor: PlayerId, target: PlayerId, amount: i64) {
    if game.systems.culture.initial_major_count.is_none() {
        game.systems.culture.initial_major_count = Some(
            game.players
                .iter()
                .filter(|(_, p)| p.kind == PlayerKind::Major)
                .count()
                .max(1) as u32,
        );
    }
    let n = game
        .systems
        .culture
        .tourism_by_target
        .entry(actor)
        .or_default()
        .entry(target)
        .or_default();
    *n = n.saturating_add(amount.max(0));
}
pub(super) fn living_major(game: &Game, player: PlayerId) -> bool {
    game.players
        .get(player)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
}

fn gross_domestic_tourists(game: &Game, origin: PlayerId) -> i64 {
    let culture = game
        .systems
        .culture
        .lifetime_culture
        .get(&origin)
        .copied()
        .unwrap_or_default();
    let threshold = 10000 * i64::from(crate::environment::speed_percent(game)) / 100;
    culture.max(0) / threshold
}

fn whole_visits(pressure: i64, threshold: i64) -> i64 {
    pressure.max(0) / threshold
}

fn tourist_count(count: i64) -> u32 {
    count.clamp(0, i64::from(u32::MAX)) as u32
}

/// Remaining domestic tourists after rival visits. Lifetime Culture and tourism
/// pressure remain the authoritative counters.
pub fn domestic_tourists(game: &Game, origin: PlayerId) -> u32 {
    if !living_major(game, origin) {
        return 0;
    }
    let gross = gross_domestic_tourists(game, origin);
    if gross == 0 {
        return 0;
    }
    let threshold = tourist_threshold(game);
    let drawn = game
        .systems
        .culture
        .tourism_by_target
        .iter()
        .filter(|(actor, _)| **actor != origin && living_major(game, **actor))
        .filter_map(|(_, pressures)| pressures.get(&origin))
        .map(|&pressure| whole_visits(pressure, threshold))
        .fold(0i64, i64::saturating_add);
    tourist_count(gross - drawn)
}

pub fn visiting_tourists(game: &Game, actor: PlayerId) -> u32 {
    if !living_major(game, actor) {
        return 0;
    }
    let Some(pressures) = game.systems.culture.tourism_by_target.get(&actor) else {
        return 0;
    };
    let threshold = tourist_threshold(game);
    let visiting = pressures
        .iter()
        .filter(|(origin, _)| **origin != actor && living_major(game, **origin))
        .map(|(_, &pressure)| whole_visits(pressure, threshold))
        .fold(0i64, i64::saturating_add);
    tourist_count(visiting)
}

#[derive(Default)]
pub(super) struct TouristCounts {
    domestic: i64,
    visiting: i64,
}

impl TouristCounts {
    pub(super) fn domestic(&self) -> u32 {
        tourist_count(self.domestic)
    }

    pub(super) fn visiting(&self) -> u32 {
        tourist_count(self.visiting)
    }
}

/// Count each flow once when several players' totals are needed together.
pub(super) fn tourist_counts(game: &Game) -> BTreeMap<PlayerId, TouristCounts> {
    let mut counts: BTreeMap<_, _> = game
        .players
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .map(|(id, _)| {
            (
                id,
                TouristCounts {
                    domestic: gross_domestic_tourists(game, id),
                    visiting: 0,
                },
            )
        })
        .collect();
    let threshold = tourist_threshold(game);
    for (&actor, pressures) in &game.systems.culture.tourism_by_target {
        if !counts.contains_key(&actor) {
            continue;
        }
        let mut visiting = 0i64;
        for (&origin, &pressure) in pressures {
            if origin != actor
                && let Some(origin_counts) = counts.get_mut(&origin)
            {
                let visits = whole_visits(pressure, threshold);
                origin_counts.domestic = (origin_counts.domestic - visits).max(0);
                visiting = visiting.saturating_add(visits);
            }
        }
        counts.get_mut(&actor).unwrap().visiting = visiting;
    }
    counts
}

pub fn has_culture_victory(game: &Game, actor: PlayerId) -> bool {
    let visiting = visiting_tourists(game, actor);
    if visiting == 0 {
        return false;
    }
    let mut rivals = game
        .players
        .iter()
        .filter(|(id, p)| *id != actor && p.alive && p.kind == PlayerKind::Major)
        .peekable();
    rivals.peek().is_some() && rivals.all(|(id, _)| visiting > domestic_tourists(game, id))
}
fn relic_destination(
    game: &Game,
    owner: PlayerId,
    city: Option<CityId>,
) -> Option<(&'static str, Slot)> {
    const RELICS: [&str; 24] = [
        "Ark of the Covenant",
        "Beard of the Evangelist",
        "Blood of the Martyr",
        "Bones of the Magi",
        "Book of Thoth",
        "Casket of the Evangelist",
        "Chains of the Apostle",
        "Cincture of the Theotokos",
        "Eight-Hand Mirror",
        "Footprint of the Apostle",
        "Grass-cutting Sword",
        "Grapevine Cross",
        "Gundestrup Cauldron",
        "Holy Grail",
        "Holy Lance",
        "Philosopher's Stone",
        "Robes of the Guru",
        "Saint Aubert's Skull",
        "Sandals of the Prophet",
        "Shroud of Turin",
        "Silk Texts",
        "Splinter of the True Cross",
        "Stone of Scone",
        "Tooth of the Prophet",
    ];
    let p = game.players.get(owner)?;
    let &name = RELICS.iter().find(|&&name| {
        !game
            .systems
            .culture
            .works
            .iter()
            .any(|w| w.kind == WorkKind::Relic && w.name == name)
    })?;
    let mut cities = p.cities.clone();
    cities.sort_by_key(|&c| (Some(c) != city, c));
    let location = cities
        .into_iter()
        .flat_map(|c| slots(game, c))
        .find(|s| accepts(s, WorkKind::Relic) && free(game, s))?;
    Some((name, location))
}

pub fn can_create_relic(game: &Game, owner: PlayerId, city: Option<CityId>) -> bool {
    relic_destination(game, owner, city).is_some()
}

/// Creation consumes no RNG and creates no work when storage is full.
pub fn create_relic(game: &mut Game, owner: PlayerId, city: Option<CityId>) -> bool {
    let Some((name, location)) = relic_destination(game, owner, city) else {
        return false;
    };
    let era = game.players.get(owner).unwrap().era;
    game.systems.culture.works.push(Work {
        name: name.into(),
        creator: "religious_relic".into(),
        kind: WorkKind::Relic,
        era,
        origin: owner,
        location: location.into(),
    });
    true
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CultureObservation {
    pub works: Vec<(u32, Work)>,
    pub slots: Vec<Slot>,
    pub race: Vec<(PlayerId, u32, u32)>,
    pub tourism: i32,
    pub lifetime_pressure: BTreeMap<PlayerId, i64>,
    /// Own state and public prices needed to derive choices without reading Game.
    #[serde(default)]
    pub actions: Option<CultureActionFacts>,
}
pub fn observation(rules: &Ruleset, game: &Game, actor: PlayerId) -> CultureObservation {
    observation_with_tourism(game, actor, tourism(rules, game, actor))
}

fn observation_with_tourism(game: &Game, actor: PlayerId, tourism: i32) -> CultureObservation {
    let met = game.players.get(actor).map(|p| &p.met);
    let tourists = tourist_counts(game);
    let no_tourists = TouristCounts::default();
    CultureObservation {
        actions: None,
        works: game
            .systems
            .culture
            .works
            .iter()
            .enumerate()
            .filter(|(i, w)| {
                !game.systems.culture.destroyed_works.contains(&(*i as u32))
                    && w.location.owner(game) == Some(actor)
            })
            .map(|(i, w)| (i as u32, w.clone()))
            .collect(),
        slots: game
            .cities
            .iter()
            .filter(|(_, c)| c.owner == actor)
            .flat_map(|(id, _)| slots(game, id))
            .collect(),
        race: game
            .players
            .iter()
            .filter(|(id, p)| {
                p.kind == PlayerKind::Major && (*id == actor || met.is_some_and(|m| m.contains(id)))
            })
            .map(|(id, _)| {
                let counts = tourists.get(&id).unwrap_or(&no_tourists);
                (id, counts.domestic(), counts.visiting())
            })
            .collect(),
        tourism,
        lifetime_pressure: game
            .systems
            .culture
            .tourism_by_target
            .get(&actor)
            .cloned()
            .unwrap_or_default(),
    }
}

/// National Park Amenities in hundredths.
pub fn park_amenities(game: &Game, city: CityId) -> i32 {
    park_amenity_points(game, city) * 100
}

/// Whole Amenities from the parks and their host cities' current owners.
pub(crate) fn park_amenity_points(game: &Game, city: CityId) -> i32 {
    let Some(recipient) = game.cities.get(city) else {
        return 0;
    };
    game.systems
        .culture
        .parks
        .iter()
        .filter_map(|park| game.cities.get(park.city).map(|host| (park, host)))
        .filter(|(_, host)| host.owner == recipient.owner)
        .map(|(park, host)| {
            if park.city == city {
                return 2;
            }
            // Approximate proximity by City Center distance, breaking ties by CityId.
            let rank = |id, plot| (game.board.distance(host.plot, plot).unwrap_or(u32::MAX), id);
            let recipient_rank = rank(city, recipient.plot);
            let closer = game
                .cities
                .iter()
                .filter(|(id, other)| {
                    *id != park.city
                        && other.owner == host.owner
                        && rank(*id, other.plot) < recipient_rank
                })
                .take(4)
                .count();
            i32::from(closer < 4)
        })
        .sum()
}

/// Simulator policy: losing any park tile outside its parent city's current
/// ownership dissolves the entire park. A whole-city transfer preserves it because
/// the city's owner changes before its territory. No reward or reservation ledger
/// survives removal from the authoritative park list.
pub(crate) fn on_plot_owner_changed(game: &mut Game, plot: PlotId) {
    let owner = game.board.get(plot).and_then(|tile| tile.owner);
    game.systems.culture.parks.retain(|park| {
        !park.plots.contains(&plot)
            || game
                .cities
                .get(park.city)
                .is_some_and(|city| Some(city.owner) == owner)
    });
}

pub fn on_city_removed(game: &mut Game, city: CityId) {
    for (i, w) in game.systems.culture.works.iter().enumerate() {
        if w.location.city() == Some(city) {
            game.systems.culture.destroyed_works.insert(i as u32);
        }
    }
    game.systems.culture.parks.retain(|p| p.city != city);
    game.systems
        .culture
        .archaeologist_museum
        .retain(|_, c| *c != city);
}

pub fn observation_with_rules(rules: &Ruleset, game: &Game, actor: PlayerId) -> CultureObservation {
    let mut result = observation_with_tourism(game, actor, tourism_with_rules(rules, game, actor));
    result.actions = Some(action_facts(rules, game, actor));
    result
}

/// Approximate district destruction: keep stable Work identities and mark only
/// works in removed building slots lost, using the existing culture tombstones.
pub(crate) fn on_district_removed(game: &mut Game, district: &crate::model::District) {
    for (index, work) in game.systems.culture.works.iter().enumerate() {
        if work.location.city() == Some(district.city)
            && work.location.building().is_some_and(|key| district.buildings.is_installed(key))
        {
            game.systems.culture.destroyed_works.insert(index as u32);
        }
    }
}
