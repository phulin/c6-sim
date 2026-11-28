use super::{Game, PlotId, Ruleset, Unit, UnitId, UnitStore};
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
    /// Placed unit-store residents in stable unit ID order. Classify the current
    /// unit kinds against the supplied rules after looking up the live plot roster.
    /// A missing layer selects residents with no installed unit definition.
    pub(crate) fn units_in_location_layer<'a>(
        &'a self,
        rules: &'a Ruleset,
        plot: PlotId,
        layer: Option<StockUnitLocationLayer>,
    ) -> impl Iterator<Item = (UnitId, &'a Unit)> {
        self.units
            .units_at(plot)
            .filter(move |(_, unit)| rules.stock_unit_location_layer(unit.kind) == layer)
    }

    /// Unstamped residents precede tracked entries. Their relative order is stable by
    /// unit ID, then by Great Person index, since older saves lack cross-type chronology.
    pub(crate) fn main_plot_occupants_in_entry_order(
        &self,
        rules: &Ruleset,
        plot: PlotId,
    ) -> Vec<MainPlotOccupant> {
        let units = self
            .units_in_location_layer(rules, plot, Some(StockUnitLocationLayer::Main))
            .map(|(id, _)| (self.units.plot_entry_order(id), MainPlotOccupant::Unit(id)));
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
    use super::*;
    use crate::{
        culture::{Person, PersonDefId},
        model::UnitKind,
        rules::UnitClass,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn live_plot_layers_follow_raw_edits_and_installed_definitions() {
        use StockUnitLocationLayer::{Main, Religious, Spy, Trader};

        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.units = UnitStore::new();
        let [plot, other] = [PlotId(0), PlotId(1)];
        let [warrior, apostle, trader, spy, prophet] = [
            UnitKind::Warrior,
            UnitKind::Apostle,
            UnitKind::Trader,
            UnitKind::Spy,
            UnitKind::GreatProphet,
        ]
        .map(|kind| {
            game.units.insert(Unit {
                owner: game.active_player,
                kind,
                plot,
                ..Unit::default()
            })
        });
        let at_plot = |game: &Game, rules: &Ruleset, plot, layer| {
            game.units_in_location_layer(rules, plot, layer)
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };
        assert_eq!(at_plot(&game, &rules, plot, Some(Main)), [warrior, prophet]);
        assert_eq!(at_plot(&game, &rules, plot, Some(Religious)), [apostle]);
        assert_eq!(at_plot(&game, &rules, plot, Some(Trader)), [trader]);
        assert_eq!(at_plot(&game, &rules, plot, Some(Spy)), [spy]);

        let unit = game.units.get_mut(warrior).unwrap();
        unit.kind = UnitKind::Apostle;
        unit.plot = other;
        unit.embarked = true;
        assert_eq!(at_plot(&game, &rules, plot, Some(Main)), [prophet]);
        assert_eq!(at_plot(&game, &rules, other, Some(Religious)), [warrior]);
        game.units.remove(trader).unwrap();
        assert!(at_plot(&game, &rules, plot, Some(Trader)).is_empty());

        rules.units.get_mut(UnitKind::Apostle).unwrap().class = UnitClass::Civilian;
        assert_eq!(at_plot(&game, &rules, plot, Some(Main)), [apostle, prophet]);
        assert_eq!(at_plot(&game, &rules, other, Some(Main)), [warrior]);
        rules.units.remove(UnitKind::GreatProphet);
        assert_eq!(at_plot(&game, &rules, plot, Some(Main)), [apostle]);
        assert_eq!(at_plot(&game, &rules, plot, None), [prophet]);
        let loaded: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        assert_eq!(at_plot(&loaded, &rules, other, Some(Main)), [warrior]);
        assert_eq!(at_plot(&loaded, &rules, plot, None), [prophet]);
    }

    #[test]
    fn main_plot_occupants_keep_entry_order_across_person_representations() {
        use MainPlotOccupant::{GreatPerson, Unit as ResidentUnit};

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.units = UnitStore::new();
        let plot = PlotId(0);
        let owner = game.active_player;
        let unit = |kind| Unit {
            owner,
            kind,
            plot,
            ..Unit::default()
        };
        let first = game.units.insert(unit(UnitKind::Warrior));
        for (definition, location) in [
            (
                PersonDefId::Hypatia,
                PersonLocation::OnMap {
                    plot,
                    movement: Default::default(),
                    embarked: true,
                },
            ),
            (PersonDefId::SiddharthaGautama, PersonLocation::Unplaced),
        ] {
            game.systems.culture.people.push(Person {
                definition,
                owner,
                charges: 1,
                location,
                activations: 0,
                charge_grants: Default::default(),
            });
        }
        game.units.place_person(0, plot);
        game.units.insert(unit(UnitKind::Apostle));
        let second = game.units.insert(unit(UnitKind::GreatProphet));
        game.systems.culture.people[1].location = PersonLocation::Unit(second);
        assert_eq!(
            game.main_plot_occupants_in_entry_order(&rules, plot),
            [ResidentUnit(first), GreatPerson(0), ResidentUnit(second)]
        );
        game.units.place(first, plot).unwrap();
        assert_eq!(
            game.main_plot_occupants_in_entry_order(&rules, plot),
            [GreatPerson(0), ResidentUnit(second), ResidentUnit(first)]
        );
        let other = PlotId(1);
        game.systems.culture.people[0].location = PersonLocation::OnMap {
            plot: other,
            movement: Default::default(),
            embarked: false,
        };
        assert_eq!(
            game.main_plot_occupants_in_entry_order(&rules, plot),
            [ResidentUnit(second), ResidentUnit(first)]
        );
        assert_eq!(
            game.main_plot_occupants_in_entry_order(&rules, other),
            [GreatPerson(0)]
        );
    }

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
