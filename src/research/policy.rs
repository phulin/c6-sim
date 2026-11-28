//! Actor-scoped eligibility and candidates for the Technology and Civics Trees.
use super::{
    ResearchKey, ResearchKind, SelectionPlan, planning, planning::Compiled, scheduled_items, stock,
};
#[cfg(test)]
use crate::model::UnitKind;
use crate::{
    engine::{Command, Obligation, blocking_obligations},
    ids::PlayerId,
    model::{Game, Phase, Player},
    rules::Ruleset,
};
use std::{borrow::Cow, cell::OnceCell};

pub(crate) struct Choices<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    player: Option<&'a Player>,
    direct_civic_player: Option<&'a Player>,
    compiled: Option<&'a Compiled>,
    stock_graphs: OnceCell<Cow<'a, stock::Graphs>>,
}

impl<'a> Choices<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        compiled: Option<&'a Compiled>,
    ) -> Self {
        let active = game
            .players
            .get(actor)
            .filter(|_| game.phase == Phase::Decisions);
        let mut blocking = blocking_obligations(rules, game, actor);
        let player = active.filter(|_| blocking.clone().next().is_none());
        let direct_civic_player =
            active.filter(|_| blocking.all(|need| need == Obligation::PolicyLoadout));
        Self {
            rules,
            game,
            player,
            direct_civic_player,
            compiled,
            stock_graphs: OnceCell::new(),
        }
    }

    pub(crate) fn contains(&self, command: &Command) -> Option<bool> {
        let available = match command {
            Command::ChooseResearch { technology } => {
                self.can_select_direct(ResearchKind::Technology, &(*technology).into())
            }
            Command::ChooseCivic { civic } => {
                self.can_select_direct(ResearchKind::Civic, &(*civic).into())
            }
            Command::ChooseResearchDestination { kind, destination } => self
                .player
                .and_then(|player| {
                    SelectionPlan::destination(
                        self.rules,
                        self.game,
                        player,
                        *kind,
                        destination,
                        self.compiled,
                    )
                })
                .is_some(),
            Command::AppendResearchDestination { kind, destination } => self
                .player
                .and_then(|player| {
                    SelectionPlan::append(
                        self.rules,
                        self.game,
                        player,
                        *kind,
                        destination,
                        self.compiled,
                    )
                })
                .is_some(),
            Command::CancelResearchDestination { kind } => self
                .player
                .and_then(|player| SelectionPlan::cancel_destination(player, *kind))
                .is_some(),
            _ => return None,
        };
        Some(available)
    }

    pub(crate) fn track(&self, kind: ResearchKind) -> impl Iterator<Item = Command> {
        self.direct(kind).chain(self.destination_orders(kind))
    }

    fn reachable_destinations(&self, kind: ResearchKind) -> Vec<&ResearchKey> {
        self.player
            .map_or_else(Vec::new, |player| match self.compiled {
                Some(graph) => graph.reachable_destinations(player, kind),
                None => planning::reachable_destinations(self.rules, self.game, player, kind),
            })
    }

    pub(crate) fn destination_orders(&self, kind: ResearchKind) -> impl Iterator<Item = Command> {
        let mut replacements = Vec::new();
        let mut appends = Vec::new();
        if let Some(player) = self.player {
            let track = kind.track(player);
            let scheduled = scheduled_items(self.rules, self.game, player, kind);
            let graph = self
                .compiled
                .is_none()
                .then(|| {
                    self.stock_graphs
                        .get_or_init(|| stock::Graphs::get(self.rules, self.game))
                })
                .and_then(|graphs| graphs.track(kind));
            let changed = graph.map_or_else(Vec::new, |graph| {
                graph.changed_definitions(self.rules, self.game, kind)
            });
            for key in self.reachable_destinations(kind) {
                let plan = match self.compiled {
                    Some(compiled) => compiled.selection_items(player, kind, key),
                    None => {
                        let stock_items = graph
                            .and_then(|graph| graph.ordered_items(key))
                            .filter(|items| !changed.iter().any(|changed| items.contains(changed)));
                        planning::selection_with_stock_path(
                            self.rules,
                            self.game,
                            player,
                            kind,
                            key,
                            stock_items,
                        )
                    }
                };
                let Some(plan) = plan else { continue };
                if SelectionPlan::changes_destination(track, &plan.items) {
                    replacements.push(Command::ChooseResearchDestination {
                        kind,
                        destination: *key,
                    });
                }
                if plan.items.iter().any(|key| !scheduled.contains(key)) {
                    appends.push(Command::AppendResearchDestination {
                        kind,
                        destination: *key,
                    });
                }
            }
        }
        replacements
            .into_iter()
            .chain(appends)
            .chain(self.cancel(kind))
    }

    fn cancel(&self, kind: ResearchKind) -> Option<Command> {
        let command = Command::CancelResearchDestination { kind };
        (self.contains(&command) == Some(true)).then_some(command)
    }

    pub(crate) fn direct(&self, kind: ResearchKind) -> impl Iterator<Item = Command> {
        let candidates = match (self.direct_player(kind), self.compiled) {
            (Some(player), Some(graph)) => graph.direct_candidates(player, kind),
            (Some(_), None) => kind
                .definitions(self.rules)
                .keys()
                .filter(|key| self.can_select_direct(kind, key))
                .collect(),
            (None, _) => Vec::new(),
        };
        candidates.into_iter().map(|key| match *key {
            ResearchKey::Technology(technology) => Command::ChooseResearch { technology },
            ResearchKey::Civic(civic) => Command::ChooseCivic { civic },
        })
    }

    fn direct_player(&self, kind: ResearchKind) -> Option<&'a Player> {
        match kind {
            ResearchKind::Technology => self.player,
            ResearchKind::Civic => self.direct_civic_player,
        }
    }

    fn can_select_direct(&self, kind: ResearchKind, key: &ResearchKey) -> bool {
        self.direct_player(kind).is_some_and(|player| {
            SelectionPlan::can_select_direct(self.rules, self.game, player, kind, key)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::research::membership::{CivicId, TechnologyId};
    use crate::{
        action_space::ActionFamily,
        engine::{Obligation, Simulator},
        ids::{CityId, Id},
        player_view::PlayerView,
        rng::Rng,
        rules::ResearchDef,
        setup::{GameConfig, new_game},
        systems::PendingCapture,
    };
    use std::sync::Arc;

    fn simulator_with_custom_definitions() -> Simulator {
        let mut rules = Ruleset::stock();
        for (kind, key, prerequisites) in [
            (
                ResearchKind::Technology,
                ResearchKey::Technology(TechnologyId::Mining),
                &[][..],
            ),
            (
                ResearchKind::Technology,
                ResearchKey::Technology(TechnologyId::Masonry),
                &[ResearchKey::Technology(TechnologyId::Mining)],
            ),
            (
                ResearchKind::Technology,
                ResearchKey::Technology(TechnologyId::StealthTechnology),
                &[ResearchKey::Technology(TechnologyId::FutureTech)],
            ),
            (
                ResearchKind::Civic,
                ResearchKey::Civic(CivicId::MilitaryTradition),
                &[][..],
            ),
        ] {
            let definitions = match kind {
                ResearchKind::Technology => &mut rules.technologies,
                ResearchKind::Civic => &mut rules.civics,
            };
            definitions.insert(
                key,
                ResearchDef {
                    cost: 100,
                    prerequisites: prerequisites.to_vec(),
                    ..ResearchDef::default()
                },
            );
        }
        let mut game = new_game(
            &rules,
            GameConfig {
                seed: 37,
                width: 24,
                height: 16,
                major_players: 2,
                city_states: 0,
                ..GameConfig::default()
            },
        )
        .unwrap();
        rules.technologies.insert(
            ResearchKey::Technology(TechnologyId::Telecommunications),
            ResearchDef {
                cost: 100,
                prerequisites: vec![ResearchKey::Technology(TechnologyId::CelestialNavigation)],
                ..ResearchDef::default()
            },
        );
        game.research_layout
            .technologies
            .get_mut(&ResearchKey::Technology(TechnologyId::FutureTech))
            .unwrap()
            .prerequisites = vec![ResearchKey::Technology(TechnologyId::Pottery)];
        game.research_layout
            .civics
            .get_mut(&ResearchKey::Civic(CivicId::FutureCivic))
            .unwrap()
            .prerequisites = vec![ResearchKey::Civic(CivicId::CodeOfLaws)];
        crate::research::initialize_graphs(&rules, &mut game);
        Simulator {
            rules: Arc::new(rules),
            game,
        }
    }

    fn destination(kind: ResearchKind, key: &ResearchKey) -> Command {
        Command::ChooseResearchDestination {
            kind,
            destination: *key,
        }
    }

    fn belongs_to(command: &Command, kind: ResearchKind) -> bool {
        match command {
            Command::ChooseResearch { .. } => kind == ResearchKind::Technology,
            Command::ChooseCivic { .. } => kind == ResearchKind::Civic,
            Command::ChooseResearchDestination { kind: other, .. }
            | Command::AppendResearchDestination { kind: other, .. }
            | Command::CancelResearchDestination { kind: other } => *other == kind,
            _ => false,
        }
    }

    fn assert_research_admission(sim: &Simulator) -> Vec<Command> {
        let baseline = sim.player_view().unwrap();
        let actions = baseline.action_space().unwrap();
        let advertised = ResearchKind::ALL
            .into_iter()
            .flat_map(|kind| baseline.research_options(kind))
            .collect::<Vec<_>>();
        let bound: crate::model::Game =
            serde_json::from_slice(&serde_json::to_vec(&sim.game).unwrap()).unwrap();
        let compiled = Compiled::new(&sim.rules, &bound);
        for (game, graph) in [
            (&sim.game, None),
            (&sim.game, Some(&compiled)),
            (&bound, Some(&compiled)),
        ] {
            let view = PlayerView::new(&sim.rules, game).unwrap();
            let view = if let Some(graph) = graph {
                view.with_research(graph)
            } else {
                view
            };
            for kind in ResearchKind::ALL {
                let track: Vec<_> = advertised
                    .iter()
                    .filter(|command| belongs_to(command, kind))
                    .cloned()
                    .collect();
                assert_eq!(view.research_options(kind), track);
                let keys = kind.definitions(&sim.rules).keys();
                for command in keys
                    .flat_map(|key| {
                        let direct = match kind {
                            ResearchKind::Technology => Command::ChooseResearch {
                                technology: key.technology().unwrap(),
                            },
                            ResearchKind::Civic => Command::ChooseCivic {
                                civic: key.civic().unwrap(),
                            },
                        };
                        [
                            direct,
                            destination(kind, key),
                            Command::AppendResearchDestination {
                                kind,
                                destination: *key,
                            },
                        ]
                    })
                    .chain([Command::CancelResearchDestination { kind }])
                {
                    let expected = track.contains(&command);
                    assert_eq!(view.allows(&command).unwrap(), expected, "{command:?}");
                    assert_eq!(actions.contains(&command), expected, "{command:?}");
                    assert_eq!(
                        sim.validate(view.player(), &command).is_ok(),
                        expected,
                        "{command:?}"
                    );
                }
            }
        }
        advertised
    }

    #[test]
    fn borrowed_research_choices_preserve_disclosure_and_selected_destinations() {
        use ResearchKind::{Civic, Technology};
        let mut sim = simulator_with_custom_definitions();
        let actor = sim.game.active_player;
        let future_destination = destination(
            Technology,
            &ResearchKey::Technology(TechnologyId::FutureTech),
        );
        let child_destination = destination(
            Technology,
            &ResearchKey::Technology(TechnologyId::StealthTechnology),
        );
        let custom_destination =
            destination(Technology, &ResearchKey::Technology(TechnologyId::Masonry));
        let custom_direct = Command::ChooseResearch {
            technology: TechnologyId::Mining,
        };
        let cancel = Command::CancelResearchDestination { kind: Technology };

        let external = Command::ChooseResearch {
            technology: TechnologyId::Telecommunications,
        };
        let opening = assert_research_admission(&sim);
        assert!(!opening.contains(&external));
        assert!(opening.contains(&custom_destination));
        assert!(opening.contains(&custom_direct));
        assert!(!opening.contains(&future_destination));
        assert!(!opening.contains(&child_destination));
        assert!(!opening.contains(&destination(
            Civic,
            &ResearchKey::Civic(CivicId::FutureCivic)
        )));

        sim.execute(actor, custom_destination.clone()).unwrap();
        let queued = assert_research_admission(&sim);
        assert!(!queued.contains(&custom_destination));
        assert!(queued.contains(&custom_direct));
        assert!(queued.contains(&cancel));

        let player = sim.game.players.get_mut(actor).unwrap();
        player.boosted_techs.insert(TechnologyId::FutureTech);
        let revealed = assert_research_admission(&sim);
        assert!(revealed.contains(&future_destination));
        assert!(revealed.contains(&child_destination));
        let repeat = Command::ChooseResearch {
            technology: TechnologyId::FutureTech,
        };
        assert!(!revealed.contains(&repeat));

        let player = sim.game.players.get_mut(actor).unwrap();
        player.technologies.insert(TechnologyId::Pottery);
        player
            .technologies
            .insert(TechnologyId::CelestialNavigation);
        player.technologies.insert(TechnologyId::FutureTech);
        let completed = assert_research_admission(&sim);
        assert!(completed.contains(&repeat));
        assert!(completed.contains(&external));
        assert!(!completed.contains(&future_destination));
        let player = sim.game.players.get_mut(actor).unwrap();
        player.research.additional_completions = u32::MAX;
        assert!(!assert_research_admission(&sim).contains(&repeat));

        let other_actor = sim.game.players.ids().find(|&id| id != actor).unwrap();
        sim.game.systems.pending_captures.insert(
            CityId::from_index(0),
            PendingCapture {
                captor: actor,
                previous_owner: other_actor,
            },
        );
        assert!(assert_research_admission(&sim).iter().any(|command| {
            ResearchKind::ALL
                .into_iter()
                .any(|kind| belongs_to(command, kind))
        }));
    }

    #[test]
    fn mandatory_research_groups_preserve_family_and_member_draws() {
        let mut sim = simulator_with_custom_definitions();
        let actor = sim.game.active_player;
        let city = sim.game.cities.insert(crate::model::City {
            owner: actor,
            production: Some(crate::model::Production::Unit(UnitKind::Warrior.into())),
            ..Default::default()
        });
        let player = sim.game.players.get_mut(actor).unwrap();
        player.cities.push(city);
        player.civic_research.selected = None;
        let view = sim.player_view().unwrap();
        let actions = view.action_space().unwrap();
        assert_eq!(
            view.obligations(),
            &[Obligation::Research, Obligation::Civic]
        );
        let borrowed = Choices::new(&sim.rules, &sim.game, view.player(), None);
        let groups: Vec<Vec<_>> = ResearchKind::ALL
            .into_iter()
            .zip(view.obligations())
            .map(|(kind, need)| {
                borrowed
                    .track(kind)
                    .filter(|command| need.resolves(command))
                    .collect()
            })
            .collect();
        let advertised: Vec<_> = actions
            .families
            .iter()
            .filter_map(|family| {
                if family.resolves.is_empty() {
                    return None;
                }
                let ActionFamily::Base(commands) = &family.choices else {
                    panic!("research obligations must resolve through finite base commands");
                };
                Some(commands.clone())
            })
            .collect();
        assert_eq!(advertised, groups);
        for seed in 0..32 {
            let mut direct_rng = Rng::new(seed);
            let mut space_rng = direct_rng.clone();
            let family = &groups[direct_rng.below(groups.len() as u32).unwrap() as usize];
            let command = family[direct_rng.below(family.len() as u32).unwrap() as usize].clone();
            assert_eq!(actions.sample(&mut space_rng), Some(command));
            assert_eq!(space_rng, direct_rng);
        }
    }
}
