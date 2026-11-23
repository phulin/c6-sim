//! Stock scheduled eruption effects, in event definition order.
use super::*;
use crate::environment::storm_effects::{
    DisasterPlot, credit_weather_yield, disaster_resistant_improvement,
};
use crate::{
    fortifications::{self, FortifiedSiteId},
    hex::{Hex, HexGeometry},
    modifier::YieldChannel,
    rules::{Domain, ResourceClass},
};

#[derive(Clone, Copy)]
enum Damage {
    DestroyImprovement,
    PillageImprovement,
    PillageDistrict,
    PillageBuilding,
    LosePopulation,
    KillCivilian,
    LandUnits,
    Garrison,
    OuterDefenses,
}

struct EruptionEffects {
    damage: &'static [(Damage, u32)],
    hp_damage_min: i32,
    outer_ring_percent: u32,
    fertility: &'static [(YieldChannel, u32)],
}

impl EruptionEffects {
    fn for_site(wonder: Option<NaturalWonder>, severity: u32) -> Self {
        use Damage::*;
        use NaturalWonder::{MountKilimanjaro, MountVesuvius};
        use YieldChannel::{Culture, Food, Production, Science};
        const GENTLE: &[(Damage, u32)] = &[(PillageImprovement, 100), (PillageBuilding, 100)];
        match (wonder, severity) {
            (None, 1) => Self {
                damage: GENTLE,
                hp_damage_min: 0,
                outer_ring_percent: 0,
                fertility: &[(Food, 35), (Production, 15)],
            },
            (None, 2) => Self {
                damage: const { &severe_damage(75, 20) },
                hp_damage_min: 40,
                outer_ring_percent: 0,
                fertility: &[(Food, 50), (Production, 25), (Science, 10)],
            },
            (None, 3) => Self {
                damage: const { &severe_damage(80, 35) },
                hp_damage_min: 60,
                outer_ring_percent: 30,
                fertility: &[(Food, 75), (Production, 35), (Science, 15)],
            },
            (Some(MountKilimanjaro), 1) => Self {
                damage: GENTLE,
                hp_damage_min: 0,
                outer_ring_percent: 0,
                fertility: &[(Food, 50), (Production, 25)],
            },
            (Some(MountKilimanjaro), 2) => Self {
                damage: const { &severe_damage(80, 20) },
                hp_damage_min: 40,
                outer_ring_percent: 0,
                fertility: &[(Food, 50), (Production, 35), (Science, 15)],
            },
            (Some(MountVesuvius), 3) => Self {
                damage: const { &severe_damage(80, 100) },
                hp_damage_min: 70,
                outer_ring_percent: 0,
                fertility: &[(Food, 25), (Production, 25), (Science, 25), (Culture, 50)],
            },
            _ => unreachable!("scheduled eruption without an effect table"),
        }
    }
}

const fn severe_damage(property: u32, casualty: u32) -> [(Damage, u32); 9] {
    use Damage::*;
    [
        (DestroyImprovement, property),
        (PillageImprovement, 100),
        (PillageDistrict, property),
        (PillageBuilding, 100),
        (LosePopulation, casualty),
        (KillCivilian, casualty),
        (LandUnits, 100),
        (Garrison, 100),
        (OuterDefenses, 100),
    ]
}

fn plot_at(geometry: HexGeometry, width: i32, hex: Hex) -> Option<PlotId> {
    let column = hex.q + hex.r.div_euclid(2);
    // A negative exact multiple of the width wraps to an invalid column.
    if column < 0 && column % width == 0 {
        return None;
    }
    geometry.id_at(hex)
}

fn first_ring(geometry: HexGeometry, width: i32, source: Hex) -> impl Iterator<Item = PlotId> {
    // The native direction loop starts at NE on the increasing-Y side.
    [5, 0, 1, 2, 3, 4]
        .into_iter()
        .filter_map(move |direction| plot_at(geometry, width, source.neighbor(direction)))
}

fn second_ring(
    geometry: HexGeometry,
    width: i32,
    epicenter: PlotId,
    source: Hex,
) -> impl Iterator<Item = PlotId> {
    (-2..=2).flat_map(move |dq| {
        (-2..=2).filter_map(move |dr| {
            let candidate = plot_at(
                geometry,
                width,
                Hex {
                    q: source.q + dq,
                    r: source.r + dr,
                },
            )?;
            (geometry.distance(epicenter, candidate) == Some(2)).then_some(candidate)
        })
    })
}

pub(in crate::environment) fn resolve_scheduled_eruption(
    rules: &Ruleset,
    game: &mut Game,
    occurrence: DisasterOccurrence,
) {
    let geometry = game.board.geometry();
    let width = game.board.width as i32;
    let Some(source) = geometry.hex(occurrence.epicenter) else {
        return;
    };
    let wonder = volcanic_wonder(game, occurrence.epicenter);
    let effects = EruptionEffects::for_site(wonder.map(|wonder| wonder.kind), occurrence.severity);
    let sources: Vec<_> = wonder.map_or_else(
        || vec![source],
        |wonder| {
            wonder
                .tiles
                .iter()
                .filter_map(|&plot| geometry.hex(plot))
                .collect()
        },
    );
    let has_outer_ring = wonder.is_none()
        && matches!(
            game.systems.environment.disaster_intensity,
            DisasterIntensity::Heavy | DisasterIntensity::Hyperreal
        );
    let through = game.turn.saturating_add(occurrence.severity - 1);
    game.systems
        .environment
        .volcano_erupting_through
        .insert(occurrence.epicenter, through);
    let mut settlement = Settlement::default();
    for &source in &sources {
        for &(effect, chance) in effects.damage {
            for plot in first_ring(geometry, width, source) {
                if !passable(game, plot) || !eruptable(game, plot) {
                    continue;
                }
                if remove_bonus_resource(rules, game, plot) {
                    crate::resources::note_luxury_plot_change(game, plot);
                    settlement.plot_changed(game, plot, false);
                }
                settlement.apply_damage(rules, game, plot, effect, chance, effects.hp_damage_min);
            }
        }
    }
    if has_outer_ring {
        for plot in second_ring(geometry, width, occurrence.epicenter, source) {
            if !passable(game, plot) {
                continue;
            }
            for &(effect, chance) in effects.damage {
                settlement.apply_damage(
                    rules,
                    game,
                    plot,
                    effect,
                    chance * effects.outer_ring_percent / 100,
                    effects.hp_damage_min,
                );
            }
        }
    }
    settlement.open_aid(game);
    for &source in &sources {
        for &(channel, chance) in effects.fertility {
            for plot in first_ring(geometry, width, source) {
                if !passable(game, plot)
                    || !query::is_passable_land(game.board.get(plot).unwrap())
                    || !eruptable(game, plot)
                    || game.rng.gameplay.native_below(100) >= chance
                {
                    continue;
                }
                let improvement_removed = fertilize(game, plot, channel);
                if improvement_removed {
                    crate::resources::note_luxury_plot_change(game, plot);
                }
                settlement.plot_changed(game, plot, improvement_removed);
            }
        }
    }

    let affected = settlement.finish(rules, game);
    occurrence.record(game, affected);
}

fn passable(game: &Game, plot: PlotId) -> bool {
    let tile = game.board.get(plot).unwrap();
    (query::is_passable_land(tile) || query::is_navigable_water(tile))
        && geography::passable(game, plot)
}

fn eruptable(game: &Game, plot: PlotId) -> bool {
    geography::natural_wonder_at(game, plot).is_none()
        && game
            .board
            .get(plot)
            .unwrap()
            .feature
            .is_none_or(|feature| crate::feature_removal::definition(feature).is_some())
}

fn remove_bonus_resource(rules: &Ruleset, game: &mut Game, plot: PlotId) -> bool {
    let tile = game.board.get_mut(plot).unwrap();
    let bonus = tile
        .resource
        .as_deref()
        .and_then(|key| rules.resources.get(key))
        .is_some_and(|resource| resource.class == ResourceClass::Bonus);
    if bonus {
        tile.resource = None;
    }
    bonus
}

fn fertilize(game: &mut Game, plot: PlotId, channel: YieldChannel) -> bool {
    let tile = game.board.get_mut(plot).unwrap();
    let feature = tile.feature;
    let improvement_removed = tile.improvement.as_ref().is_some_and(|improvement| {
        improvement.kind == "lumber_mill"
            && matches!(feature, Some(Feature::Woods | Feature::Rainforest))
    });
    if improvement_removed {
        tile.improvement = None;
    }
    if feature.is_some() {
        crate::npc::remove_camp(game, plot);
        game.systems.npc.villages.remove(&plot);
    }
    crate::vegetation::set_feature(game, plot, None);
    let hazard = game.systems.environment.hazards.entry(plot).or_default();
    hazard.fire_until = 0;
    hazard.fire_regrowth_until = 0;
    hazard.volcanic_soil = true;
    credit_weather_yield(hazard, channel);
    improvement_removed
}

#[derive(Default)]
struct Settlement {
    affected: BTreeSet<PlotId>,
    dirty_cities: BTreeMap<CityId, bool>,
    aid_half_points: BTreeMap<PlayerId, usize>,
}

impl Settlement {
    fn plot_changed(&mut self, game: &Game, plot: PlotId, power_changed: bool) {
        self.affected.insert(plot);
        self.city_changed(DisasterPlot::new(game, plot).city, power_changed);
    }

    fn city_changed(&mut self, city: Option<CityId>, power_changed: bool) {
        if let Some(city) = city {
            *self.dirty_cities.entry(city).or_default() |= power_changed;
        }
    }

    fn apply_damage(
        &mut self,
        rules: &Ruleset,
        game: &mut Game,
        plot: PlotId,
        effect: Damage,
        chance: u32,
        minimum_hp_damage: i32,
    ) {
        if game.rng.gameplay.native_below(100) >= chance {
            return;
        }
        let site = DisasterPlot::new(game, plot);
        use Damage::*;
        let (changed, owner_half_points) = match effect {
            DestroyImprovement | PillageImprovement => {
                let destroy = matches!(effect, DestroyImprovement);
                let resistant = destroy
                    && game
                        .board
                        .get(plot)
                        .unwrap()
                        .improvement
                        .as_ref()
                        .is_some_and(|improvement| {
                            disaster_resistant_improvement(improvement.kind.as_str())
                        });
                let outcome = site.damage_improvement(game, destroy);
                (
                    outcome.unwrap_or(false),
                    usize::from(outcome.is_some() && !resistant),
                )
            }
            PillageDistrict => {
                let effect = site.pillage_district(game);
                (effect.unwrap_or(false), usize::from(effect.is_some()))
            }
            PillageBuilding => {
                let changed = site.pillage_building(rules, game);
                (changed, usize::from(changed))
            }
            LosePopulation => {
                let changed = site.lose_population(rules, game);
                (changed, 2 * usize::from(changed))
            }
            KillCivilian | LandUnits => {
                let (mut last_owner, mut deaths, mut changed) = (None, 0, false);
                let mut record = |owner, damaged, killed| {
                    last_owner = Some(owner);
                    deaths += usize::from(killed);
                    changed |= damaged || killed;
                };
                if matches!(effect, KillCivilian) {
                    site.kill_civilians(rules, game, DisasterKind::Volcano, |owner| {
                        record(owner, true, true);
                    });
                } else {
                    site.damage_units(
                        rules,
                        game,
                        DisasterKind::Volcano,
                        Domain::Land,
                        minimum_hp_damage..minimum_hp_damage + 20,
                        record,
                    );
                }
                if let Some(owner) = last_owner
                    && deaths > 0
                {
                    *self.aid_half_points.entry(owner).or_default() += 2 * deaths;
                }
                (changed, 0)
            }
            Garrison | OuterDefenses => (
                damage_fortification(
                    rules,
                    game,
                    &site,
                    plot,
                    matches!(effect, OuterDefenses),
                    minimum_hp_damage,
                ),
                0,
            ),
        };
        if changed {
            self.affected.insert(plot);
            match effect {
                DestroyImprovement | PillageImprovement | PillageDistrict | PillageBuilding => {
                    self.city_changed(site.city, true);
                }
                LosePopulation => self.city_changed(site.city, false),
                _ => (),
            }
        }
        if owner_half_points > 0
            && let Some(owner) = site.owner
        {
            *self.aid_half_points.entry(owner).or_default() += owner_half_points;
        }
    }

    fn open_aid(&self, game: &mut Game) {
        for (&owner, &half_points) in &self.aid_half_points {
            if half_points >= 8 {
                crate::congress::disaster(game, owner);
            }
        }
    }

    fn finish(self, rules: &Ruleset, game: &mut Game) -> Vec<PlotId> {
        for (city, power_changed) in self.dirty_cities {
            if power_changed {
                refresh_city_free_power(rules, game, city);
            }
            if !crate::city_economy::uses_stored_workforce(rules) {
                crate::city_economy::assign_citizens(rules, game, city);
            }
        }
        self.affected.into_iter().collect()
    }
}

fn damage_fortification(
    rules: &Ruleset,
    game: &mut Game,
    plot_site: &DisasterPlot,
    plot: PlotId,
    outer: bool,
    min: i32,
) -> bool {
    if plot_site.protected_property {
        return false;
    }
    let tile = game.board.get(plot).unwrap();
    let id = if let Some(city) = tile.city {
        FortifiedSiteId::City(city)
    } else {
        let Some(district) = tile.district else {
            return false;
        };
        FortifiedSiteId::District(district)
    };
    let Some(site) = fortifications::site(rules, game, id).filter(|site| site.completed) else {
        return false;
    };
    if outer && site.remaining == 0 {
        return false;
    }
    let damage = min + game.rng.gameplay.native_below(20) as i32;
    if outer {
        fortifications::apply_site_damage(game, &site, damage as u32, 0, 0);
        damage > 0
    } else {
        fortifications::apply_site_damage(game, &site, 0, damage, 0);
        damage > 0 && site.inner_hp > 0
    }
}
