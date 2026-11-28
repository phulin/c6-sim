//! Materialized choices assembled from the scoped queries of a borrowed player view.
use super::PlayerView;
use crate::{
    action_space::{ActionFamily, ActionSpace, Availability, NavigationOptions},
    engine::{Command, Error},
    ids::{CityId, UnitId},
    model::Unit,
    research::ResearchKind,
    tactics::combat_assessment::priority_target,
};

mod air;
mod city_economy;
mod civilization;
mod congress;
mod construction;
mod culture;
mod diplomacy;
mod environment;
mod espionage;
mod religion;
mod tactics;
mod trade;

impl PlayerView<'_> {
    /// Materialize all advertised action families and their availability.
    pub fn action_space(&self) -> Result<ActionSpace, Error> {
        let mut out = ActionSpace {
            obligations: self.obligations().to_vec(),
            ..ActionSpace::default()
        };
        if !self.is_alive() {
            return Ok(out);
        }
        if matches!(self.game.phase, crate::model::Phase::WorldCongress(_)) {
            out.families.extend(self.required_congress_options());
            return Ok(out);
        }
        if !self.can_offer_unit_orders() {
            let obligations = self.obligations();
            out.extend_finite(
                self.government_orders()
                    .chain(self.captured_city_options().into_iter().flatten())
                    .chain(self.research_choices().direct(ResearchKind::Civic)),
                obligations,
            );
            if let Some(options) = self.policy_loadout_options()? {
                out.families.push(options.family(obligations));
            }
            return Ok(out);
        }
        let units = ordered_units(self);
        let cities = ordered_cities(self);
        add_primitives(self, &units, &cities, &mut out)?;
        add_navigation(self, &units, &mut out);
        environment::add(self, &mut out);
        city_economy::add(self, &mut out);
        for &(id, unit) in &units {
            if self.has_ordinary_attack_modes(unit) {
                out.families.extend(self.attack_options(id));
            }
            if priority_target::enabled(self.rules, unit) {
                out.families.extend(priority_target::options(
                    self.rules, self.game, self.actor, id,
                ));
            }
        }
        tactics::add(self, &mut out);
        civilization::add(self, &mut out);
        congress::add(self, &mut out);
        culture::add(self, &mut out);
        air::add(self, &mut out);
        religion::add(self, &mut out);
        diplomacy::add(self, &mut out);
        espionage::add(self, &mut out);
        trade::add(self, &mut out);
        construction::add(self, &cities, &mut out);
        Ok(out)
    }
}

fn ordered_units<'g>(view: &'g PlayerView<'_>) -> Vec<(UnitId, &'g Unit)> {
    let mut units: Vec<_> = view.owned_units().collect();
    units.sort_unstable_by_key(|(id, _)| *id);
    units
}

fn ordered_cities(view: &PlayerView<'_>) -> Vec<CityId> {
    let mut cities: Vec<_> = view.owned_cities().map(|(id, _)| id).collect();
    cities.sort_unstable();
    cities
}

fn add_primitives(
    view: &PlayerView<'_>,
    units: &[(UnitId, &Unit)],
    cities: &[CityId],
    out: &mut ActionSpace,
) -> Result<(), Error> {
    let obligations = view.obligations();
    let research = view.research_choices();
    let unit_orders = units
        .iter()
        .map(|&(id, _)| id)
        .chain(view.owned_unplaced_units().map(|(id, _)| id))
        .flat_map(|id| view.unit_order_options(id));
    let citizen_orders = cities
        .iter()
        .filter_map(|&city| view.city_economy_choices(city))
        .flat_map(|choices| choices.primitive_options().collect::<Vec<_>>());
    let mut ordinary_work = Vec::new();
    let mut harvest_work = Vec::new();
    if view.can_offer_unit_orders() {
        let orders = view.worker_orders();
        for &(id, unit) in units {
            if !view.may_offer_worker_options(id, unit) {
                continue;
            }
            for command in orders.options(id) {
                match command {
                    Command::HarvestResource { .. } | Command::RemoveImprovement { .. } => {
                        harvest_work.push(command);
                    }
                    _ => ordinary_work.push(command),
                }
            }
        }
    }
    out.extend_finite(
        ResearchKind::ALL
            .into_iter()
            .flat_map(|kind| research.direct(kind))
            .chain(view.government_orders())
            .chain(unit_orders)
            .chain(citizen_orders)
            .chain(view.captured_city_options().into_iter().flatten())
            .chain(view.end_turn_option())
            .chain(ResearchKind::ALL.into_iter().flat_map(|kind| {
                research
                    .destinations(kind)
                    .chain(research.append_destinations(kind))
                    .chain(research.cancel(kind))
            }))
            .chain(ordinary_work),
        obligations,
    );
    if let Some(options) = view.policy_loadout_options()? {
        out.families.push(options.family(obligations));
    }
    out.extend_finite(
        units
            .iter()
            .filter_map(|&(id, unit)| {
                (view.may_offer_upgrade_option(unit) && view.upgrade_option(id).is_some())
                    .then_some(Command::UpgradeUnit { unit: id })
            })
            .chain(harvest_work),
        obligations,
    );
    Ok(())
}

fn add_navigation(view: &PlayerView<'_>, units: &[(UnitId, &Unit)], out: &mut ActionSpace) {
    let can_found = view.can_offer_founding();
    for &(id, _) in units {
        if let Some(navigation) = view.navigation(id) {
            let suggestions = navigation.move_to_suggestions();
            if !suggestions.is_empty() {
                out.push(
                    ActionFamily::MoveTo(NavigationOptions {
                        unit: id,
                        destinations: suggestions,
                    }),
                    Availability::Conditional {
                        reason: "Move To may stop if the route is obstructed".into(),
                    },
                    Vec::new(),
                );
            }
            let destinations = navigation.destinations();
            if !destinations.is_empty() {
                out.push(
                    ActionFamily::Navigation(NavigationOptions {
                        unit: id,
                        destinations,
                    }),
                    Availability::Conditional {
                        reason: "Movement order resolution may reveal an obstruction or stop at inaccessible terrain".into(),
                    },
                    Vec::new(),
                );
            }
        }
        let swaps: Vec<_> = view
            .swap_unit_destinations(id)
            .into_iter()
            .map(|to| Command::SwapUnits { unit: id, to })
            .collect();
        if !swaps.is_empty() {
            out.push(
                ActionFamily::Base(swaps),
                Availability::Conditional {
                    reason: "Swap Units requires an unobstructed move in both directions".into(),
                },
                Vec::new(),
            );
        }
        if can_found && view.founder_available(id) {
            out.push(
                ActionFamily::FoundCity(view.founding_option(id)),
                Availability::Known,
                Vec::new(),
            );
        }
    }
}

#[cfg(test)]
mod tests;
