use super::storm_effects::DisasterPlot;
use super::*;
use crate::{
    fortifications::{self, FortifiedSiteId},
    rules::Domain,
};

pub(super) const NUCLEAR_PLANT: &str = "nuclear_power_plant";

pub(super) fn reactor_at(game: &Game, plot: PlotId) -> Option<(DistrictId, &District)> {
    game.districts.iter().find(|(_, district)| {
        district.plot == plot && district.buildings.is_installed(NUCLEAR_PLANT)
    })
}

pub(super) fn advance_reactors(game: &mut Game) {
    for (id, district) in game.districts.iter() {
        if district.buildings.is_installed(NUCLEAR_PLANT) {
            let age = game.systems.environment.reactor_age.entry(id).or_default();
            *age = age.saturating_add(1);
        }
    }
}

pub(super) fn accident_weight(game: &Game, id: DistrictId, severity: u32) -> Option<u64> {
    let age = game
        .systems
        .environment
        .reactor_age
        .get(&id)
        .copied()
        .unwrap_or(0);
    let minimum = severity * 10 * speed_percent(game) / 100;
    if age < minimum {
        return None;
    }
    let occurrences = if game.systems.environment.disaster_intensity == DisasterIntensity::Minimal {
        2
    } else {
        1
    };
    Some(u64::from(age) * occurrences - u64::from(minimum))
}

#[derive(Clone, Copy)]
enum AccidentEffect {
    PillageImprovement,
    PillageBuilding,
    DestroyBuilding,
    PillageDistrict,
    LosePopulation,
    Fallout(u32),
    UnitHp(Domain),
    GarrisonHp,
    KillCivilian,
}

fn accident_effects(severity: u32) -> &'static [(u32, AccidentEffect)] {
    use AccidentEffect::*;
    match severity {
        1 => &[
            (10, PillageImprovement),
            (20, PillageBuilding),
            (100, Fallout(2)),
        ],
        2 => &[
            (50, KillCivilian),
            (40, PillageImprovement),
            (50, PillageDistrict),
            (100, PillageBuilding),
            (100, Fallout(10)),
            (50, UnitHp(Domain::Land)),
            (50, UnitHp(Domain::Sea)),
            (50, GarrisonHp),
        ],
        3 => &[
            (100, PillageImprovement),
            (100, DestroyBuilding),
            (100, PillageDistrict),
            (80, LosePopulation),
            (100, Fallout(20)),
            (100, UnitHp(Domain::Land)),
            (100, UnitHp(Domain::Sea)),
            (100, GarrisonHp),
            (100, KillCivilian),
        ],
        _ => unreachable!("scheduled reactor accident without an effect table"),
    }
}

pub(super) fn resolve_scheduled_accident(
    rules: &Ruleset,
    game: &mut Game,
    occurrence: DisasterOccurrence,
) {
    use AccidentEffect::*;
    let plot = occurrence.epicenter;
    let Some((id, district)) = reactor_at(game, plot) else {
        return;
    };
    if !district.buildings.is_unpillaged(NUCLEAR_PLANT) {
        return;
    }
    let Some(tile) = game.board.get(plot) else {
        return;
    };
    let city = district.city;
    let owner = tile.owner;
    let site = DisasterPlot::new(game, plot);
    // Structural effects score half an Aid point. Deaths score one point.
    let mut aid_half_points = BTreeMap::<PlayerId, usize>::new();
    for &(chance, effect) in accident_effects(occurrence.severity) {
        let roll = game.rng.gameplay.native_below(100);
        game.districts
            .get_mut(id)
            .unwrap()
            .buildings
            .set_pillaged(NUCLEAR_PLANT, true);
        if roll >= chance {
            continue;
        }
        let plot_owner_half_points = match effect {
            PillageImprovement => usize::from(site.damage_improvement(game, false).is_some()),
            PillageBuilding => usize::from(site.pillage_building(rules, game)),
            PillageDistrict => usize::from(site.pillage_district(game).is_some()),
            LosePopulation => 2 * usize::from(site.lose_population(rules, game)),
            // The stock destruction row has no handler after its chance draw.
            DestroyBuilding => 0,
            Fallout(duration) => {
                let hazard = game.systems.environment.hazards.entry(plot).or_default();
                hazard.fallout_until = hazard.fallout_until.max(game.turn.saturating_add(duration));
                crate::resources::note_luxury_plot_change(game, plot);
                0
            }
            UnitHp(domain) => {
                let (mut last_owner, mut deaths) = (None, 0);
                site.damage_units(
                    rules,
                    game,
                    occurrence.kind,
                    domain,
                    20..50,
                    |owner, _, killed| {
                        last_owner = Some(owner);
                        deaths += usize::from(killed);
                    },
                );
                if let Some(owner) = last_owner {
                    *aid_half_points.entry(owner).or_default() += 2 * deaths;
                }
                0
            }
            GarrisonHp => {
                damage_garrison(rules, game, id);
                0
            }
            KillCivilian => {
                let (mut last_owner, mut deaths) = (None, 0);
                site.kill_civilians(rules, game, occurrence.kind, |owner| {
                    last_owner = Some(owner);
                    deaths += 1;
                });
                if let Some(owner) = last_owner {
                    *aid_half_points.entry(owner).or_default() += 2 * deaths;
                }
                0
            }
        };
        if plot_owner_half_points > 0
            && let Some(owner) = owner
        {
            *aid_half_points.entry(owner).or_default() += plot_owner_half_points;
        }
    }
    refresh_city_free_power(rules, game, city);
    if !crate::city_economy::uses_stored_workforce(rules) {
        crate::city_economy::assign_citizens(rules, game, city);
    }
    for (victim, half_points) in aid_half_points {
        if half_points >= 8 {
            crate::congress::disaster(game, victim);
        }
    }
    occurrence.record(game, vec![plot]);
}

fn damage_garrison(rules: &Ruleset, game: &mut Game, id: DistrictId) {
    let district = game.districts.get_mut(id).unwrap();
    if rules
        .districts
        .get(district.kind.as_str())
        .is_some_and(|definition| definition.defensible)
        && let Some(garrison) = district.fortification.as_mut()
    {
        let damage = 20 + game.rng.gameplay.native_below(30) as i32;
        garrison.inner_hp = garrison.inner_hp.saturating_sub(damage).max(0);
    }
}

#[derive(Clone, Copy)]
struct AuthoredImpact {
    pillage_improvement: bool,
    pillage_buildings: bool,
    pillage_district: bool,
    unit_damage: i32,
    outer_damage: u32,
    inner_damage: i32,
}

impl AuthoredImpact {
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

pub(super) fn resolve_authored_accident(
    rules: &Ruleset,
    game: &mut Game,
    epicenter: PlotId,
    severity: u32,
) {
    let mut victims = BTreeSet::new();
    let reactor = if let Some((id, district)) = reactor_at(game, epicenter) {
        if !district.buildings.is_unpillaged(NUCLEAR_PLANT) {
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
        .map(|&plot| (plot, AuthoredImpact::at(severity, seed, plot)))
        .collect();
    for (&plot, &impact) in &impacts {
        let tile = game.board.get(plot).unwrap();
        let city = tile.city;
        let district = tile.district;
        let hazard = game.systems.environment.hazards.entry(plot).or_default();
        hazard.fallout_until = hazard.fallout_until.max(fallout_until);
        crate::resources::note_luxury_plot_change(game, plot);
        let infrastructure_immune = game.cities.iter().any(|(id, city)| {
            city.territory.contains(&plot)
                && crate::diplomacy::environmental_damage_immune(game, id)
        });
        if !infrastructure_immune {
            let tile = game.board.get_mut(plot).unwrap();
            if impact.pillage_improvement && damage_improvement(tile, false) {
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
                let buildings_pillaged =
                    impact.pillage_buildings && pillage_buildings(rules, game, id);
                let d = game.districts.get_mut(id).unwrap();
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
    for &(city, _) in &cities {
        refresh_city_free_power(rules, game, city);
    }
    let mut unit_hits = Vec::new();
    for (id, unit) in game.units.iter() {
        if let Some(impact) = impacts.get(&unit.plot)
            && impact.unit_damage > 0
            && !crate::espionage::is_covert_unit(game, id)
        {
            let civilian = rules
                .units
                .get(unit.kind.as_str())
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
        unit.recovery_eligible = Some(false);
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
                if crate::city_economy::uses_stored_workforce(rules) {
                    crate::city_economy::population_changed(rules, game, id, old_population);
                } else {
                    crate::religion::on_population_changed(game, id, old_population);
                }
            }
        }
        if !crate::city_economy::uses_stored_workforce(rules) {
            crate::city_economy::assign_citizens(rules, game, id);
        }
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
        river: None,
    });
}
