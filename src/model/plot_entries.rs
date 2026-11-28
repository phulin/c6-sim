use super::{Game, PlotId, Ruleset, UnitId, UnitStore};
use crate::{culture::PersonLocation, rules::StockUnitLocationLayer};

/// A resident of the stock game's main plot layer. A linked Great Person uses its unit ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MainPlotOccupant {
    Unit(UnitId),
    GreatPerson(u32),
}

impl UnitStore {
    pub(crate) fn place_person(&mut self, person: u32, plot: PlotId) {
        let entry = self.next_plot_entry(plot);
        self.person_plot_entries.insert(person, entry);
    }

    pub(crate) fn remove_person_placement(&mut self, person: u32) {
        if self.person_plot_entries.contains_key(&person) {
            self.person_plot_entries.remove(&person);
        }
    }
}

impl Game {
    /// Unstamped residents precede tracked entries. Their relative order is stable by
    /// unit ID, then by Great Person index, since older saves lack cross-type chronology.
    pub(crate) fn main_plot_occupants_in_entry_order(
        &self,
        rules: &Ruleset,
        plot: PlotId,
    ) -> Vec<MainPlotOccupant> {
        let units = self
            .units
            .units_at_plot_with_order(plot)
            .filter(|(_, unit, _)| {
                rules.stock_unit_location_layer(unit.kind) == Some(StockUnitLocationLayer::Main)
            })
            .map(|(id, _, order)| (order, MainPlotOccupant::Unit(id)));
        let people =
            self.systems
                .culture
                .people
                .iter()
                .enumerate()
                .filter_map(|(index, person)| {
                    let (at, _) = person.on_map()?;
                    if at != plot {
                        return None;
                    }
                    let person = index as u32;
                    let order = self
                        .units
                        .person_plot_entries
                        .get(&person)
                        .filter(|entry| entry.plot == plot)
                        .map(|entry| entry.order);
                    Some((order, MainPlotOccupant::GreatPerson(person)))
                });
        let mut residents: Vec<_> = units.chain(people).collect();
        residents.sort_unstable();
        residents.into_iter().map(|(_, id)| id).collect()
    }

    pub(crate) fn person_plot_entries_valid(&self) -> bool {
        self.units.person_plot_entries.iter().all(|(&id, entry)| {
            self.systems
                .culture
                .people
                .get(id as usize)
                .is_some_and(|person| {
                    matches!(person.location, PersonLocation::OnMap { plot, .. } if plot == entry.plot)
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{model::UnitKind, rules::Ruleset};

    #[test]
    fn stock_capture_permission_includes_support_and_excludes_religious_strength() {
        let rules = Ruleset::stock();
        let without_strength: Vec<_> = rules
            .units
            .iter()
            .filter(|(kind, definition)| {
                definition.melee == 0
                    && definition.ranged == 0
                    && definition.bombard == 0
                    && rules.stock_unit_can_capture(*kind) == Some(true)
            })
            .map(|(kind, _)| kind.as_str())
            .collect();
        assert_eq!(
            without_strength,
            [
                "anti_air_gun",
                "battering_ram",
                "drone",
                "medic",
                "military_engineer",
                "mobile_sam",
                "observation_balloon",
                "rock_band",
                "siege_tower",
                "supply_convoy",
            ]
        );
        for kind in [
            UnitKind::Warrior,
            UnitKind::WarriorMonk,
            UnitKind::Galley,
            UnitKind::Bomber,
        ] {
            assert_eq!(rules.stock_unit_can_capture(kind), Some(true), "{kind}");
        }
        for kind in [
            UnitKind::Apostle,
            UnitKind::Guru,
            UnitKind::Inquisitor,
            UnitKind::Missionary,
            UnitKind::GreatProphet,
            UnitKind::Settler,
            UnitKind::Builder,
            UnitKind::Archaeologist,
            UnitKind::Naturalist,
            UnitKind::Biplane,
            UnitKind::Fighter,
            UnitKind::JetBomber,
            UnitKind::JetFighter,
            UnitKind::P51Mustang,
        ] {
            assert_eq!(rules.stock_unit_can_capture(kind), Some(false), "{kind}");
        }
        assert_eq!(rules.stock_unit_can_capture(UnitKind::GreatScientist), None);
    }
}
