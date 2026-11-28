//! Stock scheduled storm plot effects, in authored row order.
use super::{DisasterKind, DisasterOccurrence, HazardMetadata, refresh_city_free_power};
use crate::{
    ids::{CityId, DistrictId, PlayerId, PlotId, UnitId},
    model::{District, Game, Unit},
    modifier::YieldChannel,
    query,
    rng::Rng,
    rules::{Domain, FormationClass, Ruleset, UnitClass, UnitDef},
};
use std::{cmp::Reverse, collections::BTreeMap, ops::Range};

#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum StormStrength {
    Full = 100,
    Half = 50,
}

#[derive(Clone, Copy)]
enum Damage {
    DestroyImprovement,
    PillageImprovement,
    PillageDistrict,
    PillageBuilding,
    LosePopulation,
    KillCivilian,
    UnitHp { domain: Domain, min: i32 },
}

#[derive(Clone, Copy)]
struct DamageRow {
    effect: Damage,
    chance: u8,
    lowland_chance: Option<u8>,
}

const fn row(effect: Damage, chance: u8) -> DamageRow {
    DamageRow {
        effect,
        chance,
        lowland_chance: None,
    }
}

const fn lowland(effect: Damage, chance: u8) -> DamageRow {
    DamageRow {
        lowland_chance: Some(100),
        ..row(effect, chance)
    }
}

const LAND_HP: Damage = Damage::UnitHp {
    domain: Domain::Land,
    min: 40,
};
const NAVAL_HP: Damage = Damage::UnitHp {
    domain: Domain::Sea,
    min: 40,
};
const SEVERE_NAVAL_HP: Damage = Damage::UnitHp {
    domain: Domain::Sea,
    min: 60,
};

struct StormEffects {
    damage: &'static [DamageRow],
    fertility: &'static [(YieldChannel, u8)],
}

impl StormEffects {
    fn for_storm(kind: DisasterKind, severity: u32) -> Self {
        use Damage::*;
        use YieldChannel::{Food, Production};

        let (damage, fertility): (&[_], &[_]) = match (kind, severity >= 3) {
            (DisasterKind::Blizzard, false) => (
                const {
                    &[
                        row(DestroyImprovement, 25),
                        row(PillageImprovement, 50),
                        row(PillageDistrict, 15),
                        row(PillageBuilding, 40),
                    ]
                },
                &[(Food, 10)],
            ),
            (DisasterKind::Blizzard, true) => (
                const {
                    &[
                        row(DestroyImprovement, 50),
                        row(PillageImprovement, 100),
                        row(PillageDistrict, 50),
                        row(PillageBuilding, 100),
                        row(LosePopulation, 15),
                        row(KillCivilian, 20),
                        row(LAND_HP, 100),
                        row(NAVAL_HP, 60),
                    ]
                },
                &[(Food, 20)],
            ),
            (DisasterKind::Sandstorm, false) => (
                const {
                    &[
                        row(DestroyImprovement, 35),
                        row(PillageImprovement, 75),
                        row(PillageDistrict, 20),
                        row(PillageBuilding, 60),
                    ]
                },
                &[(Food, 10), (Production, 20)],
            ),
            (DisasterKind::Sandstorm, true) => (
                const {
                    &[
                        row(DestroyImprovement, 75),
                        row(PillageImprovement, 100),
                        row(PillageDistrict, 75),
                        row(PillageBuilding, 100),
                        row(LosePopulation, 20),
                        row(KillCivilian, 20),
                        row(LAND_HP, 100),
                        row(NAVAL_HP, 60),
                    ]
                },
                &[(Food, 20), (Production, 30)],
            ),
            (DisasterKind::Tornado, false) => (
                const {
                    &[
                        row(DestroyImprovement, 35),
                        row(PillageImprovement, 75),
                        row(PillageDistrict, 20),
                        row(PillageBuilding, 60),
                    ]
                },
                &[],
            ),
            (DisasterKind::Tornado, true) => (
                const {
                    &[
                        row(DestroyImprovement, 75),
                        row(PillageImprovement, 100),
                        row(PillageDistrict, 75),
                        row(PillageBuilding, 100),
                        row(LosePopulation, 20),
                        row(KillCivilian, 20),
                        row(LAND_HP, 100),
                        row(NAVAL_HP, 100),
                    ]
                },
                &[],
            ),
            (DisasterKind::Hurricane, false) => (
                const {
                    &[
                        row(DestroyImprovement, 25),
                        lowland(PillageImprovement, 50),
                        lowland(PillageDistrict, 15),
                        row(PillageBuilding, 40),
                        row(NAVAL_HP, 60),
                    ]
                },
                &[(Food, 30)],
            ),
            (DisasterKind::Hurricane, true) => (
                const {
                    &[
                        row(DestroyImprovement, 50),
                        row(PillageImprovement, 100),
                        lowland(PillageDistrict, 50),
                        row(PillageBuilding, 100),
                        row(LosePopulation, 15),
                        row(KillCivilian, 20),
                        row(LAND_HP, 100),
                        row(SEVERE_NAVAL_HP, 100),
                    ]
                },
                &[(Food, 45), (Production, 15)],
            ),
            _ => unreachable!("scheduled storm without a plot effect table"),
        };
        Self { damage, fertility }
    }
}

pub(super) fn apply(
    rules: &Ruleset,
    game: &mut Game,
    occurrence: DisasterOccurrence,
    footprint: &[PlotId],
    strength: StormStrength,
) {
    let effects = StormEffects::for_storm(occurrence.kind, occurrence.severity);
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let mut aid_half_points = BTreeMap::<PlayerId, usize>::new();
    let mut record = |owner, half_points, changed| {
        if stock && half_points > 0 || !stock && changed {
            *aid_half_points.entry(owner).or_default() += half_points;
        }
    };
    for &plot in footprint {
        let site = DisasterPlot::new(game, plot);
        let mut property_damaged = false;
        let mut population_changed = false;
        for row in effects.damage {
            if !hit(
                &mut game.rng.gameplay,
                row.chance,
                row.lowland_chance.filter(|_| site.lowland),
                strength,
            ) {
                continue;
            }
            let property = match row.effect {
                Damage::DestroyImprovement => site.damage_improvement(game, true),
                Damage::PillageImprovement => site.damage_improvement(game, false),
                Damage::PillageDistrict => site.pillage_district(game),
                Damage::PillageBuilding => site.pillage_building(rules, game).then_some(true),
                Damage::LosePopulation => {
                    let changed = site.lose_population(rules, game);
                    population_changed |= changed;
                    if changed && let Some(owner) = site.owner {
                        record(owner, 2, true);
                    }
                    continue;
                }
                Damage::KillCivilian => {
                    let (mut last_owner, mut deaths) = (None, 0);
                    site.kill_civilians(rules, game, occurrence.kind, |owner| {
                        last_owner = Some(owner);
                        deaths += 1;
                        if !stock {
                            record(owner, 0, true);
                        }
                    });
                    if let Some(owner) = last_owner {
                        record(owner, 2 * deaths, false);
                    }
                    continue;
                }
                Damage::UnitHp { domain, min } => {
                    let (mut last_owner, mut deaths) = (None, 0);
                    site.damage_units(
                        rules,
                        game,
                        occurrence.kind,
                        domain,
                        min..min + 20,
                        |owner, damaged, killed| {
                            last_owner = Some(owner);
                            deaths += usize::from(killed);
                            if !stock && damaged {
                                record(owner, 0, true);
                            }
                        },
                    );
                    if let Some(owner) = last_owner {
                        record(owner, 2 * deaths, false);
                    }
                    continue;
                }
            };
            let changed = property.unwrap_or(false);
            property_damaged |= changed;
            if let Some(owner) = site.owner {
                let counted = property.is_some()
                    && (!matches!(row.effect, Damage::DestroyImprovement)
                        || !site.resistant_improvement(game));
                record(owner, usize::from(counted), changed);
            }
        }
        apply_fertility(game, &site, &effects, strength);
        if let Some(city) = site.city {
            if property_damaged {
                refresh_city_free_power(rules, game, city);
            }
            if !crate::city_economy::uses_stored_workforce(rules)
                && (property_damaged || population_changed)
            {
                crate::city_economy::assign_citizens(rules, game, city);
            }
        }
    }
    for (victim, half_points) in aid_half_points {
        if !stock || half_points >= 8 {
            crate::congress::disaster(game, victim);
        }
    }
}

fn hit(rng: &mut Rng, chance: u8, override_chance: Option<u8>, strength: StormStrength) -> bool {
    let chance = override_chance.map_or_else(
        || u32::from(chance) * u32::from(strength as u8) / 100,
        u32::from,
    );
    rng.native_below(100) < chance
}

pub(super) struct DisasterPlot {
    plot: PlotId,
    pub(super) owner: Option<PlayerId>,
    pub(super) city: Option<CityId>,
    eligible_district: Option<DistrictId>,
    pub(super) protected_property: bool,
    lowland: bool,
    passable_land: bool,
    passable: bool,
}

impl DisasterPlot {
    pub(super) fn new(game: &Game, plot: PlotId) -> Self {
        let tile = game
            .board
            .get(plot)
            .expect("disaster footprint is on the map");
        let owner = tile.owner;
        let city = owner.and_then(|owner| {
            game.cities.iter().find_map(|(id, city)| {
                (city.owner == owner && (city.plot == plot || city.territory.contains(&plot)))
                    .then_some(id)
            })
        });
        let eligible_district = tile.district.filter(|&id| {
            tile.wonder.is_none()
                && tile.city.is_none()
                && game.districts.get(id).is_some_and(|district| {
                    Some(district.city) == city
                        && district.kind != "city_center"
                        && district.kind != "wonder"
                        && crate::production::district_completed(district)
                })
        });
        let passable_land = query::is_passable_land(tile);
        Self {
            plot,
            owner,
            city,
            eligible_district,
            protected_property: city
                .is_some_and(|id| crate::diplomacy::environmental_damage_immune(game, id)),
            lowland: game
                .systems
                .environment
                .hazards
                .get(&plot)
                .is_some_and(|h| h.lowland.is_some()),
            passable_land,
            passable: passable_land || query::is_navigable_water(tile),
        }
    }

    pub(super) fn resistant_improvement(&self, game: &Game) -> bool {
        game.board
            .get(self.plot)
            .unwrap()
            .improvement
            .as_ref()
            .is_some_and(|improvement| disaster_resistant_improvement(improvement.kind.as_str()))
    }

    pub(super) fn damage_improvement(&self, game: &mut Game, destroy: bool) -> Option<bool> {
        if self.city.is_none() || self.protected_property {
            return None;
        }
        let tile = game.board.get_mut(self.plot).unwrap();
        let improvement = tile.improvement.as_mut()?;
        if destroy && !disaster_resistant_improvement(improvement.kind.as_str()) {
            game.remove_improvement(self.plot);
            crate::resources::note_luxury_plot_change(game, self.plot);
            return Some(true);
        }
        if !self.passable {
            return Some(false);
        }
        let changed = !improvement.pillaged;
        improvement.pillaged = true;
        if changed {
            crate::resources::note_luxury_plot_change(game, self.plot);
        }
        Some(changed)
    }

    pub(super) fn pillage_district(&self, game: &mut Game) -> Option<bool> {
        let id = self
            .eligible_district
            .filter(|_| !self.protected_property)?;
        crate::religion::on_natural_disaster_district_pillaged(game, id);
        let district = game.districts.get_mut(id).unwrap();
        let mut changed = !district.pillaged;
        let buildings: Vec<_> = district.buildings.unpillaged().cloned().collect();
        for building in buildings {
            changed |= pillage_storm_building(district, &building);
        }
        district.set_pillaged(true);
        Some(changed)
    }

    pub(super) fn pillage_building(&self, rules: &Ruleset, game: &mut Game) -> bool {
        let Some(id) = self.eligible_district.filter(|_| !self.protected_property) else {
            return false;
        };
        let district = game.districts.get_mut(id).unwrap();
        if rules
            .districts
            .get(district.kind.as_str())
            .is_none_or(|def| def.defensible)
        {
            return false;
        }
        // Valid stock district inventories have no coexisting eligible buildings
        // at the same base cost. Authored inventories break such ties by key.
        let building = district
            .buildings
            .unpillaged()
            .filter_map(|key| rules.buildings.get(key).map(|def| (Reverse(def.cost), key)))
            .min()
            .map(|(_, key)| key.clone());
        building.is_some_and(|key| pillage_storm_building(district, &key))
    }

    pub(super) fn lose_population(&self, rules: &Ruleset, game: &mut Game) -> bool {
        let Some(id) = self.city else {
            return false;
        };
        let city = game.cities.get_mut(id).unwrap();
        if city.population < 2 {
            return false;
        }
        let old_population = city.population;
        city.population -= 1;
        if crate::city_economy::uses_stored_workforce(rules) {
            crate::city_economy::population_changed(rules, game, id, old_population);
        } else {
            crate::religion::on_population_changed(game, id, old_population);
        }
        true
    }

    pub(super) fn kill_civilians(
        &self,
        rules: &Ruleset,
        game: &mut Game,
        kind: DisasterKind,
        mut record: impl FnMut(PlayerId),
    ) {
        let civilians: Vec<_> = game
            .units
            .ids_at_plot_in_entry_order(self.plot)
            .into_iter()
            .filter_map(|id| {
                let (unit, definition) = exposed_unit(rules, game, id)?;
                (definition.formation_class() == FormationClass::Civilian
                    && !matches!(
                        unit.kind.as_str(),
                        "archaeologist" | "naturalist" | "rock_band" | "great_prophet"
                    )
                    && !storm_immune(game, kind, unit.owner))
                .then_some((id, unit.owner))
            })
            .collect();
        for (id, owner) in civilians {
            remove_casualty(rules, game, id);
            // The effect counts every collected civilian, even after owner defeat.
            record(owner);
        }
    }

    pub(super) fn damage_units(
        &self,
        rules: &Ruleset,
        game: &mut Game,
        kind: DisasterKind,
        domain: Domain,
        range: Range<i32>,
        mut record: impl FnMut(PlayerId, bool, bool),
    ) {
        for id in game.units.ids_at_plot_in_entry_order(self.plot) {
            // Settling an earlier casualty can remove a later plot resident.
            let Some((unit, definition)) = exposed_unit(rules, game, id) else {
                continue;
            };
            if definition.domain != domain
                || definition.formation_class() == FormationClass::Civilian
            {
                continue;
            }
            let owner = unit.owner;
            let rolled_damage = range.start
                + game
                    .rng
                    .gameplay
                    .native_below((range.end - range.start) as u16) as i32;
            let damage = if storm_immune(game, kind, owner) {
                0
            } else if self.owner.is_some_and(|landowner| {
                landowner != owner
                    && storm_immune(game, kind, landowner)
                    && crate::systems::is_at_war(game, owner, landowner)
            }) {
                2 * rolled_damage
            } else {
                rolled_damage
            };
            let unit = game.units.get_mut(id).unwrap();
            unit.hp = unit.hp.saturating_sub(damage).max(0);
            if damage != 0 {
                unit.recovery_eligible = Some(false);
            }
            record(owner, damage != 0, unit.hp == 0);
            if unit.hp == 0 {
                remove_casualty(rules, game, id);
            } else {
                unit.resume_attention();
            }
        }
    }
}

fn disaster_resistant_improvement(kind: &str) -> bool {
    matches!(
        kind,
        "ski_resort" | "mountain_tunnel" | "great_wall" | "qhapaq_nan" | "rock_hewn_church"
    )
}

fn pillage_storm_building(district: &mut District, key: &str) -> bool {
    if matches!(key, "flood_barrier" | "dar_e_mehr") {
        return false;
    }
    district.buildings.set_pillaged(key, true);
    true
}

fn storm_immune(game: &Game, kind: DisasterKind, player: PlayerId) -> bool {
    game.players.get(player).is_some_and(|p| match kind {
        DisasterKind::Blizzard => p.civilization == "russia",
        DisasterKind::Hurricane => p.leader == "hojo_tokimune",
        _ => false,
    })
}

fn remove_casualty(rules: &Ruleset, game: &mut Game, unit: UnitId) {
    if rules.id == crate::content::STOCK_RULESET_ID {
        crate::lifecycle::mark_environmental_casualty(rules, game, unit);
    } else {
        crate::lifecycle::remove_unit(rules, game, unit);
    }
}

fn exposed_unit<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    id: UnitId,
) -> Option<(&'a Unit, &'a UnitDef)> {
    let unit = game.units.get(id)?;
    if unit.hp <= 0
        || crate::espionage::is_covert_unit(game, id)
        || crate::trade::is_trader(&unit.kind)
    {
        return None;
    }
    let definition = rules.units.get(unit.kind.as_str())?;
    (definition.class != UnitClass::Religious).then_some((unit, definition))
}

fn apply_fertility(
    game: &mut Game,
    site: &DisasterPlot,
    effects: &StormEffects,
    strength: StormStrength,
) {
    if !site.passable_land {
        return;
    }
    match game.systems.environment.climate_phase {
        0..=3 => {
            for &(channel, chance) in effects.fertility {
                if hit(&mut game.rng.gameplay, chance, None, strength) {
                    let hazard = game
                        .systems
                        .environment
                        .hazards
                        .entry(site.plot)
                        .or_default();
                    credit_weather_yield(hazard, channel);
                }
            }
        }
        5..=7 => remove_climate_fertility(game, site.plot),
        _ => (),
    }
}

pub(super) fn credit_weather_yield(hazard: &mut HazardMetadata, channel: YieldChannel) {
    let (total, weather) = yield_amounts(hazard, channel);
    *total = total.saturating_add(100);
    *weather = weather.saturating_add(100);
}

pub(super) fn remove_climate_fertility(game: &mut Game, plot: PlotId) {
    let state = &mut game.systems.environment;
    if !(5..=7).contains(&state.climate_phase) {
        return;
    }
    let Some(hazard) = state.hazards.get_mut(&plot) else {
        return;
    };
    let percent = 15 * i64::from(state.climate_phase - 4);
    for channel in [
        YieldChannel::Food,
        YieldChannel::Production,
        YieldChannel::Gold,
        YieldChannel::Science,
        YieldChannel::Culture,
        YieldChannel::Faith,
    ] {
        let (total, weather) = yield_amounts(hazard, channel);
        let count = i64::from(*total / 100);
        if count > 0 {
            let loss = count * percent;
            let roll = i64::from(game.rng.gameplay.native_below(100));
            let removed = (100 * (loss / 100 + i64::from(roll < loss % 100))) as i32;
            *total -= removed;
            *weather = weather.saturating_sub(removed).max(0);
        }
    }
}

fn yield_amounts(hazard: &mut HazardMetadata, channel: YieldChannel) -> (&mut i32, &mut i32) {
    let total = &mut hazard.fertility;
    let weather = &mut hazard.desertifiable_fertility;
    match channel {
        YieldChannel::Food => (&mut total.food, &mut weather.food),
        YieldChannel::Production => (&mut total.production, &mut weather.production),
        YieldChannel::Gold => (&mut total.gold, &mut weather.gold),
        YieldChannel::Science => (&mut total.science, &mut weather.science),
        YieldChannel::Culture => (&mut total.culture, &mut weather.culture),
        YieldChannel::Faith => (&mut total.faith, &mut weather.faith),
    }
}

#[cfg(test)]
mod tests;
