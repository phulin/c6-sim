//! Contextual civilization history rules.
use super::*;
use crate::model::CivilizationKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::research::{ResearchKey, membership::TechnologyId};

/// Research known before the first player decision, independent of city founding.
pub fn starting_technologies(r: &Ruleset, player: &Player) -> &'static [TechnologyId] {
    if has(r, player, Trait::Mana) {
        &[TechnologyId::Sailing, TechnologyId::Shipbuilding]
    } else {
        &[]
    }
}

/// Initial Eurekas are distinct from discoveries and do not require a city.
pub fn starting_technology_boosts(r: &Ruleset, player: &Player) -> &'static [TechnologyId] {
    if has(r, player, Trait::MediterraneanColonies) {
        &[TechnologyId::Writing]
    } else {
        &[]
    }
}

pub(crate) fn recurring_favor(r: &Ruleset, g: &Game, actor: PlayerId) -> i64 {
    let Some(p) = g.players.get(actor) else {
        return 0;
    };
    let mut favor = 0;
    if has(r, p, Trait::FoundingFathers) {
        favor += crate::ordinary_content::policy_slots(r, g, actor)
            .map_or(0, |slots| i64::from(slots[2].saturating_add(slots[3])));
    }
    if has(r, p, Trait::FourFacesPeace) {
        let tourism = crate::culture::tourism(r, g, actor);
        favor += i64::from(tourism / 10000);
    }
    favor
}

/// Kupe's pre-founding Science is recurring income, not an instant reward.
pub fn recurring_science(r: &Ruleset, g: &Game, actor: PlayerId) -> i32 {
    if g.players
        .get(actor)
        .is_some_and(|p| has(r, p, Trait::Kupe) && p.capital_identity.is_none())
    {
        200
    } else {
        0
    }
}

/// Kupe's pre-founding Culture shares the national recurring settlement boundary.
pub fn recurring_culture(r: &Ruleset, g: &Game, actor: PlayerId) -> i32 {
    recurring_science(r, g, actor)
}

/// Apply a concrete history event once at its engine boundary. Callers own event ordering.
pub fn on_event(r: &Ruleset, g: &mut Game, event: Event) -> Vec<String> {
    let mut log = Vec::new();
    match event {
        Event::CityFounded { actor, city } => {
            let Some(c) = g.cities.get(city).cloned() else {
                return log;
            };
            if let Some(tile) = g.board.get(c.plot) {
                let history = g
                    .systems
                    .civilization
                    .city_terrain
                    .entry(actor)
                    .or_default();
                if !history.contains(&tile.terrain) {
                    history.push(tile.terrain);
                }
            }
            if owns(r, g, actor, Trait::Kupe)
                && g.players
                    .get(actor)
                    .and_then(|p| p.capital_identity)
                    .is_some_and(|identity| {
                        identity.first_founded_plot == c.plot && identity.domination_city == city
                    })
            {
                spawn(r, g, actor, UnitKind::Builder, c.plot);
            }
            if owns(r, g, actor, Trait::IxMutalAjaw)
                && g.players
                    .get(actor)
                    .is_some_and(|p| p.capital != Some(city))
                && capital_distance(g, actor, c.plot).is_some_and(|d| d <= 6)
            {
                spawn(r, g, actor, UnitKind::Builder, c.plot);
            }
            if let Some(continent) = crate::geography::continent(g, c.plot) {
                let foreign =
                    Some(continent) != crate::geography::original_capital_continent(g, actor);
                if owns(r, g, actor, Trait::PaxBritannica)
                    && foreign
                    && g.systems
                        .civilization
                        .players
                        .entry(actor)
                        .or_default()
                        .settled_continents
                        .insert(continent.0)
                    && let Some(key) = best_unit(r, g, actor, UnitClass::Melee)
                {
                    let unit = spawn(r, g, actor, key, c.plot);
                    if let Some(id) = unit {
                        crate::tactics::on_unit_created(r, g, id);
                    }
                }
                if owns(r, g, actor, Trait::TreasureFleet)
                    && crate::geography::original_capital_continent(g, actor)
                        .is_some_and(|home| home != continent)
                {
                    crate::ordinary_content::grant_units(r, g, actor, city, UnitKind::Builder, 1);
                }
            }
            if owns(r, g, actor, Trait::RoadsRome) {
                crate::trade::establish_post(r, g, city, actor);
                if let Some(capital) = g
                    .players
                    .get(actor)
                    .and_then(|p| p.capital)
                    .and_then(|id| g.cities.get(id))
                    .map(|c| c.plot)
                {
                    // Standard simulator road range uses the public 15-tile unmodified trader range.
                    if g.board.distance(c.plot, capital).is_some_and(|d| d <= 15) {
                        road_path(g, c.plot, capital, actor);
                    }
                }
            }
        }
        Event::ProductionCompleted {
            actor,
            city,
            item,
            source,
            ..
        } => {
            let Some(c) = g.cities.get(city).cloned() else {
                return log;
            };
            match &item {
                Production::Unit(kind) => {
                    let Some(d) = r.units.get(kind.kind) else {
                        return log;
                    };
                    if source == crate::engine::ProductionSource::Production
                        && owns(r, g, actor, Trait::PeopleSteppe)
                        && (d.class == UnitClass::LightCavalry
                            || kind.kind == UnitKind::SakaHorseArcher)
                        && let Some(id) = spawn(r, g, actor, kind.kind, c.plot)
                    {
                        crate::formation_production::grant(r, g, id, kind);
                    }
                    if source == crate::engine::ProductionSource::Production
                        && d.class != UnitClass::Civilian
                        && owns(r, g, actor, Trait::KingEburones)
                    {
                        reward(
                            r,
                            g,
                            actor,
                            Yields {
                                culture: d.cost / 5,
                                ..Yields::ZERO
                            },
                        );
                    }
                    if source == crate::engine::ProductionSource::Production
                        && city_building(g, &c, crate::model::BuildingKind::BasilikoiPaides)
                        && d.class != UnitClass::Civilian
                    {
                        reward(
                            r,
                            g,
                            actor,
                            Yields {
                                science: d.cost / 4,
                                ..Yields::ZERO
                            },
                        );
                    }
                }
                Production::District { kind, plot, .. } => {
                    let fam = family(r, *kind);
                    if fam == DistrictKind::Encampment && owns(r, g, actor, Trait::GoldenLiberty) {
                        log.extend(city_culture_bomb(r, g, actor, city, *plot, true));
                    }
                    if fam == DistrictKind::Harbor && owns(r, g, actor, Trait::GroteRivieren) {
                        log.extend(city_culture_bomb(r, g, actor, city, *plot, true));
                    }
                    if fam != DistrictKind::CityCenter
                        && owns(r, g, actor, Trait::NinuIluSirum)
                        && g.systems
                            .civilization
                            .players
                            .entry(actor)
                            .or_default()
                            .first_districts
                            .insert(fam)
                    {
                        if fam != DistrictKind::GovernmentPlaza
                            && r.districts.get(*kind).is_some_and(|d| d.specialty)
                        {
                            let building = r
                                .buildings
                                .iter()
                                .filter(|(key, b)| {
                                    family(r, b.district) == fam
                                        && crate::query::truth_can_construct_building(
                                            r, g, city, *key,
                                        )
                                        .is_ok()
                                })
                                .min_by_key(|(key, b)| (b.cost, *key))
                                .map(|(key, _)| key.clone());
                            if let Some(key) = building
                                && let Err(error) = crate::engine::grant_building(r, g, city, key)
                            {
                                log.push(format!(
                                    "First-district building grant rejected: {error}"
                                ));
                            }
                        } else {
                            g.players.get_mut(actor).unwrap().unassigned_envoys += 1;
                        }
                    }
                    if *kind == DistrictKind::Acropolis {
                        g.players.get_mut(actor).unwrap().unassigned_envoys += 1;
                    }
                    if *kind == DistrictKind::Oppidum {
                        grant_boost(
                            r,
                            g,
                            actor,
                            &crate::research::ResearchKey::Technology(
                                crate::research::membership::TechnologyId::Apprenticeship,
                            ),
                            false,
                        );
                    }
                    if owns(r, g, actor, Trait::Emancipation) && fam == DistrictKind::IndustrialZone
                    {
                        free_melee(r, g, actor, c.plot);
                    }
                    if *kind == DistrictKind::RoyalNavyDockyard
                        && owns(r, g, actor, Trait::PaxBritannica)
                        && let Some(key) = best_unit(r, g, actor, UnitClass::NavalMelee)
                    {
                        crate::engine::create_district_granted_unit_in_city(
                            r, g, actor, key, *plot, city,
                        );
                    }
                    if *kind == DistrictKind::Hippodrome {
                        free_cavalry(r, g, actor, c.plot);
                    }
                }
                Production::Building(kind) => {
                    if source == crate::engine::ProductionSource::Production
                        && owns(r, g, actor, Trait::AbuSimbel)
                        && let Some(d) = r.buildings.get(*kind)
                    {
                        reward(
                            r,
                            g,
                            actor,
                            Yields {
                                culture: d.cost * 15 / 100,
                                ..Yields::ZERO
                            },
                        );
                    }
                    if owns(r, g, actor, Trait::Emancipation)
                        && r.buildings
                            .get(*kind)
                            .is_some_and(|d| d.district == DistrictKind::IndustrialZone)
                    {
                        free_melee(r, g, actor, c.plot);
                    }
                    if r.buildings
                        .get(*kind)
                        .is_some_and(|d| d.district == DistrictKind::EntertainmentComplex)
                        && c.districts.iter().any(|id| {
                            g.districts
                                .get(*id)
                                .is_some_and(|d| d.kind == DistrictKind::Hippodrome)
                        })
                    {
                        free_cavalry(r, g, actor, c.plot);
                    }
                }
                Production::Wonder { kind, .. } => {
                    if source == crate::engine::ProductionSource::Production
                        && owns(r, g, actor, Trait::AbuSimbel)
                        && let Some(d) = r.wonders.get(*kind)
                    {
                        reward(
                            r,
                            g,
                            actor,
                            Yields {
                                culture: d.cost * 30 / 100,
                                ..Yields::ZERO
                            },
                        );
                    }
                    if g.players
                        .get(actor)
                        .is_some_and(|p| p.major_civilization() == Some(CivilizationKind::China))
                    {
                        let era = r
                            .wonders
                            .get(*kind)
                            .and_then(|w| {
                                w.requirements
                                    .technology
                                    .as_ref()
                                    .and_then(|k| r.technologies.get(&(*k).into()))
                                    .or_else(|| {
                                        w.requirements
                                            .civic
                                            .as_ref()
                                            .and_then(|k| r.civics.get(&(*k).into()))
                                    })
                            })
                            .map(|d| d.era);
                        random_boost(r, g, actor, false, era);
                        random_boost(r, g, actor, true, era);
                    }
                }
                Production::Project(kind) => {
                    if source == crate::engine::ProductionSource::Production {
                        project_completed(r, g, actor, city, *kind);
                    }
                }
                Production::Repair(..) => {}
            }
        }
        Event::ResearchCompleted { actor, key, civic } => {
            let spy = (!civic
                && key
                    == crate::research::ResearchKey::Technology(
                        crate::research::membership::TechnologyId::Castles,
                    )
                && owns(r, g, actor, Trait::FlyingSquadron))
                || (civic
                    && key
                        == crate::research::ResearchKey::Civic(
                            crate::research::membership::CivicId::DefensiveTactics,
                        )
                    && owns(r, g, actor, Trait::Entrapment));
            if spy
                && !g
                    .systems
                    .civilization
                    .players
                    .entry(actor)
                    .or_default()
                    .espionage_spy
            {
                g.systems
                    .civilization
                    .players
                    .entry(actor)
                    .or_default()
                    .espionage_spy = true;
                if let Some(plot) = g
                    .players
                    .get(actor)
                    .and_then(|p| p.capital)
                    .and_then(|id| g.cities.get(id))
                    .map(|c| c.plot)
                {
                    spawn(r, g, actor, UnitKind::Spy, plot);
                }
            }
            if !civic
                && key
                    == crate::research::ResearchKey::Technology(
                        crate::research::membership::TechnologyId::Gunpowder,
                    )
                && owns(r, g, actor, Trait::GrandVizier)
            {
                g.players
                    .get_mut(actor)
                    .unwrap()
                    .grant_governor_titles(r, 1);
            }

            if !civic
                && key
                    == crate::research::ResearchKey::Technology(
                        crate::research::membership::TechnologyId::Pottery,
                    )
                && owns(r, g, actor, Trait::Nihithaw)
                && !g
                    .systems
                    .civilization
                    .players
                    .entry(actor)
                    .or_default()
                    .cree_trader
            {
                g.systems
                    .civilization
                    .players
                    .entry(actor)
                    .or_default()
                    .cree_trader = true;
                if let Some(plot) = g
                    .players
                    .get(actor)
                    .and_then(|p| p.capital)
                    .and_then(|id| g.cities.get(id))
                    .map(|c| c.plot)
                {
                    spawn(r, g, actor, UnitKind::Trader, plot);
                }
            }
            if !civic
                && owns(r, g, actor, Trait::Hangul)
                && let Some(d) = r.technologies.get(&key)
                && g.systems
                    .civilization
                    .players
                    .entry(actor)
                    .or_default()
                    .technology_eras
                    .insert(d.era)
            {
                let culture = crate::query::player_recurring_science(r, g, actor);
                reward(
                    r,
                    g,
                    actor,
                    Yields {
                        culture: culture.saturating_mul(2),
                        ..Yields::ZERO
                    },
                );
            }
        }
        Event::UnitKilled {
            actor,
            attacker,
            killer,
            victim_owner,
            victim_kind,
            victim_strength,
            plot,
            ..
        } => {
            let live = attacker.filter(|id| g.units.get(*id).is_some_and(|u| u.hp > 0));
            let facts = killer.or_else(|| {
                attacker.and_then(|id| {
                    g.units.get(id).map(|u| crate::engine::CombatKiller {
                        kind: u.kind,
                        levied: crate::diplomacy::is_levied_unit(g, id),
                    })
                })
            });
            if let Some(id) = live {
                let heal = heal_on_kill(r, g, id);
                if let Some(u) = g.units.get_mut(id) {
                    u.hp = (u.hp + heal).min(100);
                }
            }
            if let Some(unit) = facts {
                if live.is_some()
                    && unit.kind == UnitKind::EagleWarrior
                    && g.players
                        .get(victim_owner)
                        .is_some_and(|p| p.kind != PlayerKind::Barbarian)
                {
                    let target = r
                        .units
                        .get(victim_kind)
                        .map_or(victim_strength, |d| d.melee);
                    let own = r.units.get(unit.kind).map_or(28, |d| d.melee);
                    let chance = (100 + 5 * (own - target)).clamp(0, 200) as u32;
                    if g.rng.gameplay.below(200).is_some_and(|roll| roll < chance) {
                        spawn(r, g, actor, UnitKind::Builder, plot);
                    }
                }
                if live.is_some()
                    && owns(r, g, actor, Trait::MongolHorde)
                    && r.units.get(unit.kind).is_some_and(|d| {
                        matches!(d.class, UnitClass::LightCavalry | UnitClass::HeavyCavalry)
                    })
                    && r.units.get(victim_kind).is_some_and(|d| {
                        matches!(d.class, UnitClass::LightCavalry | UnitClass::HeavyCavalry)
                    })
                    && g.rng.gameplay.below(100).is_some_and(|roll| roll < 50)
                    && let Some(captured) = spawn(r, g, actor, victim_kind, plot)
                {
                    let u = g.units.get_mut(captured).unwrap();
                    u.hp = 50;
                    u.mark_activity();
                    u.movement = crate::MovementPoints::ZERO;
                }
                if owns(r, g, actor, Trait::VarangianGuard) && unit.levied {
                    let amount = r
                        .units
                        .get(victim_kind)
                        .map_or(victim_strength, |d| d.melee)
                        .max(0)
                        * 50;
                    reward(
                        r,
                        g,
                        actor,
                        Yields {
                            science: amount,
                            culture: amount,
                            faith: amount,
                            ..Yields::ZERO
                        },
                    );
                }
                if unit.kind == UnitKind::MandekaluCavalry {
                    reward(
                        r,
                        g,
                        actor,
                        y(
                            0,
                            0,
                            r.units
                                .get(victim_kind)
                                .map_or(victim_strength, |d| d.melee),
                            0,
                            0,
                            0,
                        ),
                    );
                }
            }
            if owns(r, g, actor, Trait::SwiftHawk) {
                let loss = if golden(g, victim_owner) { 40 } else { 20 };
                let cities: Vec<_> = g
                    .cities
                    .iter()
                    .filter(|(_, c)| c.owner == victim_owner && c.territory.contains(&plot))
                    .map(|(id, _)| id)
                    .collect();
                for id in cities {
                    crate::diplomacy::change_loyalty(r, g, id, -loss);
                }
            }
            if owns(r, g, actor, Trait::Taxis)
                && g.players
                    .get(victim_owner)
                    .is_some_and(|p| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
                && let Some(religion) = g.players.get(actor).and_then(|p| p.religion)
            {
                let ids: Vec<_> = g
                    .cities
                    .iter()
                    .filter(|(_, c)| g.board.distance(c.plot, plot).is_some_and(|d| d <= 10))
                    .map(|(id, _)| id)
                    .collect();
                for id in ids {
                    crate::religion::add_pressure_by(g, actor, id, religion, 250);
                }
            }
        }
        Event::CityCaptured {
            actor,
            city,
            previous_owner: _,
        } => {
            let Some(c) = g.cities.get(city).cloned() else {
                return log;
            };
            // Public GS guides also report the colonial Builder on military
            // acquisition. Every recapture is a new grant; peaceful transfers and
            // disposition choices never enter this military event boundary.
            if owns(r, g, actor, Trait::TreasureFleet)
                && crate::geography::continent(g, c.plot)
                    .zip(crate::geography::original_capital_continent(g, actor))
                    .is_some_and(|(continent, home)| continent != home)
            {
                crate::ordinary_content::grant_units(r, g, actor, city, UnitKind::Builder, 1);
            }
            if owns(r, g, actor, Trait::HellenisticFusion) {
                let districts: Vec<_> = c
                    .districts
                    .iter()
                    .filter_map(|id| g.districts.get(*id))
                    .filter_map(|d| Some(family(r, d.kind)))
                    .collect();
                for kind in districts {
                    match kind {
                        DistrictKind::Encampment | DistrictKind::Campus => {
                            random_boost(r, g, actor, false, None)
                        }
                        DistrictKind::HolySite | DistrictKind::TheaterSquare => {
                            random_boost(r, g, actor, true, None)
                        }
                        _ => {}
                    }
                }
            }
            if owns(r, g, actor, Trait::WorldsEnd) && g.world.wonders.values().any(|id| *id == city)
            {
                for (_, u) in g.units.iter_mut().filter(|(_, u)| u.owner == actor) {
                    u.hp = 100;
                }
            }
            if owns(r, g, actor, Trait::VeniVidiVici)
                && g.systems
                    .civilization
                    .players
                    .entry(actor)
                    .or_default()
                    .conquered_cities
                    .insert(city)
            {
                reward(r, g, actor, y(0, 0, caesar_gold(g, actor), 0, 0, 0));
            }
        }
        Event::TradeEstablished {
            actor, destination, ..
        } => {
            if owns(r, g, actor, Trait::Ortoo) {
                crate::trade::establish_post(r, g, destination, actor);
            }
        }
        Event::TurnStarted { .. } => {}
        Event::EraChanged { actor, era } => {
            if owns(r, g, actor, Trait::SahelMerchants) && golden(g, actor) {
                g.systems
                    .civilization
                    .players
                    .entry(actor)
                    .or_default()
                    .golden_eras
                    .insert(era);
            }
            if owns(r, g, actor, Trait::CampanaAdmirable) {
                grant_general(r, g, actor, era);
            }
        }
        Event::ImprovementBuilt { actor, plot, kind } => {
            let bomb = kind == ImprovementKind::Pasture && owns(r, g, actor, Trait::LandDownUnder)
                || kind == ImprovementKind::Mine && owns(r, g, actor, Trait::Hallstatt)
                || kind == ImprovementKind::FishingBoats && owns(r, g, actor, Trait::Mana);
            if bomb {
                log.extend(culture_bomb_with_reports(r, g, actor, plot, false));
            }
            if kind == ImprovementKind::Fort && owns(r, g, actor, Trait::GoldenLiberty) {
                log.extend(culture_bomb_with_reports(r, g, actor, plot, true));
            }
        }
        Event::WarDeclared { actor: _, target } => {
            if owns(r, g, target, Trait::CitadelCivilization) {
                g.systems
                    .civilization
                    .players
                    .entry(target)
                    .or_default()
                    .bonus_until = g.turn + 10;
            }
        }
        Event::UnitCreated { .. } => return log,
        Event::UnitMoved { .. } => {}
        Event::OutpostCleared {
            actor, plot, unit, ..
        } => {
            if owns(r, g, actor, Trait::VeniVidiVici) {
                reward(r, g, actor, y(0, 0, caesar_gold(g, actor), 0, 0, 0));
            }
            if owns(r, g, actor, Trait::EpicQuest)
                && let Some(reward) = crate::npc::grant_reward(r, g, unit, plot)
            {
                log.push(format!("Epic Quest reward: {reward:?}"));
            }
        }
        Event::GreatPersonRecruited { .. }
        | Event::FoundingReligion { .. }
        | Event::ReligionConverted { .. }
        | Event::PantheonFounded { .. }
        | Event::ReligionFounded { .. }
        | Event::ReligionCompleted { .. }
        | Event::TheologicalCombat { .. } => {}
        Event::CityLiberated { actor, city: _ } => {
            if owns(r, g, actor, Trait::CitadelCivilization) {
                g.systems
                    .civilization
                    .players
                    .entry(actor)
                    .or_default()
                    .bonus_until = g.turn + 10;
            }
        }
    }
    log.push("civilization history effects resolved".into());
    log
}

/// Expand the city owning the trigger tile, falling back to the nearest eligible city
/// for generated bomb sources. Completed districts and wonders are protected.
pub fn culture_bomb(r: &Ruleset, g: &mut Game, actor: PlayerId, plot: PlotId, foreign: bool) {
    culture_bomb_with_reports(r, g, actor, plot, foreign);
}

pub(crate) fn culture_bomb_with_reports(
    r: &Ruleset,
    g: &mut Game,
    actor: PlayerId,
    plot: PlotId,
    foreign: bool,
) -> Vec<String> {
    if g.board.get(plot).is_none_or(|p| p.owner != Some(actor)) {
        return Vec::new();
    }
    let city = g
        .cities
        .iter()
        .filter(|(_, c)| {
            c.owner == actor
                && (c.territory.contains(&plot)
                    || g.board.distance(c.plot, plot).is_some_and(|d| d <= 3))
        })
        .min_by_key(|(id, c)| {
            (
                !c.territory.contains(&plot),
                g.board.distance(c.plot, plot),
                *id,
            )
        })
        .map(|(id, _)| id);
    city.map_or_else(Vec::new, |city| {
        city_culture_bomb(r, g, actor, city, plot, foreign)
    })
}

pub(crate) fn city_culture_bomb(
    r: &Ruleset,
    g: &mut Game,
    actor: PlayerId,
    city: CityId,
    plot: PlotId,
    foreign: bool,
) -> Vec<String> {
    let plots = g
        .board
        .neighbors(plot)
        .into_iter()
        .map(|id| (id, city))
        .collect::<Vec<_>>();
    culture_bomb_plots(r, g, actor, plots, foreign)
}

/// Shared ownership transfer for bomb sources with different receiving-city rules.
pub(crate) fn culture_bomb_plots(
    r: &Ruleset,
    g: &mut Game,
    actor: PlayerId,
    plots: impl IntoIterator<Item = (PlotId, CityId)>,
    foreign: bool,
) -> Vec<String> {
    use crate::model::improvement_ownership::{self, Recreation};

    let mut lost_cities = BTreeSet::new();
    let mut receiving_cities = BTreeSet::new();
    let mut power_donors = BTreeSet::new();
    let villages = Vec::new();
    let mut events = Vec::new();
    for (id, city) in plots {
        let Some(center) = g
            .cities
            .get(city)
            .filter(|c| c.owner == actor)
            .map(|c| c.plot)
        else {
            continue;
        };
        if g.board.distance(center, id).is_none_or(|d| d > 3) {
            continue;
        }
        let Some(tile) = g.board.get(id) else {
            continue;
        };
        if tile.city.is_some()
            || tile.owner == Some(actor)
            || (!foreign && tile.owner.is_some())
            || tile
                .owner
                .is_some_and(|owner| crate::diplomacy::alliance_no_pressure(g, actor, owner))
            || tile.district.is_some_and(|d| {
                g.districts
                    .get(d)
                    .is_none_or(crate::production::district_completed)
            })
            || tile
                .wonder
                .as_ref()
                .is_some_and(|key| g.world.wonders.contains_key(key))
        {
            continue;
        }
        let unowned = tile.owner.is_none();
        let transfers_renewable =
            !unowned && crate::environment::plot_has_renewable_improvement(g, id);
        // Collect the losing city before removing its territorial membership. A city
        // losing several plots converts once, after all ownership changes are resolved.
        for (loser, c) in g.cities.iter() {
            if c.owner != actor && c.territory.contains(&id) {
                lost_cities.insert(loser);
                if transfers_renewable {
                    power_donors.insert(loser);
                }
            }
        }
        if let Some(district) = tile.district {
            let d = g.districts.get(district).unwrap().clone();
            crate::production::district_removed(r, g, district, &d);
            g.cities
                .get_mut(d.city)
                .unwrap()
                .districts
                .retain(|i| *i != district);
            g.remove_district(district);
            g.board.get_mut(id).unwrap().district = None;
        }
        // Wonders under construction are production commitments, including paused
        // alternatives. Losing the tile destroys only those commitments, without refunds.
        for (_, c) in g.cities.iter_mut() {
            let matches_plot =
                |item: &Production| matches!(item, Production::Wonder { plot, .. } if *plot == id);
            c.production_bank
                .investments
                .retain(|entry| !matches_plot(&entry.item));
            if c.production.as_ref().is_some_and(matches_plot) {
                c.production = None;
                c.production_bank.explicit_wonder_front = None;
            }
            c.territory.remove(&id);
            c.worked_plots.remove(&id);
        }
        g.board.get_mut(id).unwrap().wonder = None;
        {
            // On foreign land, annexation displaces units with the old improvement absent.
            let improvement = if unowned {
                None
            } else {
                improvement_ownership::remove_with_callbacks(r, g, id)
            };
            crate::city_economy::annex_plot(r, g, city, id, &mut events);
            if let Some(improvement) = improvement
                && improvement_ownership::allowed_after_transfer(r, g, actor, improvement.kind)
            {
                improvement_ownership::recreate_transferred(
                    r,
                    g,
                    id,
                    actor,
                    improvement,
                    Recreation::CultureBomb,
                );
                if transfers_renewable {
                    crate::environment::refresh_city_free_power(r, g, city);
                }
            }
        }
        receiving_cities.insert(city);
    }
    for city in power_donors {
        crate::environment::refresh_city_free_power(r, g, city);
    }
    for id in villages {
        crate::npc::collect_claimed_village(r, g, actor, id);
    }
    {
        for &city in receiving_cities.union(&lost_cities) {
            crate::city_economy::assign_citizens(r, g, city);
        }
    }
    let religion = g
        .world
        .religions
        .iter()
        .find(|(_, religion)| religion.founder == actor)
        .map(|(id, _)| id);
    if owns(r, g, actor, Trait::LithuanianUnion)
        && let Some(religion) = religion
    {
        for city in lost_cities {
            crate::religion::force_majority_by(g, actor, city, religion);
        }
    }
    events
}

/// Spawn generated units through the same stable stores and identity charge rules as training.
pub fn spawn(
    r: &Ruleset,
    g: &mut Game,
    actor: PlayerId,
    kind: UnitKind,
    plot: PlotId,
) -> Option<UnitId> {
    r.units.get(kind)?;
    g.players.get(actor)?;
    if kind == UnitKind::Archaeologist {
        let city = g.board.get(plot)?.city?;
        if !g.cities.get(city).is_some_and(|c| c.owner == actor)
            || !crate::culture::archaeologist_available(g, city)
        {
            return None;
        }
    }
    Some(crate::engine::create_unit(r, g, actor, kind, plot))
}
/// Grant a boost once. Babylon directly discovers technologies, including completion callbacks.
pub fn grant_boost(r: &Ruleset, g: &mut Game, actor: PlayerId, key: &ResearchKey, civic: bool) {
    let _ = crate::research::grant_boost(
        r,
        g,
        actor,
        key,
        crate::research::ResearchKind::from_civic(civic),
    );
}

pub(crate) fn unit_starts_with_promotion(kind: UnitKind) -> bool {
    matches!(
        kind,
        UnitKind::Okihtcitaw | UnitKind::Hetairoi | UnitKind::Janissary | UnitKind::Nau
    )
}

pub fn unit_created(
    r: &Ruleset,
    g: &mut Game,
    id: UnitId,
    city: Option<CityId>,
    source: crate::engine::ProductionSource,
) {
    let Some(u) = g.units.get(id).cloned() else {
        return;
    };
    if source == crate::engine::ProductionSource::Production
        && owns(r, g, u.owner, Trait::Toqui)
        && let Some(c) = city.and_then(|id| g.cities.get(id))
        && g.players.get(u.owner).is_some_and(|p| {
            p.governors
                .iter()
                .any(|gov| gov.city == city && gov.is_established(g.turn))
        })
    {
        let (ability, amount) = if c.founder == c.owner {
            (PermanentUnitAbility::ToquiFoundedCityExperience, 10)
        } else {
            (PermanentUnitAbility::ToquiConqueredCityExperience, 30)
        };
        g.units
            .get_mut(id)
            .unwrap()
            .permanent_abilities
            .insert(ability, amount);
    }
}

/// Remove only state attached to entities that have ceased to exist; history is retained.
pub fn reconcile(g: &mut Game) {
    g.systems
        .civilization
        .units
        .retain(|id, _| g.units.contains(*id));
    g.systems
        .civilization
        .generals
        .retain(|id, _| g.units.contains(*id));
}

pub fn trading_post_established(r: &Ruleset, g: &mut Game, actor: PlayerId, city: CityId) {
    let Some(target) = g.cities.get(city).map(|c| c.owner) else {
        return;
    };
    if target != actor
        && owns(r, g, actor, Trait::KublaiKhan)
        && g.systems
            .civilization
            .players
            .entry(actor)
            .or_default()
            .foreign_posts
            .insert(target)
    {
        random_boost(r, g, actor, false, None);
        random_boost(r, g, actor, true, None);
    }
}
