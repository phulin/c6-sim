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
                rules.stock_unit_location_layer(&unit.kind) == Some(StockUnitLocationLayer::Main)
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
    use crate::{
        MovementPoints,
        culture::{Person, PersonLocation, move_person_to},
        model::{Game, HeldUnitFacts, MainPlotOccupant, PlotId, Unit},
        rules::{Ruleset, StockUnitLocationLayer},
        setup::{GameConfig, new_game},
    };

    #[test]
    fn installed_location_layers_are_independent_of_domain_and_formation() {
        use StockUnitLocationLayer::{Main, Religious, Spy, Trader};

        let mut rules = Ruleset::stock();
        for (kind, layer) in [
            ("trader", Trader),
            ("spy", Spy),
            ("missionary", Religious),
            ("apostle", Religious),
            ("guru", Religious),
            ("inquisitor", Religious),
            ("warrior", Main),
            ("galley", Main),
            ("battering_ram", Main),
            ("warrior_monk", Main),
            ("great_prophet", Main),
            ("rock_band", Main),
        ] {
            assert_eq!(rules.stock_unit_location_layer(&kind.into()), Some(layer));
        }
        assert_eq!(rules.stock_unit_location_layer(&"unknown".into()), None);
        rules.id = "authored".into();
        assert_eq!(rules.stock_unit_location_layer(&"warrior".into()), None);
    }

    #[test]
    fn stock_capture_permission_includes_support_and_excludes_religious_strength() {
        let mut rules = Ruleset::stock();
        let without_strength: Vec<_> = rules
            .units
            .iter()
            .filter(|(kind, definition)| {
                definition.melee == 0
                    && definition.ranged == 0
                    && definition.bombard == 0
                    && rules.stock_unit_can_capture(kind) == Some(true)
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
        for kind in ["warrior", "warrior_monk", "galley", "bomber"] {
            assert_eq!(rules.stock_unit_can_capture(kind), Some(true), "{kind}");
        }
        for kind in [
            "apostle",
            "guru",
            "inquisitor",
            "missionary",
            "great_prophet",
            "settler",
            "builder",
            "archaeologist",
            "naturalist",
            "biplane",
            "fighter",
            "jet_bomber",
            "jet_fighter",
            "p51_mustang",
        ] {
            assert_eq!(rules.stock_unit_can_capture(kind), Some(false), "{kind}");
        }
        assert_eq!(rules.stock_unit_can_capture("unknown"), None);
        rules.id = "authored".into();
        assert_eq!(rules.stock_unit_can_capture("warrior"), None);
    }

    #[test]
    fn mixed_plot_entries_track_real_placements_and_survive_reload() {
        use MainPlotOccupant::{GreatPerson, Unit as PhysicalUnit};

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.units = Default::default();
        let plot = PlotId(20);
        let other = PlotId(21);
        let owner = game.active_player;
        let recipient = game.players.ids().find(|&id| id != owner).unwrap();
        let unit = |kind: &str, plot| Unit {
            kind: kind.into(),
            plot,
            owner,
            hp: 100,
            ..Unit::default()
        };
        let person = |definition: &str, location| Person {
            definition: definition.into(),
            owner,
            location,
            charges: 1,
            activations: 0,
            charge_grants: Default::default(),
        };
        let warrior = game.units.insert(unit("warrior", plot));
        let admiral = 0;
        game.systems.culture.people.push(person(
            "themistocles",
            PersonLocation::OnMap {
                plot: other,
                movement: MovementPoints::ZERO,
                embarked: false,
            },
        ));
        move_person_to(&mut game, admiral, plot, MovementPoints::ZERO);
        let prophet = game.units.insert(unit("great_prophet", plot));
        game.systems
            .culture
            .people
            .push(person("confucius", PersonLocation::Unit(prophet)));
        for kind in [
            "trader",
            "spy",
            "missionary",
            "inquisitor",
            "guru",
            "apostle",
        ] {
            game.units.insert(unit(kind, plot));
        }
        let mut main = vec![
            PhysicalUnit(warrior),
            GreatPerson(admiral),
            PhysicalUnit(prophet),
        ];
        for kind in [
            "builder",
            "battering_ram",
            "archaeologist",
            "naturalist",
            "rock_band",
        ] {
            main.push(PhysicalUnit(game.units.insert(unit(kind, plot))));
        }
        assert_eq!(game.main_plot_occupants_in_entry_order(&rules, plot), main);
        assert_eq!(game.units.ids_at_plot_in_entry_order(plot).len(), 13);

        game.units.relocate(warrior, plot).unwrap();
        assert_eq!(game.main_plot_occupants_in_entry_order(&rules, plot), main);
        game.units
            .transfer_owner(warrior, recipient, Some(HeldUnitFacts::default()))
            .unwrap();
        main.rotate_left(1);
        assert_eq!(game.main_plot_occupants_in_entry_order(&rules, plot), main);
        move_person_to(&mut game, admiral, plot, MovementPoints::ZERO);
        main.rotate_left(1);
        assert_eq!(game.main_plot_occupants_in_entry_order(&rules, plot), main);

        let snapshot = serde_json::to_value(&game).unwrap();
        let ordered = main.clone();
        let mut restored: Game = serde_json::from_value(snapshot.clone()).unwrap();
        assert!(restored.person_plot_entries_valid());
        assert_eq!(
            restored.main_plot_occupants_in_entry_order(&rules, plot),
            main
        );
        restored.units.relocate(prophet, other).unwrap();
        main.remove(0);
        assert_eq!(
            restored.main_plot_occupants_in_entry_order(&rules, plot),
            main
        );
        assert_eq!(
            restored.main_plot_occupants_in_entry_order(&rules, other),
            vec![PhysicalUnit(prophet)],
        );
        restored.units.remove(warrior).unwrap();
        main.retain(|&resident| resident != PhysicalUnit(warrior));
        assert_eq!(
            restored.main_plot_occupants_in_entry_order(&rules, plot),
            main
        );

        let mut legacy = snapshot.clone();
        legacy["units"]
            .as_object_mut()
            .unwrap()
            .remove("person_plot_entries");
        let legacy_game: Game = serde_json::from_value(legacy.clone()).unwrap();
        let physical_order = game.units.ids_at_plot_in_entry_order(plot);
        let mut legacy_order = ordered.clone();
        legacy_order.rotate_right(1);
        assert_eq!(
            legacy_game.main_plot_occupants_in_entry_order(&rules, plot),
            legacy_order
        );
        assert_eq!(
            legacy_game.units.ids_at_plot_in_entry_order(plot),
            physical_order
        );

        legacy["units"]
            .as_object_mut()
            .unwrap()
            .remove("plot_entries");
        let mut legacy_game: Game = serde_json::from_value(legacy).unwrap();
        let mut legacy_order = ordered;
        assert_eq!(
            legacy_order.remove(legacy_order.len() - 2),
            PhysicalUnit(warrior)
        );
        legacy_order.insert(0, PhysicalUnit(warrior));
        assert_eq!(
            legacy_game.main_plot_occupants_in_entry_order(&rules, plot),
            legacy_order
        );
        move_person_to(&mut legacy_game, admiral, other, MovementPoints::ZERO);
        move_person_to(&mut legacy_game, admiral, plot, MovementPoints::ZERO);
        assert_eq!(
            legacy_game.main_plot_occupants_in_entry_order(&rules, plot),
            legacy_order
        );

        let mut duplicate = snapshot;
        duplicate["units"]["person_plot_entries"]["0"]["order"] =
            duplicate["units"]["plot_entries"][warrior.0.to_string()]["order"].clone();
        assert!(serde_json::from_value::<Game>(duplicate).is_err());
    }
}
