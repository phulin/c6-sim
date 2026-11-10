//! Contextual civilization history rules.
use super::*;

/// Research known before the first player decision, independent of city founding.
pub fn starting_technologies(r: &Ruleset, player: &Player) -> &'static [&'static str] {
    if has(r, player, Trait::Mana) {
        &["sailing", "shipbuilding"]
    } else {
        &[]
    }
}

/// Initial Eurekas are distinct from discoveries and do not require a city.
pub fn starting_technology_boosts(r: &Ruleset, player: &Player) -> &'static [&'static str] {
    if has(r, player, Trait::MediterraneanColonies) {
        &["writing"]
    } else {
        &[]
    }
}

/// Apply recurring civilization income with the owner's other settlement yields.
pub(crate) fn settle_recurring_yields(r: &Ruleset, g: &mut Game, actor: PlayerId) {
    let Some(p) = g.players.get(actor).cloned() else {
        return;
    };
    if has(r, &p, Trait::Kupe) && p.cities.is_empty() {
        reward(g, actor, y(0, 0, 0, 2, 2, 0));
    }
    if has(r, &p, Trait::FoundingFathers) {
        let slots = r
            .governments
            .get(&p.government)
            .map_or(0, |d| d.wildcard_slots + d.diplomatic_slots)
            + crate::civilization::traits::extra_policy_slots(r, &p)[3];
        g.players.get_mut(actor).unwrap().diplomatic_favor += slots as i32;
    }
    if has(r, &p, Trait::FourFacesPeace) {
        let tourism = crate::culture::tourism(g, actor);
        g.players.get_mut(actor).unwrap().diplomatic_favor += tourism / 10000;
    }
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
                && g.players.get(actor).is_some_and(|p| p.cities.len() == 1)
            {
                spawn(r, g, actor, "builder", c.plot);
            }
            if owns(r, g, actor, Trait::IxMutalAjaw)
                && g.players
                    .get(actor)
                    .is_some_and(|p| p.capital != Some(city))
                && capital_distance(g, actor, c.plot).is_some_and(|d| d <= 6)
            {
                spawn(r, g, actor, "builder", c.plot);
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
                    spawn(r, g, actor, &key, c.plot);
                }
                if owns(r, g, actor, Trait::TreasureFleet) && foreign {
                    spawn(r, g, actor, "builder", c.plot);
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
        } => {
            let Some(c) = g.cities.get(city).cloned() else {
                return log;
            };
            match &item {
                Production::Unit(kind) => {
                    let Some(d) = r.units.get(kind) else {
                        return log;
                    };
                    if source == crate::engine::ProductionSource::Production
                        && owns(r, g, actor, Trait::PeopleSteppe)
                        && (d.class == UnitClass::LightCavalry || kind == "saka_horse_archer")
                    {
                        spawn(r, g, actor, kind, c.plot);
                    }
                    if source == crate::engine::ProductionSource::Production
                        && d.class != UnitClass::Civilian
                        && owns(r, g, actor, Trait::KingEburones)
                    {
                        reward(
                            g,
                            actor,
                            Yields {
                                culture: d.cost / 5,
                                ..Yields::ZERO
                            },
                        );
                    }
                    if source == crate::engine::ProductionSource::Production
                        && city_building(g, &c, "basilikoi_paides")
                        && d.class != UnitClass::Civilian
                    {
                        reward(
                            g,
                            actor,
                            Yields {
                                science: d.cost / 4,
                                ..Yields::ZERO
                            },
                        );
                    }
                }
                Production::District { kind, .. } => {
                    let fam = family(r, kind).to_owned();
                    if owns(r, g, actor, Trait::NinuIluSirum)
                        && g.systems
                            .civilization
                            .players
                            .entry(actor)
                            .or_default()
                            .first_districts
                            .insert(fam.clone())
                    {
                        if fam != "government_plaza"
                            && r.districts.get(kind).is_some_and(|d| d.specialty)
                        {
                            let building = r
                                .buildings
                                .iter()
                                .filter(|(key, b)| {
                                    b.district == fam
                                        && crate::civilization::content_available(
                                            r,
                                            g.players.get(actor).unwrap(),
                                            ContentKind::Building,
                                            key,
                                        )
                                        && b.prerequisite_building.is_none()
                                        && b.prerequisite_building_any.is_empty()
                                })
                                .min_by_key(|(key, b)| (b.cost, *key))
                                .map(|(key, _)| key.clone());
                            if let Some(key) = building {
                                let key = replacement_for(
                                    r,
                                    g.players.get(actor).unwrap(),
                                    ContentKind::Building,
                                    &key,
                                )
                                .to_owned();
                                if let Err(error) = crate::engine::grant_building(r, g, city, &key)
                                {
                                    log.push(format!(
                                        "First-district building grant rejected: {error}"
                                    ));
                                }
                            }
                        } else {
                            g.players.get_mut(actor).unwrap().unassigned_envoys += 1;
                        }
                    }
                    if kind == "acropolis" {
                        g.players.get_mut(actor).unwrap().unassigned_envoys += 1;
                    }
                    if kind == "oppidum" {
                        grant_boost(r, g, actor, "apprenticeship", false);
                    }
                    if owns(r, g, actor, Trait::Emancipation) && fam == "industrial_zone" {
                        free_melee(r, g, actor, c.plot);
                    }
                    if kind == "royal_navy_dockyard"
                        && owns(r, g, actor, Trait::PaxBritannica)
                        && let Some(key) = best_unit(r, g, actor, UnitClass::NavalMelee)
                    {
                        spawn(r, g, actor, &key, c.plot);
                    }
                    if kind == "hippodrome" {
                        free_cavalry(r, g, actor, c.plot);
                    }
                }
                Production::Building(kind) => {
                    if source == crate::engine::ProductionSource::Production
                        && owns(r, g, actor, Trait::AbuSimbel)
                        && let Some(d) = r.buildings.get(kind)
                    {
                        reward(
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
                            .get(kind)
                            .is_some_and(|d| d.district == "industrial_zone")
                    {
                        free_melee(r, g, actor, c.plot);
                    }
                    if r.buildings
                        .get(kind)
                        .is_some_and(|d| d.district == "entertainment_complex")
                        && c.districts
                            .iter()
                            .any(|id| g.districts.get(*id).is_some_and(|d| d.kind == "hippodrome"))
                    {
                        free_cavalry(r, g, actor, c.plot);
                    }
                }
                Production::Wonder { kind, .. } => {
                    if source == crate::engine::ProductionSource::Production
                        && owns(r, g, actor, Trait::AbuSimbel)
                        && let Some(d) = r.wonders.get(kind)
                    {
                        reward(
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
                        .is_some_and(|p| p.civilization == "china")
                    {
                        let era = r
                            .wonders
                            .get(kind)
                            .and_then(|w| {
                                w.requirements
                                    .technology
                                    .as_ref()
                                    .and_then(|k| r.technologies.get(k))
                                    .or_else(|| {
                                        w.requirements.civic.as_ref().and_then(|k| r.civics.get(k))
                                    })
                            })
                            .map(|d| d.era);
                        random_boost(r, g, actor, false, era);
                        random_boost(r, g, actor, true, era);
                    }
                }
                Production::Project(kind) => {
                    if source == crate::engine::ProductionSource::Production {
                        project_completed(r, g, actor, city, kind);
                    }
                }
                Production::Repair(..) => {}
            }
        }
        Event::ResearchCompleted { actor, key, civic } => {
            let spy = (!civic && key == "castles" && owns(r, g, actor, Trait::FlyingSquadron))
                || (civic && key == "defensive_tactics" && owns(r, g, actor, Trait::Entrapment));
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
                    spawn(r, g, actor, "spy", plot);
                }
            }
            if !civic && key == "gunpowder" && owns(r, g, actor, Trait::GrandVizier) {
                g.players.get_mut(actor).unwrap().governor_titles += 1;
            }

            if !civic
                && key == "pottery"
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
                    spawn(r, g, actor, "trader", plot);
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
                let culture = g
                    .players
                    .get(actor)
                    .map(|p| {
                        p.cities
                            .iter()
                            .map(|id| crate::query::city_yields(r, g, *id).science)
                            .sum::<i32>()
                    })
                    .unwrap_or(0);
                reward(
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
            victim_owner,
            victim_kind,
            victim_strength,
            plot,
        } => {
            if let Some(id) = attacker {
                let Some(unit) = g.units.get(id).cloned() else {
                    return log;
                };
                let heal = heal_on_kill(r, g, id);
                if let Some(u) = g.units.get_mut(id) {
                    u.hp = (u.hp + heal).min(100);
                }
                if unit.kind == "eagle_warrior"
                    && g.players
                        .get(victim_owner)
                        .is_some_and(|p| p.kind != PlayerKind::Barbarian)
                {
                    let target = r
                        .units
                        .get(&victim_kind)
                        .map_or(victim_strength, |d| d.melee);
                    let own = r.units.get(&unit.kind).map_or(28, |d| d.melee);
                    let chance = (100 + 5 * (own - target)).clamp(0, 200) as u32;
                    if g.rng.gameplay.below(200).is_some_and(|roll| roll < chance) {
                        spawn(r, g, actor, "builder", plot);
                    }
                }
                if owns(r, g, actor, Trait::MongolHorde)
                    && r.units.get(&unit.kind).is_some_and(|d| {
                        matches!(d.class, UnitClass::LightCavalry | UnitClass::HeavyCavalry)
                    })
                    && r.units.get(&victim_kind).is_some_and(|d| {
                        matches!(d.class, UnitClass::LightCavalry | UnitClass::HeavyCavalry)
                    })
                    && g.rng.gameplay.below(100).is_some_and(|roll| roll < 50)
                    && let Some(captured) = spawn(r, g, actor, &victim_kind, plot)
                {
                    let u = g.units.get_mut(captured).unwrap();
                    u.hp = 50;
                    u.movement = 0;
                }
                if owns(r, g, actor, Trait::VarangianGuard)
                    && crate::diplomacy::is_levied_unit(g, id)
                {
                    let amount = r
                        .units
                        .get(&victim_kind)
                        .map_or(victim_strength, |d| d.melee)
                        .max(0)
                        * 50;
                    reward(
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
                if unit.kind == "mandekalu_cavalry" {
                    reward(
                        g,
                        actor,
                        y(
                            0,
                            0,
                            r.units
                                .get(&victim_kind)
                                .map_or(victim_strength, |d| d.melee),
                            0,
                            0,
                            0,
                        ),
                    );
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
                        g.cities.get_mut(id).unwrap().loyalty -= loss;
                    }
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
                    *g.cities
                        .get_mut(id)
                        .unwrap()
                        .religious_pressure
                        .entry(religion)
                        .or_default() += 250;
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
            if owns(r, g, actor, Trait::HellenisticFusion) {
                let districts: Vec<_> = c
                    .districts
                    .iter()
                    .filter_map(|id| g.districts.get(*id))
                    .map(|d| family(r, &d.kind).to_owned())
                    .collect();
                for kind in districts {
                    match kind.as_str() {
                        "encampment" | "campus" => random_boost(r, g, actor, false, None),
                        "holy_site" | "theater_square" => random_boost(r, g, actor, true, None),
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
            if owns(r, g, actor, Trait::GreatTurkishBombard) {
                let c = g.cities.get_mut(city).unwrap();
                c.occupied = false;
                c.amenities_bonus += 1;
                c.loyalty += 4;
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
                reward(g, actor, y(0, 0, caesar_gold(g, actor), 0, 0, 0));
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
            let bomb = kind == "pasture" && owns(r, g, actor, Trait::LandDownUnder)
                || kind == "mine" && owns(r, g, actor, Trait::Hallstatt)
                || kind == "fishing_boats" && owns(r, g, actor, Trait::Mana);
            if bomb {
                culture_bomb(g, actor, plot, false);
            }
            if kind == "fort" && owns(r, g, actor, Trait::GoldenLiberty) {
                culture_bomb(g, actor, plot, true);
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
        Event::UnitMoved { .. } => {}
        Event::OutpostCleared { actor, plot: _ } => {
            if owns(r, g, actor, Trait::VeniVidiVici) {
                reward(g, actor, y(0, 0, caesar_gold(g, actor), 0, 0, 0));
            }
            if owns(r, g, actor, Trait::EpicQuest) {
                match g.rng.gameplay.below(4).unwrap() {
                    0 => reward(g, actor, y(0, 0, 40, 0, 0, 0)),
                    1 => reward(g, actor, y(0, 0, 0, 0, 0, 20)),
                    2 => random_boost(r, g, actor, false, None),
                    _ => random_boost(r, g, actor, true, None),
                }
            }
        }
        Event::GreatPersonRecruited { .. }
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

pub fn culture_bomb(g: &mut Game, actor: PlayerId, plot: PlotId, foreign: bool) {
    let city = g
        .cities
        .iter()
        .filter(|(_, c)| c.owner == actor && g.board.distance(c.plot, plot).is_some_and(|d| d <= 3))
        .min_by_key(|(id, c)| (g.board.distance(c.plot, plot), *id))
        .map(|(id, _)| id);
    let Some(city) = city else { return };
    for id in g.board.neighbors(plot) {
        if g.board
            .distance(g.cities.get(city).unwrap().plot, id)
            .is_none_or(|d| d > 3)
        {
            continue;
        }
        if g.board.get(id).is_some_and(|p| {
            p.city.is_none()
                && p.district.is_none()
                && p.wonder.is_none()
                && p.owner != Some(actor)
                && (foreign || p.owner.is_none())
        }) {
            for (_, c) in g.cities.iter_mut() {
                c.territory.remove(&id);
                c.worked_plots.remove(&id);
            }
            g.board.get_mut(id).unwrap().owner = Some(actor);
            g.cities.get_mut(city).unwrap().territory.insert(id);
        }
    }
}

/// Spawn generated units through the same stable stores and identity charge rules as training.
pub fn spawn(
    r: &Ruleset,
    g: &mut Game,
    actor: PlayerId,
    kind: &str,
    plot: PlotId,
) -> Option<UnitId> {
    r.units.get(kind)?;
    g.players.get(actor)?;
    Some(crate::engine::create_unit(r, g, actor, kind, plot))
}
/// Grant a boost once. Babylon directly discovers technologies, including completion callbacks.
pub fn grant_boost(r: &Ruleset, g: &mut Game, actor: PlayerId, key: &str, civic: bool) {
    let Some(def) = (if civic {
        r.civics.get(key)
    } else {
        r.technologies.get(key)
    }) else {
        return;
    };
    let Some(p) = g.players.get(actor) else {
        return;
    };
    if if civic {
        p.civics.contains(key) || p.boosted_civics.contains(key)
    } else {
        p.technologies.contains(key) || p.boosted_techs.contains(key)
    } {
        return;
    }
    let percent = crate::civilization::research_boost_percent(r, p, civic);
    let babylon = !civic && has(r, p, Trait::EnumaAnuEnlil);
    let p = g.players.get_mut(actor).unwrap();
    if civic {
        p.boosted_civics.insert(key.into());
        if p.civic.as_deref() == Some(key) {
            p.culture_progress += def.cost * percent / 100;
        }
    } else {
        p.boosted_techs.insert(key.into());
        if babylon {
            p.technologies.insert(key.into());
            if p.researching.as_deref() == Some(key) {
                p.researching = None;
            }
        } else if p.researching.as_deref() == Some(key) {
            p.science_progress += def.cost * percent / 100;
        }
    }
    if babylon {
        crate::engine::emit_game_event(
            g,
            Event::ResearchCompleted {
                actor,
                key: key.into(),
                civic: false,
            },
        );
    }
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
    if matches!(
        u.kind.as_str(),
        "okihtcitaw" | "hetairoi" | "janissary" | "nau"
    ) {
        let _ = crate::tactics::grant_free_promotion(r, g, id, 1);
    }
    if source == crate::engine::ProductionSource::Production
        && owns(r, g, u.owner, Trait::Toqui)
        && let Some(c) = city.and_then(|id| g.cities.get(id))
        && g.players.get(u.owner).is_some_and(|p| {
            p.governors
                .iter()
                .any(|gov| gov.city == city && gov.established_turn <= g.turn)
        })
    {
        g.units.get_mut(id).unwrap().training_experience_percent +=
            if c.founder == c.owner { 10 } else { 30 };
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
