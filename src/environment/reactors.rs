use super::*;
use crate::fortifications::{self, FortifiedSiteId};

pub(super) const NUCLEAR_PLANT: &str = "nuclear_power_plant";

pub(super) fn reactor_at(game: &Game, plot: PlotId) -> Option<(DistrictId, &District)> {
    game.districts.iter().find(|(_, district)| {
        district.plot == plot && district.buildings.is_installed(NUCLEAR_PLANT)
    })
}

pub(super) fn advance_reactors(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let reactors: Vec<_> = game
        .districts
        .iter()
        .filter(|(_, d)| {
            d.building_operational(NUCLEAR_PLANT)
                && game.cities.get(d.city).is_some_and(|c| c.owner == actor)
        })
        .map(|(id, d)| (id, d.plot))
        .collect();
    for (id, plot) in reactors {
        // An adjacent accident earlier in this activation may have disabled this reactor.
        if !game
            .districts
            .get(id)
            .unwrap()
            .building_operational(NUCLEAR_PLANT)
        {
            continue;
        }
        let age = game.systems.environment.reactor_age.entry(id).or_default();
        *age = age.saturating_add(1);
        let severity = match *age {
            0..=9 => continue,
            10..=19 => 1,
            20..=29 => 2,
            _ => 3,
        };
        // Each age band uses the simulator's corresponding percentage.
        if game.rng.gameplay.below(100).unwrap() < severity {
            resolve_accident(rules, game, plot, severity);
        }
    }
}

#[derive(Clone, Copy)]
struct Impact {
    pillage_improvement: bool,
    pillage_buildings: bool,
    pillage_district: bool,
    unit_damage: i32,
    outer_damage: u32,
    inner_damage: i32,
}

impl Impact {
    fn at(severity: u32, seed: u64, plot: PlotId) -> Self {
        // Tile-dependent collateral damage without advancing any RNG stream.
        let roll = mix_u64(seed ^ u64::from(plot.0));
        let (unit_damage, outer_damage, inner_damage) = match severity {
            3 => (65, 60, 30),
            2 if roll & 16 == 0 => (30, 30, 10),
            _ => (0, 0, 0),
        };
        Self {
            pillage_improvement: match severity {
                1 => roll & 7 == 0,
                2 => roll & 1 == 0,
                _ => true,
            },
            pillage_buildings: severity >= 2 || roll & 24 == 0,
            pillage_district: severity == 3 || (severity == 2 && roll & 8 == 0),
            unit_damage,
            outer_damage,
            inner_damage,
        }
    }
}

pub(super) fn resolve_accident(rules: &Ruleset, game: &mut Game, epicenter: PlotId, severity: u32) {
    let mut victims = BTreeSet::new();
    let reactor = if let Some((id, district)) = reactor_at(game, epicenter) {
        if !district.building_operational(NUCLEAR_PLANT) {
            return;
        }
        if let Some(city) = game.cities.get(district.city) {
            victims.insert(city.owner);
        }
        Some(id)
    } else {
        None
    };
    let affected = disaster_footprint(game, DisasterKind::NuclearAccident, epicenter);
    // Count who was working when the accident hit, before its damage changes the assignments.
    let cities: Vec<_> = game
        .cities
        .iter()
        .filter(|(_, city)| {
            affected
                .iter()
                .any(|plot| *plot == city.plot || city.territory.contains(plot))
        })
        .map(|(id, city)| {
            let exposed = if severity == 3 {
                let worked = crate::city_economy::citizen_tiles(rules, game, id);
                affected
                    .iter()
                    .filter(|plot| **plot == city.plot || worked.contains(plot))
                    .take(2)
                    .count() as u32
            } else {
                0
            };
            (id, exposed)
        })
        .collect();
    if let Some(id) = reactor {
        game.districts
            .get_mut(id)
            .unwrap()
            .buildings
            .set_pillaged(NUCLEAR_PLANT, true);
    }
    let duration = match severity {
        1 => 2,  // Radioactive Steam Venting
        2 => 10, // Major Radiation Leak
        _ => 20, // Nuclear Meltdown
    };
    let fallout_until = game.turn.saturating_add(duration);
    let seed = mix_u64((u64::from(game.turn) << 32) | u64::from(epicenter.0));
    let impacts: BTreeMap<_, _> = affected
        .iter()
        .map(|&plot| (plot, Impact::at(severity, seed, plot)))
        .collect();
    for (&plot, &impact) in &impacts {
        let tile = game.board.get(plot).unwrap();
        let city = tile.city;
        let district = tile.district;
        let hazard = game.systems.environment.hazards.entry(plot).or_default();
        hazard.fallout_until = hazard.fallout_until.max(fallout_until);
        let infrastructure_immune = game.cities.iter().any(|(id, city)| {
            city.territory.contains(&plot)
                && crate::diplomacy::environmental_damage_immune(game, id)
        });
        if !infrastructure_immune {
            let tile = game.board.get_mut(plot).unwrap();
            if impact.pillage_improvement
                && let Some(improvement) = tile.improvement.as_mut()
                && !improvement.pillaged
            {
                improvement.pillaged = true;
                victims.extend(tile.owner);
            }
            if let Some(id) = district
                && game
                    .districts
                    .get(id)
                    .is_some_and(crate::production::district_completed)
            {
                if impact.pillage_district {
                    crate::religion::on_natural_disaster_district_pillaged(game, id);
                }
                let d = game.districts.get_mut(id).unwrap();
                let mut buildings_pillaged = false;
                if impact.pillage_buildings {
                    let damaged: Vec<_> = d
                        .buildings
                        .unpillaged()
                        .filter(|key| key.as_str() != "dar_e_mehr")
                        .cloned()
                        .collect();
                    buildings_pillaged = !damaged.is_empty();
                    for key in damaged {
                        d.buildings.set_pillaged(&key, true);
                    }
                }
                if (buildings_pillaged || impact.pillage_district && !d.pillaged)
                    && let Some(city) = game.cities.get(d.city)
                {
                    victims.insert(city.owner);
                }
                d.pillaged |= impact.pillage_district;
            }
        }
        if impact.inner_damage > 0 {
            for site in city
                .map(FortifiedSiteId::City)
                .into_iter()
                .chain(district.map(FortifiedSiteId::District))
            {
                if let Some(site) = fortifications::site(rules, game, site)
                    && site.completed
                    && site.inner_hp > 0
                    && (site.inner_hp > 1 || site.remaining > 0)
                {
                    fortifications::apply_layers(
                        rules,
                        game,
                        site.id,
                        impact.outer_damage,
                        impact.inner_damage,
                        false,
                    );
                    victims.insert(site.owner);
                }
            }
        }
    }
    let mut unit_hits = Vec::new();
    for (id, unit) in game.units.iter() {
        if let Some(impact) = impacts.get(&unit.plot)
            && impact.unit_damage > 0
            && !crate::espionage::is_covert_unit(game, id)
        {
            let civilian = rules
                .units
                .get(&unit.kind)
                .is_some_and(|definition| definition.class == crate::rules::UnitClass::Civilian);
            let damage = if civilian {
                unit.hp
            } else {
                impact.unit_damage
            };
            victims.insert(unit.owner);
            unit_hits.push((id, damage));
        }
    }
    for (id, damage) in unit_hits {
        let unit = game.units.get_mut(id).unwrap();
        unit.hp = unit.hp.saturating_sub(damage);
        if unit.hp <= 0 {
            crate::lifecycle::remove_unit(rules, game, id);
        }
    }
    for (id, exposed) in cities {
        if exposed > 0 {
            let city = game.cities.get_mut(id).unwrap();
            let old_population = city.population;
            city.population = old_population.saturating_sub(exposed).max(1);
            if city.population < old_population {
                victims.insert(city.owner);
                crate::religion::on_population_changed(game, id, old_population);
            }
        }
        crate::city_economy::assign_citizens(rules, game, id);
    }
    for victim in victims {
        crate::congress::disaster(game, victim);
    }
    game.systems.environment.events.push(Event::Disaster {
        turn: game.turn,
        kind: DisasterKind::NuclearAccident,
        epicenter,
        severity,
        affected,
    });
}
