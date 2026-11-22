//! Tourism is stored in hundredths, with independent lifetime pressure per opponent.
use super::*;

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
    let capacity = slots(game, city)
        .iter()
        .filter(|s| s.building == building)
        .count();
    if game
        .cities
        .get(city)
        .and_then(|c| game.players.get(c.owner))
        .is_some_and(|p| p.leader == "kristina")
        && works.len() == capacity
        && ((matches!(
            building,
            "art_museum"
                | "archaeological_museum"
                | "queens_bibliotheque"
                | "national_history_museum"
        ) && capacity >= 3)
            || (game.world.wonders.get(building) == Some(&city) && capacity >= 2))
    {
        return true;
    }
    if works.len() != 3 {
        return false;
    }
    match building {
        "art_museum" => {
            works.iter().all(|w| {
                matches!(w.kind, WorkKind::Art(k) if k != ArtKind::Unclassified)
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
fn effective_work_yields(game: &Game, w: &Work) -> (i32, i32, i32) {
    let Some(slot) = w.location.slot() else { return (0, 0, 0); };
    if matches!(w.kind, WorkKind::Art(_))
        && w.location.building() == Some("art_museum")
        && game.systems.culture.works.iter().any(|other| {
            other.location.slot().is_some_and(|other_slot| other_slot.city == slot.city
                && other_slot.building == slot.building
                && other.creator == w.creator
                && other_slot.index < slot.index)
        })
    {
        (100, 100, 0)
    } else {
        work_base_yields(w)
    }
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
    for (id, w) in game
        .systems
        .culture
        .works
        .iter()
        .enumerate()
        .filter(|(i, _)| !game.systems.culture.destroyed_works.contains(&(*i as u32)))
        .filter(|(_, w)| w.location.city() == Some(city) && w.location.building().is_some_and(|key| building(game, city, key)))
    {
        let slot = w.location.slot().unwrap();
        out += product_yields(game, id as u32);
        let (c, _, f) = effective_work_yields(game, w);
        let m = if themed(game, city, &slot.building) {
            2
        } else {
            1
        };
        out.culture += c * m;
        if let Some(owner) = game
            .cities
            .get(city)
            .and_then(|c| game.players.get(c.owner))
        {
            use crate::civilization::traits::{Trait, has};
            if has(rules, owner, Trait::Nkisi)
                && matches!(
                    w.kind,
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
                    * if w.kind == WorkKind::Relic {
                        reliquaries(rules, game, city)
                    } else {
                        1
                    };
            }
            if has(rules, owner, Trait::LithuanianUnion) && w.kind == WorkKind::Relic {
                out.gold += 400;
                out.culture += 200;
                out.faith += 200;
            }
            if owner.leader == "sundiata_keita" && w.kind == WorkKind::Writing {
                out.gold += 400;
                out.production += 200;
            }
        }
        out.faith += f
            * m
            * if w.kind == WorkKind::Relic {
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
fn wonder_era(key: &str) -> Era {
    match key {
        "great_bath" | "hanging_gardens" | "oracle" | "pyramids" | "stonehenge"
        | "temple_of_artemis" | "etemenanki" => Era::Ancient,
        "apadana"
        | "colosseum"
        | "colossus"
        | "great_library"
        | "great_lighthouse"
        | "jebel_barkal"
        | "mahabodhi_temple"
        | "mausoleum_at_halicarnassus"
        | "petra"
        | "statue_of_zeus"
        | "terracotta_army" => Era::Classical,
        "alhambra"
        | "angkor_wat"
        | "chichen_itza"
        | "hag ia_sophia"
        | "hagia_sophia"
        | "huey_teocalli"
        | "kilwa_kisiwani"
        | "kotoku_in"
        | "meenakshi_temple"
        | "mont_st_michel"
        | "sankore"
        | "university_of_sankore" => Era::Medieval,
        "casa_de_contratacion"
        | "forbidden_city"
        | "great_zimbabwe"
        | "potala_palace"
        | "st_basils_cathedral"
        | "taj_mahal"
        | "venetian_arsenal" => Era::Renaissance,
        "big_ben" | "bolshoi_theatre" | "hermitage" | "orszaghaz" | "oxford_university"
        | "panama_canal" | "ruhr_valley" | "statue_of_liberty" => Era::Industrial,
        "broadway" | "cristo_redentor" | "eiffel_tower" | "golden_gate_bridge" => Era::Modern,
        "amundsen_scott_research_station"
        | "biosphere"
        | "estadio_do_maracana"
        | "sydney_opera_house" => Era::Atomic,
        _ => Era::Ancient,
    }
}
pub fn tourism_sources(rules: &Ruleset, game: &Game, actor: PlayerId) -> TourismSources {
    let mut sources = tourism_sources_in(rules, game, actor, TourismScope::Empire);
    if let Some(partner) = crate::diplomacy::cultural_alliance_partner(game, actor) {
        let territory = game
            .players
            .get(partner)
            .into_iter()
            .flat_map(|p| &p.cities)
            .filter_map(|&id| game.cities.get(id).filter(|c| c.owner == partner))
            .flat_map(|c| c.territory.iter().copied())
            .collect();
        // Start from the ally's own sources so neither partner re-shares Tourism.
        let ally = tourism_sources_in(
            rules,
            game,
            partner,
            TourismScope::CityTerritory(&territory),
        );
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
enum TourismScope<'a> {
    Empire,
    City(CityId),
    CityTerritory(&'a BTreeSet<PlotId>),
}

fn tourism_sources_in(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    scope: TourismScope<'_>,
) -> TourismSources {
    let Some(p) = game.players.get(actor) else {
        return TourismSources::default();
    };
    let territory = match scope {
        TourismScope::Empire => None,
        TourismScope::City(city) => {
            let Some(c) = game.cities.get(city).filter(|c| c.owner == actor) else {
                return TourismSources::default();
            };
            Some(&c.territory)
        }
        TourismScope::CityTerritory(plots) => Some(plots),
    };
    let mut out = TourismSources::default();
    use crate::ordinary_content::TourismSource::{ArtAndArtifacts, Music};
    let art_tourism = policy_tourism_percent(rules, game, actor, ArtAndArtifacts);
    let music_tourism = policy_tourism_percent(rules, game, actor, Music);
    let included = |city: CityId| !matches!(scope, TourismScope::City(id) if id != city);
    for (index, w) in game.systems.culture.works.iter().enumerate() {
        if game
            .systems
            .culture
            .destroyed_works
            .contains(&(index as u32))
        {
            continue;
        }
        let Some(slot) = w.location.slot() else { continue; };
        if !included(slot.city)
            || w.location.owner(game) != Some(actor)
            || !building(game, slot.city, &slot.building)
        {
            continue;
        }
        let mut n = i64::from(effective_work_yields(game, w).1)
            * if themed(game, slot.city, &slot.building) {
                2
            } else {
                1
            };
        let mut percent =
            100 + crate::diplomacy::great_work_tourism_percent(game, slot.city, w.kind);
        match w.kind {
            WorkKind::Art(_) | WorkKind::Artifact => percent += art_tourism,
            WorkKind::Music => percent += music_tourism,
            WorkKind::Writing if p.technologies.contains("printing") => percent += 100,
            _ => {}
        }
        if w.kind == WorkKind::Artifact {
            percent += empire_bonus(game, actor, EmpireBonusKind::ArtifactTourism);
        }
        if w.kind == WorkKind::Relic {
            n *= i64::from(reliquaries(rules, game, slot.city));
            if game.world.wonders.get("st_basils_cathedral") == Some(&slot.city) {
                percent += 100;
            }
        }
        n = n * i64::from(percent) / 100;
        let congress_percent = 100 + crate::congress::work_tourism_percent(game, w.kind);
        n = n.saturating_mul(i64::from(congress_percent.max(0))) / 100;
        if w.kind == WorkKind::Relic {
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
            out.secular +=
                i64::from((2 + (era_number(p.era) - era_number(wonder_era(key))).max(0)) * percent);
        }
    }
    for park in &game.systems.culture.parks {
        if included(park.city) && owned(game, actor, park.city) {
            let n = park
                .plots
                .iter()
                .map(|p| i64::from(crate::geography::appeal_value(game, *p).max(0)) * 100)
                .sum::<i64>();
            out.secular += n * i64::from(
                crate::environment::park_tourism_percent(game, actor)
                    + if game.world.wonders.get("golden_gate_bridge") == Some(&park.city) {
                        100
                    } else {
                        0
                    },
            ) / 100;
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
        if r.holy_city
            .is_some_and(|c| included(c) && owned(game, actor, c))
        {
            out.religious +=
                if game.world.wonders.get("st_basils_cathedral").copied() == r.holy_city {
                    1600
                } else {
                    800
                };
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
    out.secular += game
        .board
        .ids()
        .filter(|&id| {
            game.board.get(id).is_some_and(|t| {
                t.owner == Some(actor) && territory.is_none_or(|plots| plots.contains(&id))
            })
        })
        .map(|id| {
            if crate::air::fallout_at(game, id) || crate::environment::flood_at(game, id) {
                return 0;
            }
            let t = game.board.get(id).unwrap();
            let improvement = t.improvement.as_ref().filter(|i| !i.pillaged);
            let n = if improvement.is_some_and(|i| i.kind == "seaside_resort") {
                let christ_the_redeemer = game
                    .world
                    .wonders
                    .get("cristo_redentor")
                    .is_some_and(|&c| owned(game, actor, c));
                i64::from(crate::geography::appeal_value(game, id).max(0))
                    * if christ_the_redeemer { 200 } else { 100 }
            } else {
                i64::from(crate::civilization::traits::plot_tourism(game, id))
            };
            let base_tourism = improvement
                .and_then(|i| rules.improvements.get(&i.kind))
                .map_or(0, |d| d.tourism);
            let n = n
                .saturating_add(i64::from(flight_improvement_tourism(rules, game, id)))
                .saturating_add(i64::from(base_tourism))
                .saturating_add(i64::from(
                    crate::query::improvement_adjacency::effects(rules, game, id).1,
                ));
            n * if improvement.is_some()
                && game
                    .world
                    .wonders
                    .get("golden_gate_bridge")
                    .and_then(|&c| game.cities.get(c))
                    .is_some_and(|c| c.owner == actor && c.territory.contains(&id))
            {
                2
            } else {
                1
            }
        })
        .sum::<i64>();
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
/// Pure Flight conversion from the same tile composition used by citizen yields.
/// Does not require a working citizen or continuing access to the construction unlock.
fn flight_improvement_tourism(rules: &Ruleset, game: &Game, plot: PlotId) -> i32 {
    use crate::rules::FlightTourismSource;
    let Some(tile) = game.board.get(plot) else {
        return 0;
    };
    let Some(source) = tile
        .improvement
        .as_ref()
        .filter(|i| !i.pillaged)
        .and_then(|i| rules.improvements.get(&i.kind))
        .and_then(|d| d.flight_tourism_source)
    else {
        return 0;
    };
    let Some(owner) = tile.owner.and_then(|id| game.players.get(id)) else {
        return 0;
    };
    if !owner.technologies.contains("flight")
        || crate::geography::natural_wonder_at(game, plot).is_some()
        || tile.city.is_some()
        || tile.district.is_some()
        || tile.wonder.is_some()
        || crate::production::wonder_site_reserved(game, plot)
    {
        return 0;
    }
    let Some(city) = owner.cities.iter().copied().find(|&id| {
        game.cities.get(id).is_some_and(|c| {
            Some(c.owner) == tile.owner
                && c.territory.contains(&plot)
                && game.board.distance(c.plot, plot).is_some_and(|d| d <= 3)
        })
    }) else {
        return 0;
    };
    let component = |y: Yields| match source {
        FlightTourismSource::Culture => y.culture,
        FlightTourismSource::Faith => y.faith,
    };
    component(crate::query::flight_plot_yields(rules, game, city, plot)).max(0)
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
/// Recurring Tourism's rival-specific trade modifier. Bakuhan cancels the
/// ordinary route bonus, preserving merchant and policy bonuses. Direct concert
/// and project grants intentionally bypass this recurring-source calculation.
fn trade_tourism_percent(rules: &Ruleset, game: &Game, actor: PlayerId, target: PlayerId) -> i32 {
    let Some(player) = game.players.get(actor) else {
        return 0;
    };
    if !game.trade_routes.iter().any(|(_, route)| {
        route.owner == actor
            && game
                .cities
                .get(route.destination)
                .is_some_and(|city| city.owner == target)
    }) {
        return 0;
    }
    use crate::civilization::traits::{Trait, has};
    let base = if has(rules, player, Trait::Bakuhan) {
        0
    } else {
        25
    };
    base + empire_bonus(game, actor, EmpireBonusKind::TradeTourism)
        + policy_tourism_percent(
            rules,
            game,
            actor,
            crate::ordinary_content::TourismSource::TradePartners,
        )
}
fn policy_tourism_percent(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    source: crate::ordinary_content::TourismSource,
) -> i32 {
    crate::ordinary_content::active_policy_effects(rules, game, actor)
        .filter_map(|effect| match effect {
            crate::ordinary_content::PolicyEffect::Tourism(kind, percent) if *kind == source => {
                Some(*percent)
            }
            _ => None,
        })
        .sum()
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
    let mut religious_percent = 100;
    if p.religion.is_some() && p.religion != majority_religion(game, target) {
        religious_percent -= 50;
    }
    if q.civics.contains("the_enlightenment")
        && !game
            .world
            .wonders
            .get("cristo_redentor")
            .is_some_and(|&c| owned(game, actor, c))
    {
        religious_percent -= 50;
    }
    let mut percent = 100 + government_tourism_percent(&p.government, &q.government);
    // Permission is directional: the destination must open its borders to the source.
    if crate::diplomacy::has_open_borders(rules, game, target, actor) {
        percent += 25;
    }
    percent += trade_tourism_percent(rules, game, actor, target);
    let percent = i64::from(percent.max(0));
    let religious = sources.religious * i64::from(religious_percent.max(0)) / 100;
    ((sources.secular + religious) * percent / 100).max(0) + adjacency * percent / 100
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

/// Art has a ten-turn placement lock; artifacts must leave a full museum.
pub fn work_move_allowed(game: &Game, work: u32) -> bool {
    if game.systems.culture.destroyed_works.contains(&work) {
        return false;
    }
    let Some(w) = game.systems.culture.works.get(work as usize) else {
        return false;
    };
    match w.kind {
        WorkKind::Art(_) => game
            .systems
            .culture
            .work_created_turn
            .get(&work)
            .is_none_or(|&placed| game.turn.saturating_sub(placed) >= 10),
        WorkKind::Artifact => {
            // Reserve artifacts have no physical museum whose fullness can gate movement.
            if matches!(w.location, WorkLocation::Reserve { .. }) { return true; }
            game.systems
                .culture
                .works
                .iter()
                .enumerate()
                .filter(|(i, w2)| {
                    !game.systems.culture.destroyed_works.contains(&(*i as u32))
                        && w2.location.city() == w.location.city()
                        && w2.location.building() == w.location.building()
                })
                .count()
                == slots(game, w.location.city().unwrap())
                    .iter()
                    .filter(|s| Some(s.building.as_str()) == w.location.building())
                    .count()
        }
        _ => true,
    }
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
