use super::*;
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::model::LeaderKind;
use crate::ordinary_content::{WonderEffect, WonderGrant};

#[cfg(test)]
mod tests;

pub fn has_belief(game: &Game, religion: ReligionId, belief: BeliefId) -> bool {
    has(game, religion, belief)
}
pub fn force_majority(game: &mut Game, city: CityId, religion: ReligionId) {
    force_majority_from(game, city, religion, None, ConversionSource::Passive);
}
fn force_majority_from(
    game: &mut Game,
    city: CityId,
    religion: ReligionId,
    actor: Option<PlayerId>,
    source: ConversionSource,
) {
    if game.cities.contains(city) && game.world.religions.contains(religion) {
        initialize_population(game, city);
        let secular = game.systems.religion.secular_pressure[&city];
        pressure_by(
            game,
            city,
            religion,
            secular.saturating_mul(2).saturating_add(1000),
            100,
            actor,
            source,
        );
    }
}
/// Attributable forced ability conversion; this is not a Spread action.
pub fn force_majority_by(game: &mut Game, actor: PlayerId, city: CityId, religion: ReligionId) {
    force_majority_from(game, city, religion, Some(actor), ConversionSource::Ability);
}

pub(crate) fn religious_rock_pressure(game: &mut Game, actor: PlayerId, city: CityId) {
    let Some(religion) = game.players.get(actor).and_then(|player| player.religion) else {
        return;
    };
    let Some(state) = game.cities.get(city) else {
        return;
    };
    if state.population == 0
        || majority(state) == Some(religion)
        || !game
            .world
            .religions
            .get(religion)
            .is_some_and(|faith| faith.founder == actor)
    {
        return;
    }
    initialize_population(game, city);
    let state = game.cities.get(city).unwrap();
    let secular = game.systems.religion.secular_pressure[&city];
    let max_additional = i64::MAX - pressure_raw(state, religion).max(0);
    let raw = pressure_needed_for_majority(state, Some(religion), secular)
        .min(i128::from(max_additional)) as i64;
    settle_stock_passive_pressure(game, city, religion, raw);
}
pub fn production_bonus(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    production: &Production,
) -> i32 {
    let Some(state) = game.cities.get(city) else {
        return 0;
    };
    let Some(key) = game
        .players
        .get(state.owner)
        .and_then(|player| player.pantheon)
    else {
        return 0;
    };
    let installed = rules.beliefs.get(key).map_or(&[][..], |belief| {
        belief.item_production_modifiers.as_slice()
    });
    let modifiers = if installed.is_empty() {
        let Some(stock) = beliefs::stock_pantheon_production_modifier(key) else {
            return 0;
        };
        std::slice::from_ref(stock)
    } else {
        installed
    };
    // Pantheon production historically assigns Ancient to installed wonders without research prerequisites.
    let facts = crate::modifier::CityModifierFacts::new(rules, game, city, state.owner);
    modifiers
        .iter()
        .filter_map(|modifier| facts.percent(modifier, None, production, Some(Era::Ancient)))
        .map(i64::from)
        .sum::<i64>()
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}
/// Territorial beliefs use the military unit's current plot, including an aircraft's
/// base or patrol position. Defender of the Faith uses ordinary friendly territory.
pub fn military_strength_bonus(rules: &Ruleset, game: &Game, unit: &Unit) -> i32 {
    use crate::rules::UnitClass;

    if !rules.units.get(unit.kind).is_some_and(|def| {
        !matches!(
            def.class,
            UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
        )
    }) {
        return 0;
    }
    let Some(religion) = effective_religion(game, unit.owner) else {
        return 0;
    };
    let Some(plot) = game.board.get(unit.plot) else {
        return 0;
    };
    let Some(owner) = plot.owner else {
        return 0;
    };
    let strength = if owner != unit.owner && has(game, religion, BeliefId::Crusade) {
        10
    } else if has(game, religion, BeliefId::DefenderOfTheFaith)
        && crate::territory::from_game(game, unit.owner, Some(owner)).is_friendly()
    {
        5
    } else {
        return 0;
    };
    let qualifies = |id| {
        game.cities.get(id).is_some_and(|city| {
            city.owner == owner
                && city.territory.contains(&unit.plot)
                && majority(city) == Some(religion)
        })
    };
    // Older territory can overlap. Explicit site links identify which city owns the site.
    let linked_city = plot.city.or_else(|| {
        plot.district
            .and_then(|id| game.districts.get(id))
            .map(|district| district.city)
    });
    if linked_city.map_or_else(
        || {
            game.players
                .get(owner)
                .is_some_and(|player| player.cities.iter().copied().any(qualifies))
        },
        qualifies,
    ) {
        strength
    } else {
        0
    }
}
pub fn movement_ignores_terrain(game: &Game, unit: &Unit) -> bool {
    unit.religion.is_some_and(|r| {
        has(game, r, BeliefId::MissionaryZeal) && effective_religion(game, unit.owner) == Some(r)
    }) && matches!(
        unit.kind,
        UnitKind::Apostle | UnitKind::Missionary | UnitKind::Inquisitor | UnitKind::Guru
    )
}
fn nearby_districts(game: &Game, plot: PlotId) -> impl Iterator<Item = &District> {
    let mut neighbors = [PlotId(0); 6];
    let count = game.board.neighbors_into(plot, &mut neighbors).len();
    // Snapshot validation checks both directions of the live plot–district link.
    std::iter::once(plot)
        .chain(neighbors.into_iter().take(count))
        .filter_map(move |plot| game.districts.get(game.board.get(plot)?.district?))
}

fn nearby_operating_holy_sites<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    plot: PlotId,
) -> impl Iterator<Item = &'a District> {
    nearby_districts(game, plot).filter(move |d| {
        crate::production::district_operational(d)
            && district_is(rules, d.kind, DistrictKind::HolySite)
    })
}

/// Raw Faith from intact installed buildings, in hundredths.
fn intact_building_faith(rules: &Ruleset, district: &District) -> i32 {
    district
        .buildings
        .unpillaged()
        .filter_map(|key| rules.buildings.get(key))
        .map(|building| building.yields.faith)
        .fold(0, i32::saturating_add)
}

fn has_god_of_healing(game: &Game, owner: PlayerId) -> bool {
    beliefs::pantheon(game, owner, BeliefId::GodOfHealing)
}

pub fn healing_bonus(rules: &Ruleset, game: &Game, unit: &Unit) -> i32 {
    let holy_sites = || nearby_operating_holy_sites(rules, game, unit.plot);
    let god = has_god_of_healing(game, unit.owner)
        && holy_sites().any(|d| {
            game.cities
                .get(d.city)
                .is_some_and(|c| c.owner == unit.owner)
        });
    let waters = unit.religion.is_some_and(|r| {
        has(game, r, BeliefId::HolyWaters)
            && effective_religion(game, unit.owner) == Some(r)
            && holy_sites().any(|d| {
                game.cities
                    .get(d.city)
                    .is_some_and(|c| majority(c) == Some(r))
            })
    });
    let chaplain = (unit.religion.is_none() || unit.kind == UnitKind::WarriorMonk)
        && nearby_chaplains(game, unit.owner, unit.plot)
            .next()
            .is_some();
    i32::from(god) * 30 + i32::from(waters) * 10 + i32::from(chaplain) * 20
}

fn nearby_chaplains(game: &Game, owner: PlayerId, plot: PlotId) -> impl Iterator<Item = &Unit> {
    game.units
        .iter()
        .map(|(_, source)| source)
        .filter(move |u| {
            u.owner == owner
                && u.promotions.contains_id(PromotionId::Chaplain)
                && near(game, u.plot, plot, 1)
        })
}

pub(crate) fn ordinary_round_healing_bonus(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    plot: PlotId,
) -> i64 {
    let god = has_god_of_healing(game, owner)
        && nearby_operating_holy_sites(rules, game, plot)
            .next()
            .is_some();
    i64::from(god) * 30 + nearby_chaplains(game, owner, plot).count() as i64 * 20
}

pub fn on_military_kill(rules: &Ruleset, game: &mut Game, winner: &Unit, loser: &Unit) {
    if beliefs::pantheon(game, winner.owner, BeliefId::GodOfWar)
        && game.bookkeeping.any_matching_district_plot(
            game,
            None,
            crate::model::bookkeeping::DistrictMembership::Placed,
            |kind| district_is(rules, kind, DistrictKind::HolySite),
            |plot| near(game, plot, loser.plot, 8),
        )
    {
        let strength = rules
            .units
            .get(loser.kind)
            .filter(|d| {
                !matches!(
                    d.class,
                    crate::rules::UnitClass::Civilian
                        | crate::rules::UnitClass::Religious
                        | crate::rules::UnitClass::Support
                )
            })
            .map_or(0, |d| d.melee);
        let reward = Yields {
            faith: strength.saturating_mul(50),
            ..Yields::ZERO
        }
        .scale_percent(crate::environment::speed_percent(game) as i32);
        game.players
            .get_mut(winner.owner)
            .unwrap()
            .add_generated_faith(reward.faith);
    }
    if winner.kind == UnitKind::WarriorMonk
        && winner.promotions.contains_id(PromotionId::Disciples)
        && game
            .players
            .get(loser.owner)
            .is_some_and(|p| p.kind != PlayerKind::Barbarian)
        && let Some(r) = winner.religion
    {
        let cities: Vec<_> = game
            .cities
            .iter()
            .filter(|(_, c)| near(game, c.plot, loser.plot, 10))
            .map(|(id, _)| id)
            .collect();
        for c in cities {
            add_pressure_by(game, winner.owner, c, r, 250);
        }
    }
}
pub fn on_barbarian_camp_cleared(game: &mut Game, actor: PlayerId, unit: UnitId) {
    if beliefs::pantheon(game, actor, BeliefId::InitiationRites) {
        let reward = Yields {
            faith: 5000,
            ..Yields::ZERO
        }
        .scale_percent(crate::environment::speed_percent(game) as i32);
        game.players
            .get_mut(actor)
            .unwrap()
            .add_generated_faith(reward.faith);
        if let Some(u) = game.units.get_mut(unit) {
            u.hp = 100;
        }
    }
}
pub fn on_city_founded(game: &mut Game, city: CityId) {
    let Some(c) = game.cities.get(city) else {
        return;
    };
    let owner = c.owner;
    {
        initialize_founding_population(game, city);
    }
    let mut counts = BTreeMap::new();
    for (_, c) in game.cities.iter().filter(|(_, c)| c.owner == owner) {
        if let Some(r) = majority(c) {
            *counts.entry(r).or_insert(0usize) += 1;
        }
    }
    let total = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == owner)
        .count()
        .saturating_sub(1);
    if let Some((&r, _)) = counts.iter().find(|(_, n)| **n > total / 2)
        && has(game, r, BeliefId::ReligiousColonization)
    {
        force_majority(game, city, r);
    }
}

pub(crate) fn initialize_founding_population(game: &mut Game, city: CityId) {
    initialize_population(game, city);
    crate::systems::retest_after_city_religion_placement(game, city);
}

pub(crate) fn founding_religion(game: &Game, actor: PlayerId) -> Option<ReligionId> {
    empire_majority(game, actor)
        .filter(|&religion| has(game, religion, BeliefId::ReligiousColonization))
}

pub(crate) fn apply_founding_religion(game: &mut Game, city: CityId, religion: ReligionId) {
    if !game.world.religions.contains(religion) {
        return;
    }
    initialize_population(game, city);
    let state = game.cities.get(city).unwrap();
    let secular = game.systems.religion.secular_pressure[&city];
    let needed = pressure_needed_for_majority(state, Some(religion), secular);
    let max_additional = i64::MAX - pressure_raw(state, religion).max(0);
    let raw = (2 * needed).min(i128::from(max_additional)) as i64;
    settle_stock_passive_pressure(game, city, religion, raw);
}

pub fn on_envoys_added(game: &mut Game, actor: PlayerId, city_state: PlayerId, count: u32) {
    if let Some(r) = effective_religion(game, actor)
        && has(game, r, BeliefId::PapalPrimacy)
    {
        let cities: Vec<_> = game
            .cities
            .iter()
            .filter(|(_, c)| c.owner == city_state)
            .map(|(id, _)| id)
            .collect();
        for c in cities {
            add_pressure_by(game, actor, c, r, (count as i32).saturating_mul(200));
        }
    }
}
pub(super) fn initialize_population(game: &mut Game, city: CityId) {
    let state = game.cities.get(city).unwrap();
    let pop = state.population;
    initialize_city_religion_status(game, city, majority(state));
    game.systems
        .religion
        .secular_pressure
        .entry(city)
        .or_insert_with(|| population_secular_pressure(pop));
    game.systems.religion.population.entry(city).or_insert(pop);
}
pub fn on_population_changed(game: &mut Game, city: CityId, old: u32) {
    let Some(c) = game.cities.get(city) else {
        return;
    };
    let pop = c.population;
    if pop == old {
        return;
    }
    let owner = c.owner;
    let religion = majority_at_population(c, old);
    initialize_city_religion_status(game, city, religion);
    game.systems
        .religion
        .secular_pressure
        .entry(city)
        .or_insert_with(|| population_secular_pressure(old));
    if pop > old {
        let amount = population_secular_pressure(pop - old);
        if let Some(r) = religion {
            let city = game.cities.get_mut(city).unwrap();
            let raw = pressure_raw(city, r);
            set_pressure_raw(city, r, raw + i64::from(amount) * PRESSURE_SCALE);
        } else {
            let value = game
                .systems
                .religion
                .secular_pressure
                .get_mut(&city)
                .unwrap();
            *value = value.saturating_add(amount);
        }
    }
    game.systems.religion.population.insert(city, pop);
    let secular = game.systems.religion.secular_pressure[&city];
    recompute_city_followers_from_population(game, city, secular, religion, old);
    notify_majority_changed(game, city, religion);
    if pop > old {
        crate::research_boosts::mark(game, owner, crate::research_boosts::Source::Population);
    }
}
pub fn loyalty_bonus(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(r) = game.players.get(c.owner).and_then(|p| p.religion) else {
        return 0;
    };
    if majority(c) == Some(r) { 3 } else { -3 }
}
/// Completion rewards. The construction boundary owns exactly-once delivery.
/// Culture-bomb completed Holy Sites with Warrior Monks through shared ownership rules.
pub fn district_completed(rules: &Ruleset, game: &mut Game, city: CityId, district: DistrictId) {
    district_completed_with_reports(rules, game, city, district);
}

pub(crate) fn district_completed_with_reports(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    district: DistrictId,
) -> Vec<String> {
    let Some(c) = game.cities.get(city) else {
        return Vec::new();
    };
    let owner = c.owner;
    let Some(d) = game.districts.get(district) else {
        return Vec::new();
    };
    if d.city != city || !crate::production::district_completed(d) {
        return Vec::new();
    }
    let plot = d.plot;
    // This is a leader ability: Kongo under Nzinga Mbande receives no reward.
    // Snapshot the local faith now; blocked deployment must not adopt a later faith.
    if game.players.get(owner).is_some_and(|p| {
        crate::civilization::traits::has(
            rules,
            p,
            crate::civilization::traits::Trait::ReligiousConvert,
        )
    }) && (district_is(rules, d.kind, DistrictKind::Mbanza)
        || district_is(rules, d.kind, DistrictKind::TheaterSquare))
        && let Some(religion) = majority(c).filter(|id| game.world.religions.contains(*id))
    {
        game.systems
            .religion
            .pending_unit_grants
            .push(PendingReligiousUnit {
                owner,
                city,
                kind: UnitKind::Apostle,
                count: 1,
                religion: Some(religion),
            });
        grant_pending_units(rules, game);
    }
    let Some(d) = game.districts.get(district) else {
        return Vec::new();
    };
    if !district_is(rules, d.kind, DistrictKind::HolySite)
        || !(follower_belief_active(rules, game, city, BeliefId::WarriorMonks)
            || (rules.beliefs.contains_key(BeliefId::WarriorMonks)
                && effective_religion(game, owner)
                    .is_some_and(|r| has(game, r, BeliefId::WarriorMonks))))
    {
        return Vec::new();
    }
    let plots: Vec<_> = game
        .board
        .neighbors(plot)
        .into_iter()
        .filter_map(|p| {
            let destination = game
                .cities
                .iter()
                .filter(|(_, c)| c.owner == owner && near(game, p, c.plot, 3))
                .min_by_key(|(id, c)| (game.board.distance(p, c.plot).unwrap_or(u32::MAX), *id))
                .map(|(id, _)| id)?;
            Some((p, destination))
        })
        .collect();
    crate::civilization::complete::culture_bomb_plots(rules, game, owner, plots, true)
}
/// Public pressure addition, used by civilization and city-state abilities.
pub fn add_pressure(game: &mut Game, city: CityId, religion: ReligionId, amount: i32) {
    if game.cities.contains(city) && game.world.religions.contains(religion) && amount >= 0 {
        pressure(game, city, religion, amount, 0);
    }
}
/// Pressure from a known action owner, preserving religion/actor independence.
pub fn add_pressure_by(
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    religion: ReligionId,
    amount: i32,
) {
    if game.players.contains(actor)
        && game.cities.contains(city)
        && game.world.religions.contains(religion)
        && amount >= 0
    {
        pressure_by(
            game,
            city,
            religion,
            amount,
            0,
            Some(actor),
            ConversionSource::Ability,
        );
    }
}

pub(super) fn theological_defeat_pressure(
    game: &mut Game,
    center: PlotId,
    winner: &TheologicalCombatant,
    loser: &TheologicalCombatant,
) {
    use crate::diplomacy::{GovernorKind, Promotion, governor_has};

    const PRESSURE: i32 = 250;
    let cities: Vec<_> = game
        .cities
        .iter()
        .filter(|(_, city)| near(game, city.plot, center, 6))
        .map(|(id, _)| id)
        .collect();
    let suppress_loss = has(game, loser.religion, BeliefId::MonasticIsolation);
    for city in cities {
        let state = game.cities.get(city).unwrap();
        let founded = game.players.get(state.owner).and_then(|p| p.religion);
        let protected = governor_has(
            game,
            city,
            GovernorKind::Moksha,
            Some(Promotion::CitadelOfGod),
        );
        if !suppress_loss
            && !(protected && founded == Some(loser.religion))
            && pressure_raw(state, loser.religion) > 0
        {
            initialize_population(game, city);
            let before = game.cities.get(city).and_then(majority);
            let secular = game.systems.religion.secular_pressure[&city];
            let state = game.cities.get_mut(city).unwrap();
            subtract_pressure(state, loser.religion, PRESSURE);
            recompute_city_followers(game, city, secular, before);
            notify_majority_changed_by(
                game,
                city,
                before,
                Some(winner.owner),
                ConversionSource::TheologicalCombat,
            );
        }
        if !(protected && founded.is_some_and(|faith| faith != winner.religion)) {
            pressure_by(
                game,
                city,
                winner.religion,
                PRESSURE,
                0,
                None,
                ConversionSource::TheologicalCombat,
            );
        }
    }
}

pub(super) enum TheologyRole {
    Attacker,
    Defender,
}

pub(super) fn tactical_strength(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    target: UnitId,
    role: TheologyRole,
) -> i32 {
    let u = game.units.get(id).unwrap();
    let enemy = game.units.get(target).unwrap();
    let defending = matches!(role, TheologyRole::Defender);
    let mut n = u
        .religion
        .map_or(0, |r| crate::congress::religious_combat_modifier(game, r));
    if defending {
        n += crate::tactics::fortification_bonus(rules, game, id)
            + holy_ground_strength(rules, game, u);
    }
    let support_site = if defending { u.plot } else { enemy.plot };
    let adjacent = game
        .units
        .iter()
        .filter(|(i, v)| {
            *i != id && {
                v.hp > 0
                    && v.religion == u.religion
                    && game.board.distance(v.plot, support_site) == Some(1)
            }
        })
        .count() as i32;
    let adjacency_multiplier = if defending {
        crate::tactics::support_multiplier(game, id)
            * crate::civilization::complete::flanking_multiplier(rules, game, id)
    } else {
        crate::tactics::flanking_multiplier(game, id)
            * crate::civilization::complete::flanking_multiplier(rules, game, id)
    };
    n += adjacent * 2 * adjacency_multiplier;
    n += movement_bonus(rules, game, u) * 5;
    if u.kind == UnitKind::Inquisitor
        && game
            .board
            .get(if defending { u.plot } else { enemy.plot })
            .is_some_and(|p| p.owner == Some(u.owner))
    {
        n += 35;
    }
    n
}

fn holy_ground_strength(rules: &Ruleset, game: &Game, unit: &Unit) -> i32 {
    let Some(religion) = unit.religion else {
        return 0;
    };
    let holy_city = game
        .world
        .religions
        .get(religion)
        .and_then(|faith| faith.holy_city);
    let territory = game
        .cities
        .iter()
        .find(|(_, city)| city.plot == unit.plot || city.territory.contains(&unit.plot))
        .filter(|(_, city)| majority(city) == Some(religion))
        .map_or(0, |(id, _)| if Some(id) == holy_city { 15 } else { 5 });

    // The stock combat lookup selects the Lavra. The strongest qualifying site
    // on or adjacent to the defender contributes once.
    let holy_site = nearby_districts(game, unit.plot)
        .filter(|site| {
            site.kind == DistrictKind::Lavra
                && game.cities.get(site.city).and_then(majority) == Some(religion)
        })
        .map(|site| {
            let district_faith = if site.pillaged {
                0
            } else {
                let base = rules
                    .districts
                    .get(site.kind)
                    .map_or(0, |def| def.base_yields.faith);
                base.saturating_add(
                    crate::query::placed_district_adjacency(rules, game, site).faith,
                )
            };
            district_faith
                .saturating_add(intact_building_faith(rules, site))
                .max(0)
        })
        .max()
        .unwrap_or_default()
        / 100;
    territory + holy_site
}

pub fn on_unit_moved(rules: &Ruleset, game: &mut Game) {
    super::promotions::refresh_pilgrims(rules, game);
}

pub(crate) fn unit_passed_through(game: &mut Game, unit: UnitId, plot: PlotId) {
    super::promotions::visit_pilgrim_waypoint(game, unit, plot);
}

pub fn religion_limit(game: &Game) -> usize {
    game.max_religions
        .unwrap_or_else(|| game.map_size.religion_limit()) as usize
}
/// Founded faith normally; Mvemba receives all beliefs of the empire's majority faith.
pub fn effective_religion(game: &Game, actor: PlayerId) -> Option<ReligionId> {
    let p = game.players.get(actor)?;
    if p.religion.is_some() {
        return p.religion;
    }
    if p.leader != Some(LeaderKind::MvembaANzinga) {
        return None;
    }
    let mut counts = BTreeMap::new();
    let mut total = 0;
    for (_, c) in game.cities.iter().filter(|(_, c)| c.owner == actor) {
        total += 1;
        if let Some(r) = majority(c) {
            *counts.entry(r).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .find_map(|(r, n)| (n > total / 2).then_some(r))
}
/// Free apostles use the same pending promotion contract as purchased apostles.
pub fn unit_created(rules: &Ruleset, game: &mut Game, unit: UnitId, city: CityId) {
    unit_acquired_at_city(
        rules,
        game,
        unit,
        city,
        crate::modifier::UnitAcquisitionSource::Grant,
    );
}

pub(crate) fn unit_acquired_at_city(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
    city: CityId,
    source: crate::modifier::UnitAcquisitionSource,
) {
    let Some(u) = game.units.get(unit) else {
        return;
    };
    let actor = u.owner;
    let kind = u.kind.clone();
    if !matches!(
        kind,
        UnitKind::Apostle
            | UnitKind::Missionary
            | UnitKind::Inquisitor
            | UnitKind::Guru
            | UnitKind::WarriorMonk
    ) || !game.systems.religion.initialized_units.insert(unit)
    {
        return;
    }
    let religion = game
        .cities
        .get(city)
        .and_then(majority)
        .or_else(|| effective_religion(game, actor));
    let policy_charges = crate::ordinary_content::acquired_unit_charges(
        rules,
        game,
        actor,
        kind,
        source,
        crate::ordinary_content::UnitChargeType::Religious,
    );
    let policy_charges = if matches!(
        kind,
        UnitKind::Apostle | UnitKind::Missionary | UnitKind::Inquisitor | UnitKind::Guru
    ) {
        policy_charges.saturating_sub(crate::environment::unit_charge_bonus(game, actor, kind))
    } else {
        0
    };
    let bonus = policy_charges
        + if matches!(kind, UnitKind::Apostle | UnitKind::Missionary) {
            u32::from(building(rules, game, city, BuildingKind::Mosque))
                + crate::ordinary_content::wonder_effects(rules, game, actor)
                    .filter_map(|(_, _, effect)| match effect {
                        WonderEffect::SpreadCharges(amount) => Some(*amount),
                        _ => None,
                    })
                    .sum::<u32>()
        } else {
            0
        };
    let u = game.units.get_mut(unit).unwrap();
    if u.religion.is_none() {
        u.religion = religion;
    }
    if u.religious_strength == 0 {
        u.religious_strength = match kind {
            UnitKind::Apostle => 110,
            UnitKind::Missionary => 100,
            UnitKind::Inquisitor => rules
                .units
                .get(UnitKind::Inquisitor)
                .map_or(75, |def| def.melee),

            UnitKind::Guru => 90,
            _ => 0,
        };
    }
    u.charges = u.charges.saturating_add(bonus);
    if kind == UnitKind::Apostle {
        let extra = crate::diplomacy::religious_extra_promotions(game, city, UnitKind::Apostle);
        game.systems.religion.extra_promotions.insert(unit, extra);
        super::promotions::offer(rules, game, actor, unit);
    }
}

/// Prune sidecars after razing cities or removing units through another domain.
pub fn reconcile(game: &mut Game) {
    reconcile_full(game);
}

pub(crate) fn reconcile_full(game: &mut Game) -> bool {
    let cities = &game.cities;
    let units = &game.units;
    for (_, r) in game.world.religions.iter_mut() {
        if r.holy_city.is_some_and(|c| !cities.contains(c)) {
            r.holy_city = None;
        }
    }
    let r = &mut game.systems.religion;
    r.dar_e_mehr_since.retain(|&c, _| cities.contains(c));
    r.surviving_dar_e_mehr.retain(|&c| cities.contains(c));
    r.secular_pressure.retain(|&c, _| cities.contains(c));
    r.population.retain(|&c, _| cities.contains(c));
    r.fractional_pressure.retain(|&c, _| cities.contains(c));
    r.city_pressure_remainder.retain(|&c, _| cities.contains(c));
    r.promotion_choices.retain(|&u, _| units.contains(u));
    r.extra_promotions.retain(|&u, _| units.contains(u));
    r.initialized_units.retain(|&u| units.contains(u));
    r.indulgence_cities
        .retain(|&(u, c)| units.contains(u) && cities.contains(c));
    let mut updates = PopulationUpdates::default();
    for (id, city) in cities.iter() {
        updates.check(r, id, city);
    }
    updates.apply(game)
}

/// The caller owns an exclusive decision session and clears tracking on exit.
/// The first pass validates raw and loaded state. Subsequent unit removals
/// clear their sidecars at `unit_removed`, including delayed owner-slot removal.
pub(crate) fn reconcile_session(game: &mut Game) -> bool {
    let Some(mut touched) = game.cities.take_secondary_changes() else {
        return reconcile_full(game);
    };
    if touched.is_empty() {
        return false;
    }
    touched.sort_unstable();
    touched.dedup();
    let mut updates = PopulationUpdates::default();
    for id in touched {
        let Some(city) = game.cities.get(id) else {
            // City removal can invalidate pressure remainders and holy-city references.
            return reconcile_full(game);
        };
        updates.check(&game.systems.religion, id, city);
    }
    updates.apply(game)
}

/// Sample every dirty population before firing the first transition, then
/// finish legacy initialization in a separate pass.
#[derive(Default)]
struct PopulationUpdates {
    changed: Vec<(CityId, u32)>,
    uninitialized: Vec<CityId>,
}

impl PopulationUpdates {
    fn check(&mut self, religion: &State, id: CityId, city: &City) {
        match religion.population.get(&id).copied() {
            Some(old) if old != city.population => self.changed.push((id, old)),
            Some(_)
                if city.religion_status.is_some()
                    && religion.secular_pressure.contains_key(&id) => {}
            _ => self.uninitialized.push(id),
        }
    }

    fn apply(self, game: &mut Game) -> bool {
        let follower_counts_change = !self.changed.is_empty() && !game.world.religions.is_empty();
        for (id, old) in self.changed {
            on_population_changed(game, id, old);
        }
        for id in self.uninitialized {
            initialize_population(game, id);
        }
        follower_counts_change
    }
}
pub(super) fn friendly_religious(
    game: &Game,
    actor: PlayerId,
    owner: PlayerId,
    kind: UnitKind,
) -> bool {
    religious_kind(kind)
        && (owner == actor
            || game
                .diplomacy
                .relation(actor, owner)
                .is_some_and(|r| r.alliance))
}
/// Preserve this worship building when a disaster pillages its surrounding district.
pub fn on_natural_disaster_district_pillaged(game: &mut Game, district: DistrictId) {
    if let Some(d) = game.districts.get(district)
        && crate::production::district_operational(d)
        && d.building_operational(BuildingKind::DarEMehr)
    {
        game.systems.religion.surviving_dar_e_mehr.insert(d.city);
    }
}
/// Military pillaging can destroy the building that survived a prior disaster.
pub fn on_military_district_pillaged(game: &mut Game, district: DistrictId) {
    if let Some(d) = game.districts.get(district) {
        game.systems.religion.surviving_dar_e_mehr.remove(&d.city);
    }
}
pub fn movement_bonus(rules: &Ruleset, game: &Game, unit: &Unit) -> i32 {
    if !matches!(
        unit.kind,
        UnitKind::Apostle | UnitKind::Missionary | UnitKind::Guru | UnitKind::Inquisitor
    ) || !game.units.iter().any(|(_, other)| {
        other.owner == unit.owner
            && other.kind == UnitKind::Guru
            && other.plot != unit.plot
            && near(game, other.plot, unit.plot, 1)
    }) {
        return 0;
    }
    crate::ordinary_content::wonder_effects(rules, game, unit.owner)
        .filter_map(|(_, _, effect)| match effect {
            WonderEffect::GuruProximityMovement(amount) => Some(*amount),
            _ => None,
        })
        .sum()
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingReligiousUnit {
    pub owner: PlayerId,
    pub city: CityId,
    pub kind: UnitKind,
    pub count: u32,
    /// Completion-time faith for district gifts; None keeps wonder deployment semantics.
    #[serde(default)]
    pub religion: Option<ReligionId>,
}
pub fn wonder_completed(rules: &Ruleset, game: &mut Game, city: CityId, key: WonderKind) {
    let Some(c) = game.cities.get(city) else {
        return;
    };
    let actor = c.owner;
    let Some(wonder) = rules.wonders.get(key) else {
        return;
    };
    let mut spread_charges = 0u32;
    let mut refresh_martyr = false;
    for effect in &wonder.effects {
        match *effect {
            WonderEffect::SpreadCharges(amount) => {
                spread_charges = spread_charges.saturating_add(amount);
            }
            WonderEffect::ApostleMartyrPromotion => refresh_martyr = true,
            _ => {}
        }
    }
    let queued = wonder.grants.iter().filter_map(|grant| {
        if let WonderGrant::QueuedReligiousUnit(kind, count) = grant {
            Some(PendingReligiousUnit {
                owner: actor,
                city,
                kind: kind.clone(),
                count: *count,
                religion: None,
            })
        } else {
            None
        }
    });
    if spread_charges == 0 && !refresh_martyr && queued.clone().next().is_none() {
        return;
    }
    if !game.systems.religion.wonder_rewards.insert(key.into()) {
        return;
    }
    if spread_charges > 0 {
        for (_, u) in game.units.iter_mut().filter(|(_, u)| {
            u.owner == actor && matches!(u.kind, UnitKind::Apostle | UnitKind::Missionary)
        }) {
            u.charges = u.charges.saturating_add(spread_charges);
        }
    }
    let pending = &mut game.systems.religion.pending_unit_grants;
    let previous = pending.len();
    pending.extend(queued);
    if pending.len() != previous {
        grant_pending_units(rules, game);
    }
    if refresh_martyr {
        super::promotions::refresh_pilgrims(rules, game);
    }
}
pub(super) fn grant_pending_units(rules: &Ruleset, game: &mut Game) {
    let pending = std::mem::take(&mut game.systems.religion.pending_unit_grants);
    for mut reward in pending {
        if game
            .cities
            .get(reward.city)
            .is_none_or(|c| c.owner != reward.owner)
        {
            if let Some(city) = game
                .players
                .get(reward.owner)
                .and_then(|p| p.capital)
                .filter(|c| game.cities.get(*c).is_some_and(|c| c.owner == reward.owner))
                .or_else(|| {
                    game.cities
                        .iter()
                        .find(|(_, c)| c.owner == reward.owner)
                        .map(|(id, _)| id)
                })
            {
                reward.city = city;
            } else {
                game.systems.religion.pending_unit_grants.push(reward);
                continue;
            }
        }
        while reward.count > 0 {
            let Some(plot) = crate::query::deployment_plot(rules, game, reward.city, reward.kind)
            else {
                break;
            };
            let id = crate::engine::create_unit_in_city(
                rules,
                game,
                reward.owner,
                reward.kind,
                plot,
                reward.city,
            );
            // The shared constructor initializes charges and offers promotion choices once.
            // Those steps depend on owner/source city, not the unit's faith. Restore a
            // district gift's captured faith before any subsequent gameplay can run.
            if let Some(religion) = reward.religion {
                game.units.get_mut(id).unwrap().religion = Some(religion);
            }
            reward.count -= 1;
        }
        if reward.count > 0 {
            game.systems.religion.pending_unit_grants.push(reward);
        }
    }
}
fn holy_site_healing(rules: &Ruleset, game: &Game, unit: &Unit, round_close: bool) -> i32 {
    nearby_districts(game, unit.plot)
        .filter(|district| {
            district_is(rules, district.kind, DistrictKind::HolySite)
                && crate::production::district_completed(district)
                && (round_close || !district.pillaged)
                && game
                    .cities
                    .get(district.city)
                    .is_some_and(|city| city.owner == unit.owner)
        })
        .map(|district| {
            let age = if !round_close && district.buildings.is_unpillaged(BuildingKind::DarEMehr) {
                game.systems
                    .religion
                    .dar_e_mehr_since
                    .get(&district.city)
                    .map_or(0, |era| (game.world.era as i32 - *era as i32).max(0) * 100)
            } else {
                0
            };
            let mut faith =
                crate::query::district_adjacency(rules, game, district.plot, district.kind).faith;
            if round_close && !district.pillaged {
                faith = faith.saturating_add(
                    rules
                        .districts
                        .get(district.kind)
                        .map_or(0, |def| def.base_yields.faith),
                );
            }
            let faith = faith
                .saturating_add(intact_building_faith(rules, district))
                .saturating_add(age)
                .max(0);
            if round_close {
                (faith / 100) * 3
            } else {
                faith.saturating_mul(3) / 100
            }
        })
        .max()
        .unwrap_or(0)
}

fn monastery_healing(game: &Game, unit: &Unit, allow_allied: bool) -> i32 {
    i32::from(game.board.get(unit.plot).is_some_and(|plot| {
        plot.owner.is_some_and(|owner| {
            owner == unit.owner
                || (allow_allied
                    && game
                        .diplomacy
                        .relation(unit.owner, owner)
                        .is_some_and(|relation| relation.alliance))
        }) && plot.improvement.as_ref().is_some_and(|improvement| {
            improvement.kind == ImprovementKind::Monastery && !improvement.pillaged
        })
    })) * 15
}

pub(crate) fn religious_round_healing_amount(rules: &Ruleset, game: &Game, unit: &Unit) -> i64 {
    let base = holy_site_healing(rules, game, unit, true).max(monastery_healing(game, unit, false));
    let waters = nearby_operating_holy_sites(rules, game, unit.plot)
        .filter_map(|district| majority(game.cities.get(district.city)?))
        .filter(|&religion| has(game, religion, BeliefId::HolyWaters))
        .count() as i64
        * 10;
    i64::from(base) + waters
}

/// Authored religious healing runs before the owner's movement and attack counters reset.
pub fn on_unit_turn(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let Some(u) = game.units.get(id) else { return };
    if !matches!(
        u.kind,
        UnitKind::Apostle | UnitKind::Missionary | UnitKind::Inquisitor | UnitKind::Guru
    ) || u.hp >= 100
    {
        return;
    }
    let not_attacked = u.activity != crate::model::UnitActivity::Attacked;
    let stationary = u.activity == crate::model::UnitActivity::Idle;
    let holy = if stationary && not_attacked {
        holy_site_healing(rules, game, u, false)
    } else {
        0
    };
    let monastery = i32::from(not_attacked) * monastery_healing(game, u, true);
    let bonuses = if not_attacked {
        healing_bonus(rules, game, u)
    } else {
        0
    };
    let heal = holy + monastery + bonuses + crate::geography::healing_bonus(game, id);
    let u = game.units.get_mut(id).unwrap();
    u.hp = (u.hp + heal).min(100);
}

/// The former city's Religion is restored only after the replacement's City Built check.
pub(crate) struct StockTransferReligion {
    copy: City,
    previous_followers: BTreeMap<ReligionId, u32>,
    secular_pressure: i32,
    previous_majority: Option<ReligionId>,
    conversion_during_war: Option<bool>,
    last_majority: Option<ReligionId>,
    fractional_pressure: Option<BTreeMap<ReligionId, i32>>,
    city_pressure_remainder: Option<BTreeMap<ReligionId, u32>>,
}

pub(crate) fn prepare_stock_transfer_religion(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    recipient: PlayerId,
) -> StockTransferReligion {
    initialize_population(game, city);
    let old = game.cities.get(city).unwrap();
    let previous_majority = majority(old);
    let mut staged = StockTransferReligion {
        copy: City {
            population: old.population,
            religious_pressure: old.religious_pressure.clone(),
            religious_pressure_order: old.religious_pressure_order.clone(),
            religious_pressure_subunits: old.religious_pressure_subunits.clone(),
            religion_followers: old.religion_followers.clone(),
            religion_status: old.religion_status.clone(),
            ..City::default()
        },
        previous_followers: BTreeMap::new(),
        secular_pressure: game.systems.religion.secular_pressure[&city],
        previous_majority,
        conversion_during_war: None,
        last_majority: None,
        fractional_pressure: None,
        city_pressure_remainder: None,
    };
    let adjacent = game.board.neighbors(old.plot);
    if old.population > 0
        && game.units.iter().any(|(_, unit)| {
            unit.hp > 0
                && adjacent.contains(&unit.plot)
                && rules
                    .units
                    .get(unit.kind)
                    .is_some_and(|unit| unit.converts_captured_city)
        })
    {
        let owner = old.owner;
        staged.conversion_during_war = Some(crate::systems::is_at_war(game, recipient, owner));
        let faith = empire_majority(game, recipient);
        let added = (2 * pressure_needed_for_majority(&staged.copy, faith, staged.secular_pressure))
            .min(i128::from(i64::MAX)) as i64;
        if let Some(faith) = faith {
            let raw = pressure_raw(&staged.copy, faith).saturating_add(added);
            set_pressure_raw(&mut staged.copy, faith, raw);
        } else {
            let raw =
                secular_pressure_raw(&staged.copy, staged.secular_pressure).saturating_add(added);
            staged.secular_pressure = set_secular_pressure_raw(&mut staged.copy, raw);
        }
        if staged.recompute(staged.copy.population) {
            // The snapshot signals through the former City Center, whose owner
            // still holds the city with its unmodified followers.
            crate::systems::retest_after_city_religion_changed(game, owner);
        }
    }
    staged
}

impl StockTransferReligion {
    pub(crate) fn begin_placement(&mut self, game: &mut Game, city: CityId) {
        let state = game.cities.get_mut(city).unwrap();
        state.population = 0;
        state.religious_pressure.clear();
        state.religious_pressure_order.clear();
        state.religious_pressure_subunits.clear();
        self.previous_followers = std::mem::take(&mut state.religion_followers);
        state.religion_status = Some(CityReligionStatus {
            secular_followers: Some(0),
            ..Default::default()
        });
        let religion = &mut game.systems.religion;
        religion.population.insert(city, 0);
        religion.secular_pressure.insert(city, 0);
        self.last_majority = religion.last_majority.remove(&city);
        self.fractional_pressure = religion.fractional_pressure.remove(&city);
        self.city_pressure_remainder = religion.city_pressure_remainder.remove(&city);
    }

    fn recompute(&mut self, population: u32) -> bool {
        let previous = majority_signal(&self.copy, majority(&self.copy), self.copy.population);
        self.copy.population = population;
        if recompute_with_secular(&mut self.copy, self.secular_pressure) {
            self.secular_pressure = 50;
        }
        let current = majority_signal(&self.copy, majority(&self.copy), population);
        if previous != current {
            if let Some(religion) = current.0 {
                self.copy
                    .religion_status
                    .as_mut()
                    .unwrap()
                    .initiated
                    .insert(religion);
            }
            true
        } else {
            false
        }
    }

    pub(crate) fn restore(
        mut self,
        game: &mut Game,
        city: CityId,
        conquest_population: Option<u32>,
    ) {
        let state = game.cities.get_mut(city).unwrap();
        let recipient = state.owner;
        let previous_population = self.copy.population;
        let population = conquest_population.unwrap_or(previous_population);
        let placement_population = std::mem::replace(&mut state.population, population);
        on_population_changed(game, city, placement_population);

        let changed = self.recompute(population);
        let state = game.cities.get_mut(city).unwrap();
        state.religious_pressure = self.copy.religious_pressure;
        state.religious_pressure_order = self.copy.religious_pressure_order;
        state.religious_pressure_subunits = self.copy.religious_pressure_subunits;
        state.religion_followers = self.copy.religion_followers;
        state.religion_status = self.copy.religion_status;
        let religion = &mut game.systems.religion;
        religion
            .secular_pressure
            .insert(city, self.secular_pressure);
        religion.population.insert(city, population);
        religion.last_majority.remove(&city);
        religion.fractional_pressure.remove(&city);
        religion.city_pressure_remainder.remove(&city);
        if let Some(last) = self.last_majority {
            religion.last_majority.insert(city, last);
        }
        if let Some(pressure) = self.fractional_pressure {
            religion.fractional_pressure.insert(city, pressure);
        }
        if let Some(remainder) = self.city_pressure_remainder {
            religion.city_pressure_remainder.insert(city, remainder);
        }

        crate::research_boosts::religion_city_followers_changed(
            game,
            city,
            previous_population,
            &self.previous_followers,
        );
        record_majority_transition(game, city, self.previous_majority);
        if changed {
            crate::systems::retest_after_city_religion_changed(game, recipient);
        }
        if let Some(during_war) = self.conversion_during_war {
            let source = if conquest_population.is_some() {
                ConversionSource::MilitaryCapture { during_war }
            } else {
                ConversionSource::Ability
            };
            notify_majority_changed_by(game, city, self.previous_majority, Some(recipient), source);
        } else {
            notify_majority_changed(game, city, self.previous_majority);
        }
    }
}

/// No-majority military conversion removes organized faith. It creates no
/// invented unit religion and leaves the ordinary secular pressure authority.
fn clear_city_religion(game: &mut Game, city: CityId) {
    if !game.cities.contains(city) {
        return;
    }
    initialize_population(game, city);
    let before = game.cities.get(city).and_then(majority);
    let c = game.cities.get_mut(city).unwrap();
    c.religious_pressure.clear();
    c.religious_pressure_subunits.clear();
    if let Some(status) = &mut c.religion_status {
        status.initiated.clear();
    }
    game.systems.religion.fractional_pressure.remove(&city);
    game.systems.religion.city_pressure_remainder.remove(&city);
    let secular = game.systems.religion.secular_pressure[&city];
    recompute_city_followers(game, city, secular, before);
}

/// Ephemeral military-conversion context captured before ownership/population changes.
/// It is not serialized and never becomes unit-faith provenance.
pub(crate) struct MilitaryCaptureConversion {
    actor: PlayerId,
    city: CityId,
    religion: Option<ReligionId>,
    before: Option<ReligionId>,
    during_war: bool,
}

/// Conversion follows the shared military capture kernel. Public GS descriptions
/// establish the war conversion moment, not an ordinary foreign-spread promise
/// violation on a now-owned city. Do not manufacture active-spread diplomacy.
pub(crate) fn apply_military_capture_conversion(
    game: &mut Game,
    context: MilitaryCaptureConversion,
) {
    let MilitaryCaptureConversion {
        actor,
        city,
        religion,
        before,
        during_war,
    } = context;
    let Some(religion) = religion else {
        clear_city_religion(game, city);
        return;
    };
    // Source carries pre-acquisition war facts; the common kernel owns all rewards.
    initialize_population(game, city);
    let secular = game.systems.religion.secular_pressure[&city];
    apply_pressure(
        game,
        city,
        religion,
        secular.saturating_mul(2).saturating_add(1000),
        100,
    );
    notify_majority_changed_by(
        game,
        city,
        before,
        Some(actor),
        ConversionSource::MilitaryCapture { during_war },
    );
}
