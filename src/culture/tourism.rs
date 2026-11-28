//! Tourism uses hundredths, with independent lifetime pressure and Q8 carry per opponent.
use super::*;
use crate::congress::{WorkTourismEffect, work_tourism_effect};
use crate::content::STOCK_RULESET_ID;
use crate::hex::Board;
use crate::model::DistrictKind;
use crate::modifier::{TourismPolicyScope, policy_tourism_percents};
use crate::ordinary_content::{
    TourismSource, no_religious_tourism_penalty, wonder_tourism_effects,
};
use std::{borrow::Cow, cell::OnceCell};

pub fn themed(game: &Game, city: CityId, building: &str) -> bool {
    if !work_building_present(game, city, building) {
        return false;
    }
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
    present: bool,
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
                present: work_building_present(game, slot.city, key),
                ..Default::default()
            });
        if !collection.present {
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
#[derive(Default)]
struct TourismOutput {
    secular: i64,
    secular_by_city: Option<BTreeMap<CityId, i64>>,
    religious_by_city: BTreeMap<CityId, i64>,
}

impl TourismOutput {
    fn add_secular(&mut self, city: CityId, amount: i64) {
        self.secular += amount;
        if let Some(by_city) = &mut self.secular_by_city {
            *by_city.entry(city).or_default() += amount;
        }
    }

    fn totals(&self) -> TourismSources {
        TourismSources {
            secular: self.secular,
            religious: self.religious_by_city.values().sum(),
        }
    }
}

fn empire_tourism_sources(rules: &Ruleset, game: &Game, actor: PlayerId) -> TourismOutput {
    let mut sources = tourism_sources_in(rules, game, actor, TourismScope::Empire);
    if let Some(partner) = crate::diplomacy::cultural_alliance_partner(game, actor) {
        // Start from the ally's own sources so neither partner re-shares Tourism.
        let ally = tourism_sources_in(rules, game, partner, TourismScope::Empire);
        let secular = ally.secular + adjacency_tourism(rules, game, partner);
        let divisor = i64::from(crate::diplomacy::TOURISM_SHARE_DIVISOR);
        sources.secular += secular.max(0) / divisor;
        for (city, religious) in ally.religious_by_city {
            *sources.religious_by_city.entry(city).or_default() += religious.max(0) / divisor;
        }
    }
    sources
}

pub fn tourism_sources(rules: &Ruleset, game: &Game, actor: PlayerId) -> TourismSources {
    empire_tourism_sources(rules, game, actor).totals()
}

pub fn tourism_sources_in_city(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
) -> TourismSources {
    tourism_sources_in(rules, game, actor, TourismScope::City(city)).totals()
}

#[derive(Clone, Copy)]
enum TourismScope {
    Empire,
    EmpireByCity { include_adjacency: bool },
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
) -> TourismOutput {
    let Some(p) = game.players.get(actor) else {
        return TourismOutput::default();
    };
    if matches!(scope, TourismScope::City(city) if !owned(game, actor, city)) {
        return TourismOutput::default();
    }
    let mut out = TourismOutput {
        secular_by_city: matches!(scope, TourismScope::EmpireByCity { .. }).then(BTreeMap::new),
        ..TourismOutput::default()
    };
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
            *out.religious_by_city.entry(slot.city).or_default() += n;
        } else {
            out.add_secular(slot.city, n);
        }
    }
    for (key, &city) in game.world.operational_wonders() {
        if included(city) && owned(game, actor, city) {
            let mut percent = 100;
            percent += crate::environment::governed_wonder_tourism_percent(game, city) - 100;
            // Grand Tour doubles wonder tourism, independently from production bonuses.
            if matches!(p.civilization.as_str(), "france" | "civilization_france") {
                percent += 100;
            }
            let unlock_era = rules.wonder_unlock_era(key).unwrap_or(Era::Ancient);
            let amount = (2 + (era_number(p.era) - era_number(unlock_era)).max(0)) * percent;
            out.add_secular(city, i64::from(amount));
        }
    }
    let stock = rules.id == STOCK_RULESET_ID;
    let mut stock_park_tourism = BTreeMap::<CityId, i64>::new();
    for park in &game.systems.culture.parks {
        if let Some(reference) = park_reference(&game.board, park)
            && let Some(city) = park_host(game, reference, actor)
            && included(city)
        {
            if stock {
                let appeal = park
                    .plots
                    .into_iter()
                    .map(|plot| park_appeal(game, plot))
                    .sum::<i64>();
                let percent = if appeal > 0 {
                    let designator = game
                        .systems
                        .culture
                        .park_designators
                        .get(&reference)
                        .copied()
                        .or_else(|| game.cities.get(park.city).map(|city| city.owner))
                        .unwrap_or(actor);
                    i64::from(crate::environment::park_tourism_percent(game, designator))
                } else {
                    100
                };
                *stock_park_tourism.entry(city).or_default() += appeal * percent;
            } else {
                let appeal = park
                    .plots
                    .into_iter()
                    .map(|plot| i64::from(crate::geography::appeal_value(game, plot).max(0)))
                    .sum::<i64>();
                let percent = i64::from(crate::environment::park_tourism_percent(game, actor));
                let local = city_bonuses.get(&city).map_or(0, |b| b.national_parks);
                out.add_secular(city, appeal * (percent + local));
            }
        }
    }
    for (city, base) in stock_park_tourism {
        let local = city_bonuses.get(&city).map_or(0, |b| b.national_parks);
        out.add_secular(city, base * (100 + local) / 100);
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
            && rules.districts.contains_key(d.kind)
            && bakuhan_capital.is_some_and(|capital| {
                game.cities.get(d.city).is_some_and(|city| {
                    game.board
                        .distance(capital, city.plot)
                        .is_some_and(|distance| distance <= 6)
                })
            })
        {
            out.add_secular(d.city, 100);
        }
        let district_bonus = match d.kind {
            DistrictKind::Campus => empire_bonus(game, actor, EmpireBonusKind::CampusTourism),
            DistrictKind::IndustrialZone => {
                empire_bonus(game, actor, EmpireBonusKind::IndustrialTourism)
            }
            _ => 0,
        };
        out.add_secular(d.city, i64::from(district_bonus));
        // Convert current Culture adjacency, excluding building and city Culture.
        // Ordinary global and per-rival Tourism modifiers apply downstream once.
        if p.technologies.contains("flight")
            && crate::production::district_operational(d)
            && rules
                .districts
                .get(d.kind)
                .is_some_and(|def| def.flight_culture_adjacency_tourism)
        {
            let culture = crate::query::district_adjacency(rules, game, d.plot, d.kind).culture;
            out.add_secular(d.city, i64::from(culture.max(0)));
        }
    }
    for (_, r) in game.world.religions.iter() {
        if let Some(city) = r
            .holy_city
            .filter(|&c| included(c) && owned(game, actor, c))
        {
            let local = city_bonuses.get(&city).map_or(0, |b| b.religious);
            *out.religious_by_city.entry(city).or_default() += 800 * (100 + local) / 100;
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
                if building_operational(game, c, wall) {
                    out.add_secular(c, n);
                }
            }
        }
    }
    improvement_tourism(
        rules,
        game,
        actor,
        p,
        scope,
        &city_bonuses,
        empire_seaside_percent,
        &mut out,
    );
    for &city in p.cities.iter().filter(|&&city| included(city)) {
        if owned(game, actor, city) {
            let buildings = crate::ordinary_content::building_tourism(rules, game, city);
            let renewable = crate::environment::renewable_power_tourism(rules, game, city);
            let competition = crate::congress::competition_tourism(rules, game, city);
            out.add_secular(
                city,
                i64::from(buildings) + i64::from(renewable) * 100 + i64::from(competition),
            );
        }
    }
    if matches!(
        scope,
        TourismScope::EmpireByCity {
            include_adjacency: true
        }
    ) {
        city_adjacency_tourism(rules, game, actor, |city, amount| {
            out.add_secular(city, amount)
        });
    }
    let global = global_tourism_percent(rules, game, actor);
    out.secular = out.secular * i64::from(global.max(0)) / 100;
    if let Some(by_city) = &mut out.secular_by_city {
        for secular in by_city.values_mut() {
            *secular = *secular * i64::from(global) / 100;
        }
    }
    for religious in out.religious_by_city.values_mut() {
        *religious = *religious * i64::from(global) / 100;
    }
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
    output: &mut TourismOutput,
) {
    let scoped_city = match scope {
        TourismScope::Empire | TourismScope::EmpireByCity { .. } => None,
        TourismScope::City(city) => Some(city),
    };
    let has_flight = player.technologies.contains("flight");
    // Attribute each plot to its first eligible city if territories overlap.
    let mut counted = BTreeSet::new();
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
            let definition = rules.improvements.get(improvement.kind.as_str());
            let base = definition.map_or(0, |d| d.tourism);
            let flight = definition
                .and_then(|d| d.flight_tourism_source)
                .filter(|_| has_flight)
                .map_or(0, |source| {
                    flight_improvement_tourism(rules, game, city, plot, tile, source)
                });
            let adjacency = crate::query::improvement_adjacency::effects(rules, game, plot).1;
            let tourism = direct + i64::from(base) + i64::from(flight) + i64::from(adjacency);
            output.add_secular(city, tourism * improvement_percent / 100);
        }
        if scoped_city == Some(city) {
            break;
        }
    }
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
    let mut total = 0;
    let global = i64::from(global_tourism_percent(rules, game, actor));
    city_adjacency_tourism(rules, game, actor, |_, amount| {
        total += amount * global / 100
    });
    total
}

fn city_adjacency_tourism(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    mut add: impl FnMut(CityId, i64),
) {
    for (_, d) in game
        .districts
        .iter()
        .filter(|(_, d)| !d.pillaged && owned(game, actor, d.city))
    {
        let multiplier = city_bonus(game, d.city, CityBonusKind::AdjacencyTourism);
        if multiplier == 0 {
            continue;
        }
        let yields = crate::query::district_adjacency(rules, game, d.plot, d.kind);
        let amount = i64::from(
            yields.food
                + yields.production
                + yields.science
                + yields.culture
                + yields.faith
                + yields.gold / 2,
        ) * i64::from(multiplier);
        add(d.city, amount);
    }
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
    let sources = OnceCell::new();
    tourism_pressure(rules, game, actor, target, &sources, true).hundredths()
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
    let stock = rules.id == STOCK_RULESET_ID;
    if !outgoing && !stock {
        return base;
    }
    // Stock Online Communities and the Great Merchants use the same connection as the base bonus.
    base + i64::from(empire_bonus(game, actor, EmpireBonusKind::TradeTourism))
        + TourismPolicyScope::trade_route_percents(rules, game, actor, outgoing)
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

fn rival_government_tourism_percent(rules: &Ruleset, source: &Player, target: &Player) -> i32 {
    if rules.id == STOCK_RULESET_ID
        && (!rules.governments.contains_key(source.government.as_str())
            || !rules.governments.contains_key(target.government.as_str()))
    {
        return 0;
    }
    government_tourism_percent(&source.government, &target.government)
}

pub fn tourism_to(rules: &Ruleset, game: &Game, actor: PlayerId, target: PlayerId) -> i64 {
    let sources = OnceCell::new();
    tourism_pressure(rules, game, actor, target, &sources, false).hundredths()
}

// Both hundredths (64 units) and Q8 values (25 units) are exact in 1/6400 Tourism.
pub(super) const TOURISM_REMAINDER_SCALE: u8 = 64;
const TOURISM_HUNDREDTH: i128 = TOURISM_REMAINDER_SCALE as i128;
const Q8_SCALE: i128 = 256;

#[derive(Clone, Copy, Default)]
pub(super) struct TourismPressure(i128);

impl TourismPressure {
    fn from_hundredths(amount: i64) -> Self {
        Self(i128::from(amount) * TOURISM_HUNDREDTH)
    }

    fn apply_stock_percent(nominal: i128, percent: i64) -> Self {
        let pressure_q8 = (nominal * Q8_SCALE).saturating_mul(i128::from(percent)) / 100;
        Self::from_q8(pressure_q8)
    }

    fn from_q8(raw: i128) -> Self {
        Self(raw.saturating_mul(25))
    }

    fn hundredths(self) -> i64 {
        (self.0 / TOURISM_HUNDREDTH).min(i128::from(i64::MAX)) as i64
    }
}

pub(super) struct NominalCityTourism {
    secular: i64,
    religious: i64,
    film_studio: bool,
}

fn stock_city_tourism(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    include_adjacency: bool,
) -> Vec<NominalCityTourism> {
    let Some(player) = game.players.get(actor) else {
        return Vec::new();
    };
    let scope = TourismScope::EmpireByCity { include_adjacency };
    let mut output = tourism_sources_in(rules, game, actor, scope);
    let mut secular = output.secular_by_city.take().unwrap_or_default();
    player
        .cities
        .iter()
        .copied()
        .filter(|&city| owned(game, actor, city))
        .map(|city| NominalCityTourism {
            secular: secular.remove(&city).unwrap_or_default() / 100,
            religious: output.religious_by_city.remove(&city).unwrap_or_default() / 100,
            film_studio: building_operational(game, city, "film_studio"),
        })
        .collect()
}

fn stock_alliance_tourism(rules: &Ruleset, game: &Game, actor: PlayerId) -> TourismPressure {
    let Some(partner) = crate::diplomacy::cultural_alliance_partner(game, actor) else {
        return TourismPressure::default();
    };
    let nominal: i128 = stock_city_tourism(rules, game, partner, true)
        .iter()
        .map(|city| i128::from((city.secular + city.religious).max(0)))
        .sum();
    let share_q8 = Q8_SCALE / i128::from(crate::diplomacy::TOURISM_SHARE_DIVISOR);
    TourismPressure::from_q8(nominal * share_q8)
}

pub(super) enum PressureSources {
    Stock {
        cities: Vec<NominalCityTourism>,
        alliance: TourismPressure,
    },
    Authored(AuthoredPressureSources),
}

pub(super) struct AuthoredPressureSources {
    empire: TourismOutput,
    adjacency: i64,
    film: OnceCell<TourismOutput>,
}

impl PressureSources {
    fn new(rules: &Ruleset, game: &Game, actor: PlayerId, include_adjacency: bool) -> Self {
        if rules.id == STOCK_RULESET_ID {
            Self::Stock {
                cities: stock_city_tourism(rules, game, actor, include_adjacency),
                alliance: stock_alliance_tourism(rules, game, actor),
            }
        } else {
            Self::Authored(AuthoredPressureSources {
                empire: empire_tourism_sources(rules, game, actor),
                adjacency: if include_adjacency {
                    adjacency_tourism(rules, game, actor)
                } else {
                    0
                },
                film: OnceCell::new(),
            })
        }
    }

    fn has_religious_tourism(&self) -> bool {
        match self {
            Self::Stock { cities, .. } => cities.iter().any(|city| city.religious > 0),
            Self::Authored(sources) => !sources.empire.religious_by_city.is_empty(),
        }
    }
}

pub(super) fn tourism_pressure(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
    sources: &OnceCell<PressureSources>,
    include_adjacency: bool,
) -> TourismPressure {
    let Some(p) = game.players.get(actor) else {
        return TourismPressure::default();
    };
    let Some(q) = game.players.get(target) else {
        return TourismPressure::default();
    };
    if actor == target
        || q.kind != PlayerKind::Major
        || (rules.id != STOCK_RULESET_ID && same_team(p, q))
    {
        return TourismPressure::default();
    }
    let sources =
        sources.get_or_init(|| PressureSources::new(rules, game, actor, include_adjacency));
    let valid_religion = |id: &ReligionId| game.world.religions.contains(*id);
    let has_mismatch = sources.has_religious_tourism()
        && p.religion.filter(valid_religion).is_some_and(|home| {
            crate::religion::empire_majority(game, target)
                .filter(valid_religion)
                .is_some_and(|rival| home != rival)
        });
    // Custom rulesets may still define the key formerly recognized by Tourism.
    let has_enlightenment = q.civics.contains("enlightenment")
        || (q.civics.contains("the_enlightenment")
            && rules.civics.contains_key("the_enlightenment"));
    let reduced_by_enlightenment =
        has_enlightenment && !no_religious_tourism_penalty(rules, game, actor);
    let mut percent = 100 + i64::from(rival_government_tourism_percent(rules, p, q));
    let stock = rules.id == STOCK_RULESET_ID;
    let open_borders = if stock {
        crate::diplomacy::has_actual_open_borders(game, target, actor)
    } else {
        crate::diplomacy::has_open_borders(rules, game, target, actor)
    };
    if open_borders {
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
    let qualifying_era = q.era >= Era::Modern;
    match sources {
        PressureSources::Stock { cities, alliance } => {
            let nominal: i128 = cities
                .iter()
                .map(|city| {
                    let mut religious = city.religious;
                    if religious > 0 {
                        if reduced_by_enlightenment {
                            religious /= 2;
                        }
                        if has_mismatch {
                            religious /= 2;
                        }
                    }
                    let total = i128::from((city.secular + religious).max(0));
                    if qualifying_era && city.film_studio {
                        total * 2
                    } else {
                        total
                    }
                })
                .sum();
            let own = TourismPressure::apply_stock_percent(nominal, percent);
            TourismPressure(own.0.saturating_add(alliance.0))
        }
        PressureSources::Authored(sources) => {
            let film = qualifying_era.then(|| {
                sources.film.get_or_init(|| {
                    let mut bonus_output = TourismOutput::default();
                    for &city in &p.cities {
                        if building_operational(game, city, "film_studio") {
                            let bonus = tourism_sources_in_city(rules, game, actor, city);
                            bonus_output.secular += bonus.secular;
                            bonus_output.religious_by_city.insert(city, bonus.religious);
                        }
                    }
                    bonus_output
                })
            });
            let secular = sources.empire.secular + film.map_or(0, |bonus| bonus.secular);
            let religious: i64 = sources
                .empire
                .religious_by_city
                .iter()
                .map(|(&city, &base)| {
                    let bonus = film
                        .and_then(|bonus| bonus.religious_by_city.get(&city))
                        .copied()
                        .unwrap_or(0);
                    let mut local = base + bonus;
                    if has_mismatch {
                        local /= 2;
                    }
                    if reduced_by_enlightenment {
                        local /= 2;
                    }
                    local
                })
                .sum();
            TourismPressure::from_hundredths(
                ((secular + religious) * percent / 100).max(0) + sources.adjacency * percent / 100,
            )
        }
    }
}
/// Accumulated civic investment, including fractions below one hundredth.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LifetimeCulture(i128);

impl LifetimeCulture {
    const HUNDREDTH: i128 = crate::research::ResearchWork::UNITS_PER_HUNDREDTH as i128;
    const MIN: i128 = i64::MIN as i128 * Self::HUNDREDTH;
    const MAX: i128 = i64::MAX as i128 * Self::HUNDREDTH;

    pub const fn from_hundredths(amount: i64) -> Self {
        Self(amount as i128 * Self::HUNDREDTH)
    }

    pub const fn hundredths(self) -> i64 {
        (self.0 / Self::HUNDREDTH) as i64
    }
}

impl From<i64> for LifetimeCulture {
    fn from(amount: i64) -> Self {
        Self::from_hundredths(amount)
    }
}

impl serde::Serialize for LifetimeCulture {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0 % Self::HUNDREDTH == 0 {
            return serializer.serialize_i64(self.hundredths());
        }
        #[derive(serde::Serialize)]
        struct SavedCulture {
            hundredths: i64,
            remainder: i8,
        }
        SavedCulture {
            hundredths: self.hundredths(),
            remainder: (self.0 % Self::HUNDREDTH) as i8,
        }
        .serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for LifetimeCulture {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum SavedCulture {
            Exact { hundredths: i64, remainder: i8 },
            LegacyHundredths(i64),
        }
        match SavedCulture::deserialize(deserializer)? {
            SavedCulture::LegacyHundredths(amount) => Ok(Self::from_hundredths(amount)),
            SavedCulture::Exact {
                hundredths,
                remainder,
            } => {
                let units = Self::from_hundredths(hundredths).0 + i128::from(remainder);
                if i128::from(remainder).abs() < Self::HUNDREDTH
                    && (Self::MIN..=Self::MAX).contains(&units)
                    && Self(units).hundredths() == hundredths
                {
                    Ok(Self(units))
                } else {
                    Err(serde::de::Error::custom("lifetime Culture out of range"))
                }
            }
        }
    }
}

pub fn record_culture(game: &mut Game, actor: PlayerId, amount: i32) {
    record_culture_work(game, actor, amount.max(0).into());
}

pub(crate) fn record_culture_work(
    game: &mut Game,
    actor: PlayerId,
    amount: crate::research::ResearchWork,
) {
    let credit = amount.lattice_units().max(0);
    let stock = game.ruleset_id == STOCK_RULESET_ID;
    let refresh_domestic = stock && credit > 0 && living_major(game, actor);
    if refresh_domestic {
        initialize_visiting_tourists(game);
    }
    let n = game
        .systems
        .culture
        .lifetime_culture
        .entry(actor)
        .or_default();
    let previous = n.hundredths();
    let sum = n.0 + i128::from(credit);
    n.0 = if stock {
        crate::research::wrap_stock_research(sum)
    } else {
        sum.clamp(LifetimeCulture::MIN, LifetimeCulture::MAX)
    };
    if refresh_domestic {
        refresh_stock_domestic_tourists(game, actor);
    } else if !stock {
        let current = n.hundredths();
        let threshold = domestic_threshold(game);
        if previous / threshold != current / threshold {
            settle_authored_dominance(game);
        }
    }
}
pub fn tourist_threshold(game: &Game) -> i64 {
    let major_count = game.systems.culture.initial_major_count.unwrap_or_else(|| {
        game.players
            .iter()
            .filter(|(_, p)| p.kind == PlayerKind::Major)
            .count() as u32
    });
    let pressure_per_major = if game.ruleset_id == STOCK_RULESET_ID {
        20_000
    } else {
        20_000 * i64::from(crate::environment::speed_percent(game)) / 100
    };
    pressure_per_major.saturating_mul(i64::from(major_count.max(1)))
}
pub fn accrue_tourism(game: &mut Game, actor: PlayerId, target: PlayerId, amount: i64) {
    accrue_tourism_batch(game, actor, [(target, amount)]);
}

pub(crate) fn accrue_tourism_batch(
    game: &mut Game,
    actor: PlayerId,
    amounts: impl IntoIterator<Item = (PlayerId, i64)>,
) {
    accrue_precise_tourism_batch(
        game,
        actor,
        amounts
            .into_iter()
            .map(|(target, amount)| (target, TourismPressure::from_hundredths(amount))),
    );
}

pub(super) fn accrue_precise_tourism_batch(
    game: &mut Game,
    actor: PlayerId,
    amounts: impl IntoIterator<Item = (PlayerId, TourismPressure)>,
) {
    let mut amounts = amounts.into_iter().peekable();
    if amounts.peek().is_none() {
        return;
    }
    if game.systems.culture.initial_major_count.is_none() {
        game.systems.culture.initial_major_count = Some(
            game.players
                .iter()
                .filter(|(_, p)| p.kind == PlayerKind::Major)
                .count()
                .max(1) as u32,
        );
    }
    initialize_visiting_tourists(game);
    let mut targets = BTreeSet::new();
    let state = &mut game.systems.culture;
    let pressures = state.tourism_by_target.entry(actor).or_default();
    let mut remainders = state
        .tourism_remainder_by_target
        .remove(&actor)
        .unwrap_or_default();
    for (target, amount) in amounts {
        let old_remainder = remainders.remove(&target).unwrap_or_default();
        let old_remainder = if pressures.contains_key(&target) {
            old_remainder
        } else {
            0
        };
        let entry = pressures.entry(target).or_default();
        let previous = i128::from(*entry) * TOURISM_HUNDREDTH + i128::from(old_remainder);
        let total = previous.saturating_add(amount.0.max(0));
        let hundredths = total.div_euclid(TOURISM_HUNDREDTH);
        *entry = hundredths.min(i128::from(i64::MAX)) as i64;
        let remainder = total.rem_euclid(TOURISM_HUNDREDTH) as u8;
        if remainder != 0 && *entry < i64::MAX {
            remainders.insert(target, remainder);
        }
        targets.insert(target);
    }
    if !remainders.is_empty() {
        state.tourism_remainder_by_target.insert(actor, remainders);
    }

    // The threshold uses whole hundredths, so only carried hundredths can change a visit count.
    let threshold = tourist_threshold(game);
    let stock = game.ruleset_id == STOCK_RULESET_ID;
    let ledger = game
        .systems
        .culture
        .visiting_tourists_by_origin
        .as_ref()
        .unwrap();
    let previous_by_origin = ledger.get(&actor);
    let settled: Vec<_> = targets
        .into_iter()
        .filter_map(|target| {
            let visits = settle_pair(game, actor, target, threshold);
            let previous = previous_by_origin
                .and_then(|origins| origins.get(&target))
                .copied()
                .unwrap_or_default();
            if visits == previous {
                return None;
            }
            let domestic = stock.then(|| {
                stock_domestic_tourists_with_ledger(game, target, ledger)
                    .saturating_add(previous - visits)
            });
            Some((target, visits, domestic))
        })
        .collect();
    if settled.is_empty() {
        return;
    }
    let state = &mut game.systems.culture;
    let ledger = state.visiting_tourists_by_origin.as_mut().unwrap();
    let by_origin = ledger.entry(actor).or_default();
    for (target, visits, domestic) in settled {
        if visits == 0 {
            by_origin.remove(&target);
        } else {
            by_origin.insert(target, visits);
        }
        if let Some(domestic) = domestic {
            state.remaining_domestic_tourists.insert(target, domestic);
        }
    }
    if by_origin.is_empty() {
        ledger.remove(&actor);
    }
    if !stock {
        settle_authored_dominance(game);
    }
}

pub(super) fn living_major(game: &Game, player: PlayerId) -> bool {
    game.players
        .get(player)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
}

fn same_team(a: &Player, b: &Player) -> bool {
    a.team.is_some() && a.team == b.team
}

pub(super) fn eligible_rival(game: &Game, actor: PlayerId, rival: PlayerId) -> bool {
    actor != rival
        && game
            .players
            .get(actor)
            .zip(game.players.get(rival))
            .is_some_and(|(a, b)| {
                a.alive
                    && b.alive
                    && a.kind == PlayerKind::Major
                    && b.kind == PlayerKind::Major
                    && a.met.contains(&rival)
                    && !same_team(a, b)
            })
}

fn domestic_threshold(game: &Game) -> i64 {
    if game.ruleset_id == STOCK_RULESET_ID {
        10_000
    } else {
        100 * i64::from(crate::environment::speed_percent(game))
    }
}

fn whole_visits(pressure: i64, threshold: i64) -> i64 {
    pressure.max(0) / threshold
}

fn tourist_count(count: i64) -> u32 {
    count.clamp(0, i64::from(u32::MAX)) as u32
}

fn gross_domestic_tourists(game: &Game, origin: PlayerId) -> i64 {
    let culture = game
        .systems
        .culture
        .lifetime_culture
        .get(&origin)
        .copied()
        .unwrap_or_default();
    whole_visits(culture.hundredths(), domestic_threshold(game))
}

fn eligible_visit(game: &Game, actor: PlayerId, origin: PlayerId) -> bool {
    let eligible = if game.ruleset_id == STOCK_RULESET_ID {
        living_major(game, actor) && eligible_stock_settled_visit(game, actor, origin)
    } else {
        eligible_rival(game, actor, origin)
    };
    eligible
        && game
            .players
            .get(origin)
            .is_some_and(|player| player.met.contains(&actor))
}

fn eligible_stock_settled_visit(game: &Game, actor: PlayerId, origin: PlayerId) -> bool {
    actor != origin
        && living_major(game, origin)
        && game
            .players
            .get(actor)
            .is_some_and(|player| player.alive && player.met.contains(&origin))
}

fn stock_domestic_tourists_with_ledger(
    game: &Game,
    origin: PlayerId,
    ledger: &VisitingTourists,
) -> i64 {
    game.systems
        .culture
        .remaining_domestic_tourists
        .get(&origin)
        .copied()
        .unwrap_or_else(|| {
            ledger.iter().fold(
                gross_domestic_tourists(game, origin),
                |balance, (&actor, visits)| {
                    if eligible_visit(game, actor, origin) {
                        balance.saturating_sub(visits.get(&origin).copied().unwrap_or_default())
                    } else {
                        balance
                    }
                },
            )
        })
}

pub(super) fn stock_domestic_tourists(game: &Game, origin: PlayerId) -> i64 {
    if let Some(&balance) = game
        .systems
        .culture
        .remaining_domestic_tourists
        .get(&origin)
    {
        balance
    } else {
        stock_domestic_tourists_with_ledger(game, origin, &settled_visits(game))
    }
}

pub(super) fn stock_visiting_tourists(game: &Game, actor: PlayerId) -> i64 {
    settled_visits(game)
        .get(&actor)
        .into_iter()
        .flatten()
        .filter(|&(&origin, _)| eligible_stock_settled_visit(game, actor, origin))
        .fold(0i64, |total, (_, &visits)| total.saturating_add(visits))
}

pub fn domestic_tourists(game: &Game, origin: PlayerId) -> u32 {
    TouristSettlement::new(game).domestic(origin)
}

pub fn visiting_tourists(game: &Game, actor: PlayerId) -> u32 {
    TouristSettlement::new(game).visiting(actor)
}

pub(super) struct TouristCounts {
    pub(super) domestic: i64,
    pub(super) visiting: i64,
}

impl TouristCounts {
    fn domestic(&self) -> u32 {
        tourist_count(self.domestic)
    }

    pub(super) fn visiting(&self) -> u32 {
        tourist_count(self.visiting)
    }
}

type VisitingTourists = BTreeMap<PlayerId, BTreeMap<PlayerId, i64>>;

/// Tourism totals use settled source-to-origin counts as they were last updated.
pub(crate) struct TouristSettlement<'a> {
    pub(super) counts: BTreeMap<PlayerId, TouristCounts>,
    by_pair: Cow<'a, VisitingTourists>,
}

impl<'a> TouristSettlement<'a> {
    pub(crate) fn new(game: &'a Game) -> Self {
        let stock = game.ruleset_id == STOCK_RULESET_ID;
        let by_pair = settled_visits(game);
        let mut counts: BTreeMap<_, _> = game
            .players
            .iter()
            .filter(|(_, player)| player.alive && player.kind == PlayerKind::Major)
            .map(|(id, _)| {
                (
                    id,
                    TouristCounts {
                        domestic: if stock {
                            stock_domestic_tourists_with_ledger(game, id, &by_pair)
                        } else {
                            gross_domestic_tourists(game, id)
                        },
                        visiting: 0,
                    },
                )
            })
            .collect();
        for (&actor, by_origin) in by_pair.iter() {
            for (&origin, &visits) in by_origin {
                let included = if stock {
                    eligible_stock_settled_visit(game, actor, origin)
                } else if eligible_visit(game, actor, origin) {
                    let domestic = &mut counts.get_mut(&origin).unwrap().domestic;
                    *domestic = domestic.saturating_sub(visits).max(0);
                    true
                } else {
                    false
                };
                if included {
                    let visiting = &mut counts
                        .entry(actor)
                        .or_insert(TouristCounts {
                            domestic: 0,
                            visiting: 0,
                        })
                        .visiting;
                    *visiting = visiting.saturating_add(visits);
                }
            }
        }
        Self { counts, by_pair }
    }

    pub(crate) fn domestic(&self, player: PlayerId) -> u32 {
        self.counts.get(&player).map_or(0, TouristCounts::domestic)
    }

    pub(crate) fn visiting(&self, actor: PlayerId) -> u32 {
        self.counts.get(&actor).map_or(0, TouristCounts::visiting)
    }

    fn visiting_from(&self, game: &Game, actor: PlayerId, origin: PlayerId) -> u32 {
        if !eligible_visit(game, actor, origin) {
            return 0;
        }
        self.by_pair
            .get(&actor)
            .and_then(|by_origin| by_origin.get(&origin))
            .copied()
            .map_or(0, tourist_count)
    }

    pub(crate) fn rival_progress(
        &self,
        game: &Game,
        actor: PlayerId,
    ) -> BTreeMap<PlayerId, CultureRivalProgress> {
        game.players
            .get(actor)
            .into_iter()
            .flat_map(|player| player.met.iter().copied())
            .filter(|&rival| eligible_rival(game, actor, rival))
            .map(|rival| {
                (
                    rival,
                    CultureRivalProgress {
                        visiting_tourists_from: self.visiting_from(game, actor, rival),
                        culturally_dominates: culturally_dominates(game, actor, rival),
                    },
                )
            })
            .collect()
    }

    pub(crate) fn visiting_exceeds_domestic(&self, member: PlayerId, rival: PlayerId) -> bool {
        self.counts
            .get(&member)
            .zip(self.counts.get(&rival))
            .is_some_and(|(member, rival)| member.visiting > rival.domestic)
    }

    pub(crate) fn has_culture_victory(&self, game: &Game, actor: PlayerId) -> bool {
        let Some(counts) = self
            .counts
            .get(&actor)
            .filter(|counts| game.ruleset_id == STOCK_RULESET_ID || counts.visiting > 0)
        else {
            return false;
        };
        let player = game.players.get(actor).unwrap();
        let mut rivals = self
            .counts
            .iter()
            .filter(|&(&id, _)| {
                let rival = game.players.get(id).unwrap();
                id != actor && rival.kind == PlayerKind::Major && !same_team(player, rival)
            })
            .peekable();
        rivals.peek().is_some() && rivals.all(|(_, other)| counts.visiting > other.domestic)
    }
}

fn whole_demands_from(
    game: &Game,
    origin: PlayerId,
    threshold: i64,
) -> impl Iterator<Item = (PlayerId, i64)> {
    let origin_player = game.players.get(origin);
    game.systems
        .culture
        .tourism_by_target
        .iter()
        .filter_map(move |(&actor, pressures)| {
            let demand = whole_visits(*pressures.get(&origin)?, threshold);
            (demand > 0
                && actor != origin
                && living_major(game, actor)
                && origin_player.is_some_and(|p| p.met.contains(&actor)))
            .then_some((actor, demand))
        })
}

fn capped_visits(demand: i64, capacity: i64, total_demand: i128) -> i64 {
    if total_demand <= i128::from(capacity) {
        demand
    } else {
        (i128::from(demand) * i128::from(capacity) / total_demand) as i64
    }
}

fn settle_pair(game: &Game, actor: PlayerId, origin: PlayerId, threshold: i64) -> i64 {
    if !eligible_visit(game, actor, origin) {
        return 0;
    }
    let capacity = gross_domestic_tourists(game, origin);
    let demand = game
        .systems
        .culture
        .tourism_by_target
        .get(&actor)
        .and_then(|p| p.get(&origin))
        .map_or(0, |&pressure| whole_visits(pressure, threshold));
    if capacity == 0 || demand == 0 {
        return 0;
    }
    let total_demand = whole_demands_from(game, origin, threshold)
        .map(|(_, amount)| i128::from(amount))
        .sum();
    capped_visits(demand, capacity, total_demand)
}

fn legacy_visiting_tourists(game: &Game) -> VisitingTourists {
    let threshold = tourist_threshold(game);
    let mut ledger = VisitingTourists::new();
    for (origin, player) in game.players.iter() {
        if !player.alive || player.kind != PlayerKind::Major {
            continue;
        }
        let capacity = gross_domestic_tourists(game, origin);
        if capacity == 0 {
            continue;
        }
        let demands: Vec<_> = whole_demands_from(game, origin, threshold).collect();
        let total = demands.iter().map(|&(_, amount)| i128::from(amount)).sum();
        for (actor, demand) in demands {
            let visits = capped_visits(demand, capacity, total);
            if visits > 0 && eligible_visit(game, actor, origin) {
                ledger.entry(actor).or_default().insert(origin, visits);
            }
        }
    }
    ledger
}

fn settled_visits(game: &Game) -> Cow<'_, VisitingTourists> {
    match &game.systems.culture.visiting_tourists_by_origin {
        Some(visits) => Cow::Borrowed(visits),
        None => Cow::Owned(legacy_visiting_tourists(game)),
    }
}

fn refresh_stock_domestic_tourists(game: &mut Game, origin: PlayerId) {
    let capacity = gross_domestic_tourists(game, origin);
    let demands: Vec<_> = whole_demands_from(game, origin, tourist_threshold(game)).collect();
    let total_demand = demands.iter().map(|&(_, amount)| i128::from(amount)).sum();
    let remaining = demands
        .into_iter()
        .filter(|&(actor, _)| eligible_visit(game, actor, origin))
        .fold(capacity, |balance, (_, demand)| {
            balance.saturating_sub(capped_visits(demand, capacity, total_demand))
        });
    game.systems
        .culture
        .remaining_domestic_tourists
        .insert(origin, remaining);
}

fn initialize_visiting_tourists(game: &mut Game) {
    if game.systems.culture.visiting_tourists_by_origin.is_none() {
        game.systems.culture.visiting_tourists_by_origin = Some(legacy_visiting_tourists(game));
    }
}

pub(crate) fn initialize_tourists(game: &mut Game) {
    initialize_visiting_tourists(game);
    if game.ruleset_id != STOCK_RULESET_ID {
        return;
    }
    let ledger = game
        .systems
        .culture
        .visiting_tourists_by_origin
        .as_ref()
        .unwrap();
    let balances: Vec<_> = game
        .players
        .iter()
        .filter(|&(id, player)| {
            player.kind == PlayerKind::Major
                && (gross_domestic_tourists(game, id) != 0
                    || ledger.values().any(|origins| origins.contains_key(&id)))
                && !game
                    .systems
                    .culture
                    .remaining_domestic_tourists
                    .contains_key(&id)
        })
        .map(|(id, _)| (id, stock_domestic_tourists_with_ledger(game, id, ledger)))
        .collect();
    game.systems
        .culture
        .remaining_domestic_tourists
        .extend(balances);
}

pub fn has_culture_victory(game: &Game, actor: PlayerId) -> bool {
    TouristSettlement::new(game).has_culture_victory(game, actor)
}
fn unused_relic_names(game: &Game) -> impl Iterator<Item = &'static str> {
    const RELICS: [&str; 24] = [
        "Ark of the Covenant",
        "Beard of the Evangelist",
        "Blood of the Martyr",
        "Book of Thoth",
        "Footprint of the Apostle",
        "Grass-cutting Sword",
        "Holy Grail",
        "Philosopher's Stone",
        "Robes of the Guru",
        "Saint Aubert's Skull",
        "Sandals of the Prophet",
        "Shroud of Turin",
        "Silk Texts",
        "Splinter of the True Cross",
        "Stone of Scone",
        "Tooth of the Prophet",
        "Bones of the Magi",
        "Chains of the Apostle",
        "Eight-Hand Mirror",
        "Gundestrup Cauldron",
        "Casket of the Evangelist",
        "Cincture of the Theotokos",
        "Grapevine Cross",
        "Holy Lance",
    ];
    RELICS.into_iter().filter(move |&name| {
        !game
            .systems
            .culture
            .works
            .iter()
            .any(|w| w.kind == WorkKind::Relic && w.name == name)
    })
}

fn relic_destination(
    game: &Game,
    owner: PlayerId,
    city: Option<CityId>,
) -> Option<(&'static str, Slot)> {
    let p = game.players.get(owner)?;
    let name = unused_relic_names(game).min()?;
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
    record_relic(game, owner, name, location);
    true
}

pub(crate) fn create_martyr_relic(game: &mut Game, owner: PlayerId, death_plot: PlotId) {
    let Some(player) = game.players.get(owner) else {
        return;
    };
    let location = player
        .cities
        .iter()
        .enumerate()
        .flat_map(|(index, &city)| slots(game, city).into_iter().map(move |slot| (index, slot)))
        .filter(|(_, slot)| accepts(slot, WorkKind::Relic) && free(game, slot))
        .filter_map(|(index, slot)| {
            let plot = work_slot_plot(game, &slot)?;
            let distance = game.board.distance(death_plot, plot)?;
            let building_order = match slot.building.as_str() {
                "palace" => 0,
                "temple" => 1,
                "stave_church" => 2,
                "mont_st_michel" => 3,
                "national_history_museum" => 4,
                "apadana" => 5,
                "st_basils_cathedral" => 6,
                "prasat" => 7,
                _ => return None,
            };
            Some(((distance, building_order, index, slot.index), slot))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, slot)| slot);
    let Some(location) = location else {
        return;
    };
    let names: Vec<_> = unused_relic_names(game).collect();
    let Some(index) = game.rng.gameplay.below(names.len() as u32) else {
        return;
    };
    record_relic(game, owner, names[index as usize], location);
}

fn record_relic(game: &mut Game, owner: PlayerId, name: &str, location: Slot) {
    let era = game.players.get(owner).unwrap().era;
    game.systems.culture.works.push(Work {
        name: name.into(),
        creator: "religious_relic".into(),
        kind: WorkKind::Relic,
        era,
        origin: owner,
        location: location.into(),
    });
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CultureRivalProgress {
    pub visiting_tourists_from: u32,
    pub culturally_dominates: bool,
}

/// National Park Amenities in hundredths.
pub fn park_amenities(game: &Game, city: CityId) -> i32 {
    let points = match &game.systems.culture.settled_park_amenities {
        Some(settled) => settled.get(&city).map_or(0, |amenities| amenities.points),
        None => live_park_amenity_points(game, city),
    };
    points.saturating_mul(100)
}

pub(super) fn park_reference(board: &Board, park: &Park) -> Option<PlotId> {
    // The south tip is the reference. The stored member order comes from the command.
    park.plots
        .iter()
        .filter_map(|&plot| board.hex(plot).map(|hex| (hex.r, plot)))
        .max()
        .map(|(_, plot)| plot)
}

fn park_appeal(game: &Game, plot: PlotId) -> i64 {
    if game.board.get(plot).is_some_and(crate::query::is_water)
        && crate::geography::natural_wonder_at(game, plot).is_none()
    {
        return 0;
    }
    i64::from(crate::geography::appeal_value(game, plot))
}

fn park_host(game: &Game, reference: PlotId, owner: PlayerId) -> Option<CityId> {
    if game.board.get(reference)?.owner != Some(owner) {
        return None;
    }
    game.players.get(owner)?.cities.iter().copied().find(|&id| {
        game.cities
            .get(id)
            .is_some_and(|city| city.owner == owner && city.territory.contains(&reference))
    })
}

pub(crate) fn park_amenity_state(rules: &Ruleset, game: &Game, city: CityId) -> ParkAmenityState {
    if rules.id == STOCK_RULESET_ID
        && let Some(settled) = &game.systems.culture.settled_park_amenities
    {
        return settled.get(&city).copied().unwrap_or_default();
    }
    let points = live_park_amenity_points(game, city);
    ParkAmenityState {
        points,
        luxury_priority_points: points,
    }
}

fn live_park_amenity_points(game: &Game, city: CityId) -> i32 {
    game.cities
        .get(city)
        .and_then(|host| live_park_amenities(game, host.owner).remove(&city))
        .unwrap_or_default()
}

fn live_park_amenities(game: &Game, owner: PlayerId) -> BTreeMap<CityId, i32> {
    let mut amenities = BTreeMap::new();
    let Some(player) = game.players.get(owner) else {
        return amenities;
    };
    let mut neighbors = Vec::new();
    for park in &game.systems.culture.parks {
        let Some(reference) = park_reference(&game.board, park) else {
            continue;
        };
        let Some(host) = park_host(game, reference, owner) else {
            continue;
        };
        *amenities.entry(host).or_default() += 2;
        neighbors.clear();
        neighbors.extend(player.cities.iter().filter_map(|&id| {
            let city = game.cities.get(id)?;
            if id == host || city.owner != owner {
                return None;
            }
            Some((game.board.distance(reference, city.plot)?, id))
        }));
        // Stable ties follow the player's recycled city slots.
        neighbors.sort_by_key(|&(distance, _)| distance);
        for &(_, city) in neighbors.iter().take(4) {
            *amenities.entry(city).or_default() += 1;
        }
    }
    amenities
}

pub(crate) fn settle_park_amenities(game: &mut Game, owner: PlayerId) -> bool {
    let live = live_park_amenities(game, owner);
    let mut settled = game
        .systems
        .culture
        .settled_park_amenities
        .take()
        .unwrap_or_else(|| {
            // Older saves used live park Amenities. Use those balances until each owner refreshes.
            game.players
                .iter()
                .flat_map(|(other, _)| {
                    live_park_amenities(game, other)
                        .into_iter()
                        .map(|(id, points)| {
                            (
                                id,
                                ParkAmenityState {
                                    points,
                                    luxury_priority_points: points,
                                },
                            )
                        })
                })
                .collect()
        });
    let mut changed = false;
    if let Some(player) = game.players.get(owner) {
        for &city in &player.cities {
            let points = live.get(&city).copied().unwrap_or_default();
            let luxury_priority_points = settled.get(&city).map_or(0, |previous| previous.points);
            changed |= luxury_priority_points != points;
            if points == 0 && luxury_priority_points == 0 {
                settled.remove(&city);
            } else {
                settled.insert(
                    city,
                    ParkAmenityState {
                        points,
                        luxury_priority_points,
                    },
                );
            }
        }
    }
    game.systems.culture.settled_park_amenities = Some(settled);
    changed
}

pub fn on_city_removed(game: &mut Game, city: CityId) {
    for (i, w) in game.systems.culture.works.iter().enumerate() {
        if w.location.city() == Some(city) {
            game.systems.culture.destroyed_works.insert(i as u32);
        }
    }
    if let Some(removed) = game.cities.get(city) {
        let board = &game.board;
        let culture = &mut game.systems.culture;
        culture.parks.retain(|park| {
            let Some(reference) = park_reference(board, park) else {
                return true;
            };
            if removed.territory.contains(&reference)
                && board
                    .get(reference)
                    .is_some_and(|tile| tile.owner == Some(removed.owner))
            {
                culture.park_designators.remove(&reference);
                return false;
            }
            true
        });
    }
    if let Some(settled) = &mut game.systems.culture.settled_park_amenities {
        settled.remove(&city);
    }
    game.systems
        .culture
        .archaeologist_museum
        .retain(|_, c| *c != city);
}

/// Approximate district destruction: keep stable Work identities and mark only
/// works in removed building slots lost, using the existing culture tombstones.
pub(crate) fn on_district_removed(game: &mut Game, district: &crate::model::District) {
    for (index, work) in game.systems.culture.works.iter().enumerate() {
        if work.location.city() == Some(district.city)
            && work
                .location
                .building()
                .is_some_and(|key| district.buildings.is_installed(key))
        {
            game.systems.culture.destroyed_works.insert(index as u32);
        }
    }
}

/// Retain the created Work identity after the Wonder's physical slot is lost.
pub(crate) fn on_wonder_removed(game: &mut Game, city: CityId, wonder: &str) {
    for (index, work) in game.systems.culture.works.iter().enumerate() {
        if work.location.city() == Some(city) && work.location.building() == Some(wonder) {
            game.systems.culture.destroyed_works.insert(index as u32);
        }
    }
}
