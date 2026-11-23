//! Shared damage rows used by scheduled eruptions and river floods.
use super::*;
use crate::{
    environment::storm_effects::DisasterPlot,
    fortifications::{self, FortifiedSiteId},
    rules::Domain,
};

#[derive(Clone, Copy)]
pub(super) enum Damage {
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

pub(super) const fn severe_land_damage(property: u32, casualty: u32) -> [(Damage, u32); 9] {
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

pub(super) struct Settlement {
    kind: DisasterKind,
    affected: BTreeSet<PlotId>,
    dirty_cities: BTreeMap<CityId, bool>,
    aid_half_points: BTreeMap<PlayerId, usize>,
}

impl Settlement {
    pub(super) fn new(kind: DisasterKind) -> Self {
        Self {
            kind,
            affected: BTreeSet::new(),
            dirty_cities: BTreeMap::new(),
            aid_half_points: BTreeMap::new(),
        }
    }

    pub(super) fn plot_changed(&mut self, game: &Game, plot: PlotId, power_changed: bool) {
        self.affected.insert(plot);
        self.city_changed(DisasterPlot::new(game, plot).city, power_changed);
    }

    fn city_changed(&mut self, city: Option<CityId>, power_changed: bool) {
        if let Some(city) = city {
            *self.dirty_cities.entry(city).or_default() |= power_changed;
        }
    }

    pub(super) fn apply_damage(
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
                let resistant = destroy && site.resistant_improvement(game);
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
                    site.kill_civilians(rules, game, self.kind, |owner| {
                        record(owner, true, true);
                    });
                } else {
                    site.damage_units(
                        rules,
                        game,
                        self.kind,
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

    pub(super) fn open_aid(&self, game: &mut Game) {
        for (&owner, &half_points) in &self.aid_half_points {
            if half_points >= 8 {
                crate::congress::disaster(game, owner);
            }
        }
    }

    pub(super) fn finish(self, rules: &Ruleset, game: &mut Game) -> Vec<PlotId> {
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
