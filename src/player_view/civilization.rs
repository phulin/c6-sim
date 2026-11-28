use super::PlayerView;
#[cfg(test)]
use crate::model::CivilizationKind;
#[cfg(test)]
use crate::model::LeaderKind;
#[cfg(test)]
use crate::model::UnitKind;
use crate::{
    action_space::Family,
    civilization::{actions::Command, complete::Choices},
    ids::{CityId, UnitId},
};

impl PlayerView<'_> {
    /// Civilization abilities available from one owned unit, in advertisement order.
    pub fn civilization_unit_options(&self, unit: UnitId) -> Vec<Family> {
        self.civilization_choices()
            .map_or_else(Vec::new, |choices| choices.unit_options(unit))
    }

    /// Civilization abilities that can rush the current construction in one owned city.
    pub fn civilization_city_options(&self, city: CityId) -> Vec<Family> {
        self.civilization_choices()
            .map_or_else(Vec::new, |choices| choices.city_options(city))
    }

    pub(super) fn allows_civilization(&self, command: &Command) -> bool {
        self.civilization_choices()
            .is_some_and(|choices| choices.allows(command))
    }

    pub(crate) fn civilization_choices(&self) -> Option<Choices<'_>> {
        (self.is_alive() && self.can_offer_unit_orders()).then(|| {
            Choices::borrowed(
                self.rules,
                self.game,
                self.actor,
                self.player,
                self.has_published_sightings(),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DistrictKind;
    use crate::model::ImprovementKind;
    use crate::model::PolicyKind;
    use crate::research::membership::CivicId;
    use crate::{
        MovementPoints, Simulator,
        action_space::{ActionFamily, Availability},
        civilization::{CivilizationSelection, complete},
        ids::{PlayerId, PlotId},
        model::{Era, Game, Improvement, PlayerKind, Production, Terrain, Unit},
        rules::Ruleset,
        setup::{GameConfig, new_game_with_roster},
        systems::{PendingCapture, SystemCommand},
        visibility::refresh_visibility,
    };
    use std::sync::Arc;

    fn fixture(civilization: CivilizationKind, leader: LeaderKind) -> Simulator {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game_with_roster(
            &rules,
            GameConfig {
                seed: 42,
                major_players: 2,
                city_states: 0,
                ..Default::default()
            },
            &[
                CivilizationSelection {
                    civilization: civilization,
                    leader: leader,
                },
                CivilizationSelection {
                    civilization: CivilizationKind::Rome,
                    leader: LeaderKind::Trajan,
                },
            ],
        )
        .unwrap();
        Simulator { rules, game }
    }

    fn spawn(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
        crate::lifecycle::insert_unit(
            game,
            Unit {
                owner,
                kind,
                plot,
                hp: 100,
                movement: MovementPoints::from_whole(2),
                charges: 3,
                ..Default::default()
            },
        )
    }

    fn system(command: Command) -> crate::Command {
        crate::Command::System(SystemCommand::Civilization(command))
    }

    fn commands(families: &[Family]) -> Vec<(Command, &Availability)> {
        families
            .iter()
            .flat_map(|family| {
                let ActionFamily::Civilization(commands) = &family.choices else {
                    panic!("expected Civilization commands");
                };
                commands
                    .iter()
                    .cloned()
                    .map(|command| (command, &family.availability))
            })
            .collect()
    }

    fn assert_same_export(view: &PlayerView<'_>, unit: UnitId) {
        let mask = view.action_space().unwrap();
        let exported: Vec<_> = mask
            .families
            .iter()
            .filter(|family| matches!(family.choices, ActionFamily::Civilization(_)))
            .cloned()
            .collect();
        let local = view.civilization_unit_options(unit);
        assert_eq!(
            commands(&local),
            commands(&exported)
                .into_iter()
                .filter(|(command, _)| { command.unit() == unit })
                .collect::<Vec<_>>()
        );
        for (command, _) in commands(&local) {
            assert!(mask.contains(&system(command.clone())));
            assert!(view.allows(&system(command)).unwrap());
        }
    }

    #[test]
    fn civilization_conversion_uses_current_published_barbarian_contacts() {
        let mut sim = fixture(CivilizationKind::China, LeaderKind::QinUnifier);
        let actor = sim.game.active_player;
        let plot = sim
            .game
            .units
            .get(sim.game.players.get(actor).unwrap().units[0])
            .unwrap()
            .plot;
        let adjacent = sim.game.board.neighbors(plot)[0];
        let barbarian = sim
            .game
            .players
            .iter()
            .find(|(_, p)| p.kind == PlayerKind::Barbarian)
            .unwrap()
            .0;
        let source = spawn(&mut sim.game, actor, UnitKind::Warrior, plot);
        let target = spawn(&mut sim.game, barbarian, UnitKind::Warrior, adjacent);
        refresh_visibility(&sim.rules, &mut sim.game);
        let view = sim.player_view().unwrap().with_published_sightings(true);
        let command = system(Command::ConvertBarbarians { unit: source });
        assert_same_export(&view, source);
        assert!(view.allows(&command).unwrap());
        assert!(sim.validate(actor, &command).is_ok());
        for foreign in [target, UnitId(u32::MAX)] {
            assert!(view.civilization_unit_options(foreign).is_empty());
            assert!(
                !view
                    .allows(&system(Command::ConvertBarbarians { unit: foreign }))
                    .unwrap()
            );
        }

        // A contact that is no longer in view must leave the action mask.
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&adjacent);
        let view = sim.player_view().unwrap().with_published_sightings(true);
        assert_same_export(&view, source);
        assert!(view.civilization_unit_options(source).is_empty());
        assert!(!view.allows(&command).unwrap());
        assert!(sim.validate(actor, &command).is_ok());
    }

    #[test]
    fn civilization_retirement_orders_owned_targets_during_capture_obligations() {
        let mut sim = fixture(CivilizationKind::GranColombia, LeaderKind::SimonBolivar);
        let actor = sim.game.active_player;
        let plot = sim
            .game
            .units
            .get(sim.game.players.get(actor).unwrap().units[0])
            .unwrap()
            .plot;
        let starting_warrior = sim
            .game
            .units
            .iter()
            .find(|(_, unit)| unit.owner == actor && unit.kind == UnitKind::Warrior)
            .unwrap()
            .0;
        let commander = spawn(&mut sim.game, actor, UnitKind::ComandanteGeneral, plot);
        let untargeted = spawn(&mut sim.game, actor, UnitKind::ComandanteGeneral, plot);
        for (unit, identity) in [
            (commander, complete::Comandante::ManuelPiar),
            (untargeted, complete::Comandante::RafaelUrdaneta),
        ] {
            sim.game.systems.civilization.generals.insert(
                unit,
                complete::General {
                    identity,
                    era: Era::Classical,
                },
            );
        }
        let first = spawn(&mut sim.game, actor, UnitKind::Warrior, plot);
        let second = spawn(&mut sim.game, actor, UnitKind::Slinger, plot);
        let civilian = spawn(&mut sim.game, actor, UnitKind::Builder, plot);
        let foreign = spawn(&mut sim.game, PlayerId(1), UnitKind::Warrior, plot);
        sim.game.players.get_mut(actor).unwrap().units.reverse();
        let retire = |unit, target| Command::RetireGeneral { unit, target };
        let view = sim.player_view().unwrap();
        assert_same_export(&view, commander);
        assert_same_export(&view, untargeted);
        assert_eq!(
            commands(&view.civilization_unit_options(commander))
                .into_iter()
                .map(|(command, _)| command)
                .collect::<Vec<_>>(),
            [
                retire(commander, Some(starting_warrior)),
                retire(commander, Some(first)),
                retire(commander, Some(second)),
            ]
        );
        for command in [
            retire(commander, None),
            retire(commander, Some(civilian)),
            retire(commander, Some(foreign)),
            retire(untargeted, Some(first)),
        ] {
            assert!(!view.allows(&system(command)).unwrap());
        }
        assert!(view.allows(&system(retire(untargeted, None))).unwrap());

        sim.game.systems.pending_captures.insert(
            CityId(0),
            PendingCapture {
                captor: actor,
                previous_owner: PlayerId(1),
            },
        );
        let view = sim.player_view().unwrap();
        assert!(
            view.allows(&system(retire(commander, Some(first))))
                .unwrap()
        );
    }

    #[test]
    fn civilization_rushes_are_scoped_by_city_and_planting_by_builder() {
        for (identity, production, wonder) in [
            (
                (CivilizationKind::Aztec, LeaderKind::Montezuma),
                Production::District {
                    kind: DistrictKind::Campus,
                    plot: PlotId(0),
                    layout: Default::default(),
                },
                false,
            ),
            (
                (CivilizationKind::China, LeaderKind::QinShiHuang),
                Production::Wonder {
                    kind: crate::model::WonderKind::Pyramids,
                    plot: PlotId(0),
                    layout: Default::default(),
                },
                true,
            ),
        ] {
            let mut sim = fixture(identity.0, identity.1);
            let actor = sim.game.active_player;
            let plot = sim
                .game
                .units
                .get(sim.game.players.get(actor).unwrap().units[0])
                .unwrap()
                .plot;
            let center = sim.game.board.neighbors(plot)[0];
            let site = sim.game.board.get_mut(plot).unwrap();
            *site = crate::model::Plot {
                owner: Some(actor),
                terrain: Terrain::Grassland,
                ..Default::default()
            };
            let player = sim.game.players.get_mut(actor).unwrap();
            player.civics.insert(CivicId::Conservation);
            player.policies.insert(PolicyKind::ResourceManagement);
            let builder = spawn(&mut sim.game, actor, UnitKind::Builder, plot);
            let city = crate::lifecycle::insert_city(
                &mut sim.game,
                crate::model::City {
                    owner: actor,
                    plot: center,
                    population: 3,
                    hp: 200,
                    territory: [center, plot].into(),
                    production: Some(production),
                    ..Default::default()
                },
            );
            refresh_visibility(&sim.rules, &mut sim.game);
            let rush = if wonder {
                Command::RushWonder {
                    unit: builder,
                    city,
                }
            } else {
                Command::RushDistrict {
                    unit: builder,
                    city,
                }
            };
            let view = sim.player_view().unwrap();
            assert_same_export(&view, builder);
            assert_eq!(
                commands(&view.civilization_city_options(city)),
                [(rush.clone(), &Availability::Known)]
            );
            assert_eq!(
                commands(&view.civilization_unit_options(builder)),
                [
                    (rush, &Availability::Known),
                    (Command::PlantWoods { unit: builder }, &Availability::Known),
                ]
            );
            assert!(view.civilization_city_options(CityId(u32::MAX)).is_empty());
        }
    }

    #[test]
    fn civilization_remembered_infrastructure_keeps_hidden_blockers_conditional() {
        let mut sim = fixture(CivilizationKind::Inca, LeaderKind::Pachacuti);
        let actor = sim.game.active_player;
        let plot = sim
            .game
            .units
            .get(sim.game.players.get(actor).unwrap().units[0])
            .unwrap()
            .plot;
        let site = sim.game.board.neighbors(plot)[0];
        sim.game.board.get_mut(site).unwrap().terrain = Terrain::Mountain;
        let unit = spawn(&mut sim.game, actor, UnitKind::Builder, plot);
        let p = sim.game.players.get_mut(actor).unwrap();
        p.civics.insert(CivicId::ForeignTrade);
        p.policies.insert(PolicyKind::Caravansaries);
        p.policies.insert(PolicyKind::MaritimeIndustries);
        p.visible.remove(&site);
        p.discovered.insert(site);
        let remembered = p.known_plots.entry(site).or_default();
        remembered.terrain = Terrain::Mountain;
        remembered.improvement = Some(Improvement {
            kind: ImprovementKind::Mine,
            pillaged: false,
        });
        let order = Command::CreateInfrastructure {
            unit,
            kind: ImprovementKind::QhapaqNan,
            plot: site,
        };
        assert!(sim.validate(actor, &system(order.clone())).is_ok());
        let check = |sim: &Simulator| {
            let view = sim.player_view().unwrap();
            assert_same_export(&view, unit);
            assert!(view.allows(&system(order.clone())).unwrap());
            assert!(
                commands(&view.civilization_unit_options(unit))
                    .into_iter()
                    .any(|(command, access)| {
                        command == order && matches!(access, Availability::Conditional { .. })
                    })
            );
        };
        check(&sim);

        sim.game.board.get_mut(site).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::Mine,
            pillaged: false,
        });
        assert!(sim.validate(actor, &system(order.clone())).is_err());
        check(&sim);

        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .insert(site);
        let view = sim.player_view().unwrap();
        assert_same_export(&view, unit);
        assert!(!view.allows(&system(order)).unwrap());
    }
}
