use crate::research::ResearchKey;
#[cfg(test)]
use crate::research::membership::CivicId;
use crate::research::membership::TechnologyId;
mod actions;
pub(crate) mod capture;
mod combat_context;
pub(crate) mod defeat;
mod harvest;
pub(crate) mod workers;
pub(crate) use crate::lifecycle::remove_unit;
use crate::model::UnitKind;
#[allow(
    unused_imports,
    reason = "the City Assault planner will consume the forecast"
)]
pub(crate) use actions::city_attack_forecast;
pub(crate) use actions::{
    MovementAttempt, apply_move, blocking_obligations, blocking_obligations_with_rules,
    check_action_gate, obligations as observed_obligations, own_unit, replace_captured_civilian,
};
pub(crate) use combat_context::{TerrainDefense, terrain_and_fortification_defense};
mod events;
pub use events::{
    CombatKiller, Flow, GameEvent, ProductionSource, ResolutionPhase, emit_game_event,
};
/// Pre-release simulator snapshot contract; incompatible schemas reject explicitly.
pub const SNAPSHOT_VERSION: u32 = 61;
mod commands;
mod routes;
pub(crate) use routes::stock_swap::allows_observed as allows_observed_swap;
mod turn;
use crate::civilization::is_district;
use crate::model::BuildingKind;
use crate::model::ResourceKind;
use crate::{
    ids::*,
    model::{City, District, Feature, Game, Phase, Player, PlayerKind, Unit, WonderKind},
    modifier::UnitAcquisitionSource,
    research::planning::Compiled,
    rules::{DecisionRules, Ruleset, compiled_construction::ConstructionCatalog},
    tactics::combat_assessment::ResolvedAttackTarget,
};
pub use commands::*;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

type ActivationRules<'a, 'r> = (&'a Compiled, &'a DecisionRules<'r>);
pub(crate) use turn::{
    initialize_first_activation, preflight_end_turn, stock_rest_healing_estimate,
};

pub struct Simulator {
    pub rules: Arc<Ruleset>,
    pub game: Game,
}

/// Runs a sequence of decisions with exclusive access to the authoritative game.
/// The first successful command establishes the baseline for scoped publication.
pub struct DecisionSession<'a> {
    rules: &'a Arc<Ruleset>,
    game: &'a mut Game,
    compiled_rules: DecisionRules<'a>,
    publication: events::PublicationState,
    verify: bool,
    research: Compiled,
    terms_budget: OnceLock<crate::action_space::TermsBudget>,
}

pub(crate) struct NpcDecisionChanges {
    pub(crate) units: Vec<UnitId>,
    pub(crate) sight: crate::visibility::NpcSightChanges,
}

impl DecisionSession<'_> {
    pub fn game(&self) -> &Game {
        self.game
    }

    /// Borrow the current actor's knowledge at this decision boundary.
    pub fn player_view(&self) -> Result<crate::player_view::PlayerView<'_>, Error> {
        Ok(crate::player_view::PlayerView::new(self.rules, self.game)?
            .with_research(&self.research)
            .with_decision_rules(&self.compiled_rules)
            .with_terms_budget(&self.terms_budget)
            .with_published_sightings(self.publication.counts() != (0, 0)))
    }

    pub(crate) fn next_policy_seed(&mut self) -> u64 {
        self.game.rng.policy.next_u64()
    }

    pub fn execute(&mut self, actor: PlayerId, command: Command) -> Result<Report, Error> {
        // Any command can affect the treasury projection, including through publication.
        self.terms_budget.take();
        let catalog = ConstructionCatalog::new(&self.compiled_rules);
        let compiled = Some((&self.research, &catalog));
        if !self.verify {
            return Simulator::execute_with_publication(
                self.rules,
                self.game,
                actor,
                command,
                &mut self.publication,
                compiled,
            );
        }
        let mut oracle = self.game.clone();
        crate::research_boosts::untrack(&mut oracle);
        let command_description =
            format!("turn {} for {actor:?}: {command:?}", self.game.turn);
        let expected = Simulator::execute_with_publication(
            self.rules,
            &mut oracle,
            actor,
            command.clone(),
            &mut events::PublicationState::default(),
            None,
        );
        let actual = Simulator::execute_with_publication(
            self.rules,
            self.game,
            actor,
            command,
            &mut self.publication,
            compiled,
        );
        assert_eq!(
            serde_json::to_value(&actual).expect("command result is serializable"),
            serde_json::to_value(&expected).expect("command result is serializable"),
            "publication changed the report for {actor:?} using {command_description}",
        );
        assert_eq!(
            self.game.rng, oracle.rng,
            "scoped publication changed RNG"
        );
        assert_publication_equivalent(self.game, &oracle, &command_description);
        actual
    }

    pub(crate) fn begin_npc_policy_action(&mut self, actor: PlayerId) -> bool {
        if self.publication.begin_policy_observation(actor) {
            self.game.units.take_policy_changes();
            return true;
        }
        false
    }

    pub(crate) fn npc_policy_action_changes(
        &mut self,
        selected: UnitId,
    ) -> Option<NpcDecisionChanges> {
        let writes = self.game.units.take_policy_changes();
        self.game.units.stop_policy_changes();
        let sight = self.publication.finish_policy_observation()?;
        let mut units = writes?;
        // Rejected or stopped movement can still use up this particular order
        // in the policy even when it did not edit the unit store.
        units.push(selected);
        Some(NpcDecisionChanges { units, sight })
    }

    pub(crate) fn publication_counts(&self) -> (u64, u64) {
        self.publication.counts()
    }
}

impl Drop for DecisionSession<'_> {
    fn drop(&mut self) {
        self.publication.stop(self.game);
    }
}

fn assert_publication_equivalent(actual: &Game, expected: &Game, context: &str) {
    let actual = serde_json::to_vec(actual).expect("game is serializable");
    let expected = serde_json::to_vec(expected).expect("game is serializable");
    if actual == expected {
        return;
    }
    let actual: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&actual).expect("serialized game is an object");
    let expected: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&expected).expect("serialized game is an object");
    fn first_difference<'a>(
        before: &'a serde_json::Value,
        after: &'a serde_json::Value,
        path: String,
    ) -> (String, &'a serde_json::Value, &'a serde_json::Value) {
        match (before, after) {
            (serde_json::Value::Object(before), serde_json::Value::Object(after)) => {
                for key in before.keys().chain(after.keys()) {
                    let before = before.get(key).unwrap_or(&serde_json::Value::Null);
                    let after = after.get(key).unwrap_or(&serde_json::Value::Null);
                    if before != after {
                        return first_difference(before, after, format!("{path}.{key}"));
                    }
                }
            }
            (serde_json::Value::Array(before), serde_json::Value::Array(after)) => {
                for (index, (before, after)) in before.iter().zip(after).enumerate() {
                    if before != after {
                        return first_difference(before, after, format!("{path}[{index}]"));
                    }
                }
            }
            _ => {}
        }
        (path, before, after)
    }

    for field in actual.keys().chain(expected.keys()) {
        let actual = actual.get(field).unwrap_or(&serde_json::Value::Null);
        let expected = expected.get(field).unwrap_or(&serde_json::Value::Null);
        if actual != expected {
            let (path, actual, expected) = first_difference(actual, expected, field.clone());
            let truncate =
                |value: &serde_json::Value| value.to_string().chars().take(120).collect::<String>();
            panic!(
                "scoped publication changed game field {path} during {context}: {} != {}",
                truncate(actual),
                truncate(expected)
            );
        }
    }
}

#[cfg(test)]
mod publication_tests {
    use super::*;
    use crate::{
        action_space::{ActionSpace, Availability},
        content::stock_ruleset,
        research::{self, ResearchKind},
        rules::ResearchDef,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn stock_unit_kinds_survive_snapshot_and_publish_founding() {
        let rules = Arc::new(stock_ruleset());
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let mut managed = Simulator::new(Arc::clone(&rules), game).unwrap();
        let snapshot = managed.snapshot_json().unwrap();
        let mut standalone = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
        let mut session = managed.decision_session();
        let view = session.player_view().unwrap();
        let standalone_view = standalone.player_view().unwrap();
        assert_eq!(view.player(), standalone_view.player());
        assert_eq!(view.obligations(), standalone_view.obligations());
        assert_eq!(
            view.owned_units()
                .map(|(id, unit)| (id, &unit.kind, unit.plot))
                .collect::<Vec<_>>(),
            standalone_view
                .owned_units()
                .map(|(id, unit)| (id, &unit.kind, unit.plot))
                .collect::<Vec<_>>(),
        );
        let settler = view
            .owned_units()
            .find(|(_, unit)| unit.kind == UnitKind::Settler)
            .unwrap()
            .0;
        let command = Command::FoundCity {
            settler,
            name: "Replay City".into(),
        };
        assert!(view.allows(&command).unwrap());
        assert!(standalone_view.allows(&command).unwrap());
        let live_actions = view.action_space().unwrap();
        let restored_actions = standalone_view.action_space().unwrap();
        assert_eq!(
            live_actions.availability(&command),
            Some(&Availability::Known)
        );
        assert_eq!(
            serde_json::to_vec(&live_actions).unwrap(),
            serde_json::to_vec(&restored_actions).unwrap()
        );
        let actor = view.player();
        let actual = session.execute(actor, command.clone()).unwrap();
        let expected = standalone.execute(actor, command).unwrap();
        assert_eq!(
            serde_json::to_vec(&actual).unwrap(),
            serde_json::to_vec(&expected).unwrap()
        );
        drop(session);
        assert_eq!(managed.game.rng, standalone.game.rng);
        assert_eq!(
            managed.snapshot_json().unwrap(),
            standalone.snapshot_json().unwrap()
        );

        let mut invalid: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
        invalid["game"]["units"]["slots"][0]["kind"] = "missing_unit_type".into();
        assert!(
            matches!(Simulator::from_snapshot_json(Arc::clone(&rules), &invalid.to_string()), Err(Error::Snapshot(reason)) if reason.contains("unknown unit missing_unit_type"))
        );
        invalid["game"]["units"]["slots"][0]["kind"] = "great_scientist".into();
        assert!(
            matches!(Simulator::from_snapshot_json(rules, &invalid.to_string()), Err(Error::Snapshot(reason)) if reason == "invalid unit owner, plot or kind")
        );
    }

    #[test]
    fn managed_commands_match_full_publication_and_legal_choices() {
        let rules = Arc::new(stock_ruleset());
        let game = new_game(
            &rules,
            GameConfig {
                width: 24,
                height: 16,
                seed: 42,
                major_players: 2,
                city_states: 1,
                ..Default::default()
            },
        )
        .unwrap();
        let mut sim = Simulator::new(Arc::clone(&rules), game.clone()).unwrap();
        let mut oracle = Simulator::new(rules, game).unwrap();
        let mut managed = sim.decision_session();
        managed.verify = true;
        managed.publication = events::PublicationState::managed(true);
        let picks: [fn(&Command) -> bool; 4] = [
            |command: &Command| matches!(command, Command::FoundCity { .. }),
            |command: &Command| matches!(command, Command::ChooseResearch { .. }),
            |command: &Command| matches!(command, Command::MoveUnit { .. }),
            |command: &Command| matches!(command, Command::SetProduction { .. }),
        ];
        for pick in picks {
            let view = managed.player_view().unwrap();
            let oracle_view = oracle.player_view().unwrap();
            assert_eq!(view.obligations(), oracle_view.obligations());
            let legal = view.action_space().unwrap().representative_commands();
            assert_eq!(
                legal,
                oracle_view
                    .action_space()
                    .unwrap()
                    .representative_commands()
            );
            let command = legal.into_iter().find(pick).unwrap();
            let actor = view.player();
            let move_support_work = matches!(command, Command::MoveUnit { .. }).then(|| {
                managed
                    .game
                    .bookkeeping
                    .sight_sites
                    .as_ref()
                    .unwrap()
                    .player_support_work
            });
            let report = managed.execute(actor, command.clone()).unwrap();
            let expected = oracle.execute(actor, command).unwrap();
            assert_eq!(report.events, expected.events);
            if let Some(before) = move_support_work {
                assert_eq!(
                    managed
                        .game
                        .bookkeeping
                        .sight_sites
                        .as_ref()
                        .unwrap()
                        .player_support_work,
                    before
                );
            }
        }
        let (scoped, full) = managed.publication_counts();
        assert!(scoped > 0 && full > 0);
    }

    fn stock_research_replay_game(rules: &Ruleset) -> (Game, PlayerId) {
        let mut game = new_game(
            rules,
            GameConfig {
                width: 24,
                height: 16,
                seed: 42,
                major_players: 1,
                city_states: 0,
                barbarians: false,
                victory_conditions: crate::model::VictoryConditions::from_enabled([]),
                ..Default::default()
            },
        )
        .unwrap();
        // These replays bank Culture before exercising explicit research selection.
        game.players
            .get_mut(game.active_player)
            .unwrap()
            .civic_research
            .selected = None;
        let (free_cities, _) = crate::lifecycle::free_cities_recipient(&game).unwrap();
        (game, free_cities)
    }

    fn complete_replay_round(
        actor: PlayerId,
        free_cities: PlayerId,
        mut end_turn: impl FnMut() -> Report,
    ) {
        assert_eq!(end_turn().next_player, Some(free_cities));
        assert_eq!(end_turn().next_player, Some(actor));
    }

    #[test]
    fn managed_research_commands_match_standalone_replay_across_snapshots_and_rule_edits() {
        let rules = Arc::new(stock_ruleset());
        let (mut game, free_cities) = stock_research_replay_game(&rules);
        let actor = game.active_player;
        let technology = ResearchKind::Technology;
        let civic = ResearchKind::Civic;
        let technology_budget = [
            ResearchKey::Technology(TechnologyId::Pottery),
            ResearchKey::Technology(TechnologyId::Writing),
        ]
        .iter()
        .map(|key| research::full_cost(&rules, &game, technology, key).unwrap())
        .sum();
        research::credit_income(&rules, &mut game, actor, technology, technology_budget).unwrap();
        let civic_budget = research::full_cost(
            &rules,
            &game,
            civic,
            &ResearchKey::Civic(CivicId::CodeOfLaws),
        )
        .unwrap();
        research::credit_income(&rules, &mut game, actor, civic, civic_budget).unwrap();
        let mut managed = Simulator::new(Arc::clone(&rules), game.clone()).unwrap();
        let mut standalone = Simulator::new(rules, game).unwrap();

        let compare = |managed: &mut Simulator, standalone: &mut Simulator, command: Command| {
            let mut session = managed.decision_session();
            let view = session.player_view().unwrap();
            let standalone_view = standalone.player_view().unwrap();
            let actor = view.player();
            assert_eq!(actor, standalone_view.player());
            assert_eq!(view.obligations(), standalone_view.obligations());
            for kind in [technology, civic] {
                assert_eq!(
                    view.research_options(kind),
                    standalone_view.research_options(kind)
                );
            }
            assert_eq!(
                view.action_space().unwrap().representative_commands(),
                standalone_view
                    .action_space()
                    .unwrap()
                    .representative_commands(),
            );
            assert!(
                view.allows(&command).unwrap(),
                "expected a legal command: {command:?}",
            );
            let description = format!("{command:?}");
            let expected = standalone.execute(actor, command.clone()).unwrap();
            let actual = session.execute(actor, command).unwrap();
            assert_eq!(
                serde_json::to_value(&actual).unwrap(),
                serde_json::to_value(expected).unwrap(),
            );
            assert_eq!(session.game().rng, standalone.game.rng);
            assert_publication_equivalent(session.game(), &standalone.game, &description);
            actual
        };
        let next_round = |managed: &mut Simulator, standalone: &mut Simulator| {
            complete_replay_round(actor, free_cities, || {
                compare(managed, standalone, Command::EndTurn)
            });
        };
        compare(
            &mut managed,
            &mut standalone,
            Command::ChooseResearch {
                technology: TechnologyId::Pottery,
            },
        );
        compare(
            &mut managed,
            &mut standalone,
            Command::ChooseCivic {
                civic: CivicId::CodeOfLaws,
            },
        );
        // Stock choices spend saved research work at the next activation.
        next_round(&mut managed, &mut standalone);
        let policies = standalone
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|command| matches!(command, Command::SetPolicies { .. }))
            .expect("Code of Laws completion offers a policy loadout");
        compare(&mut managed, &mut standalone, policies);

        for simulator in [&mut managed, &mut standalone] {
            for (kind, key) in [
                (technology, &ResearchKey::Technology(TechnologyId::Writing)),
                (civic, &ResearchKey::Civic(CivicId::ForeignTrade)),
            ] {
                assert!(
                    research::grant_boost(&simulator.rules, &mut simulator.game, actor, key, kind,)
                        .unwrap()
                );
            }
            let rules = Arc::make_mut(&mut simulator.rules);
            let custom = ResearchDef {
                cost: 100,
                ..Default::default()
            };
            rules
                .technologies
                .insert(TechnologyId::Archery.into(), custom.clone());
            rules
                .civics
                .insert(CivicId::MilitaryTradition.into(), custom);
        }
        let saved = managed.snapshot_json().unwrap();
        assert_eq!(saved, standalone.snapshot_json().unwrap());
        let mut restored =
            Simulator::from_snapshot_json(Arc::clone(&managed.rules), &saved).unwrap();
        assert_eq!(saved, restored.snapshot_json().unwrap());
        let command = Command::ChooseResearchDestination {
            kind: technology,
            destination: ResearchKey::Technology(TechnologyId::Writing),
        };
        compare(&mut managed, &mut restored, command);
        compare(
            &mut managed,
            &mut restored,
            Command::ChooseCivic {
                civic: CivicId::ForeignTrade,
            },
        );
        next_round(&mut managed, &mut restored);
        let player = managed.game.players.get(actor).unwrap();
        assert!(player.technologies.contains(&TechnologyId::Writing));
        assert!(player.boosted_techs.contains(&TechnologyId::Writing));
        assert!(player.boosted_civics.contains(&CivicId::ForeignTrade));
        assert_eq!(
            managed.snapshot_json().unwrap(),
            restored.snapshot_json().unwrap()
        );
    }

    #[test]
    fn managed_construction_rechecks_research_completions_and_obsolescence() {
        let mut rules = stock_ruleset();
        let requirements = crate::rules::Requirements {
            technology: Some(TechnologyId::Pottery),
            civic: Some(CivicId::CodeOfLaws),
            ..Default::default()
        };
        let scout = rules.units.get_mut(UnitKind::Scout).unwrap();
        scout.requirements = requirements.clone();
        scout.obsolete_technology = Some(TechnologyId::Writing);
        rules
            .buildings
            .get_mut(BuildingKind::Monument)
            .unwrap()
            .requirements = requirements.clone();
        rules.projects.insert(
            crate::model::ProjectKind::HarborShipping,
            crate::rules::ProjectDef {
                cost: 6_000,
                requirements,
                ..Default::default()
            },
        );
        let rules = Arc::new(rules);
        let (mut game, free_cities) = stock_research_replay_game(&rules);
        let actor = game.active_player;
        let technology_budget = [
            ResearchKey::Technology(TechnologyId::Mining),
            ResearchKey::Technology(TechnologyId::Pottery),
            ResearchKey::Technology(TechnologyId::Writing),
        ]
        .iter()
        .map(|key| research::full_cost(&rules, &game, ResearchKind::Technology, key).unwrap())
        .sum();
        research::credit_income(
            &rules,
            &mut game,
            actor,
            ResearchKind::Technology,
            technology_budget,
        )
        .unwrap();
        let civic_budget = research::full_cost(
            &rules,
            &game,
            ResearchKind::Civic,
            &ResearchKey::Civic(CivicId::CodeOfLaws),
        )
        .unwrap();
        research::credit_income(&rules, &mut game, actor, ResearchKind::Civic, civic_budget)
            .unwrap();
        let mut managed = Simulator::new(Arc::clone(&rules), game.clone()).unwrap();
        let mut standalone = Simulator::new(Arc::clone(&rules), game).unwrap();
        let mut session = managed.decision_session();
        let actions = |session: &DecisionSession<'_>, standalone: &Simulator| {
            let actual = session.player_view().unwrap().action_space().unwrap();
            let expected = standalone.player_view().unwrap().action_space().unwrap();
            assert_eq!(
                serde_json::to_vec(&actual).unwrap(),
                serde_json::to_vec(&expected).unwrap()
            );
            actual
        };
        let execute =
            |session: &mut DecisionSession<'_>, standalone: &mut Simulator, command: Command| {
                let actor = session.game().active_player;
                assert_eq!(actor, standalone.game.active_player);
                let description = format!("{command:?}");
                let expected = standalone.execute(actor, command.clone());
                let actual = session.execute(actor, command);
                assert_eq!(
                    serde_json::to_vec(&actual).unwrap(),
                    serde_json::to_vec(&expected).unwrap(),
                    "{description}"
                );
                assert_eq!(session.game().rng, standalone.game.rng);
                assert_publication_equivalent(session.game(), &standalone.game, &description);
                actual
            };
        let next_round = |session: &mut DecisionSession<'_>, standalone: &mut Simulator| {
            complete_replay_round(actor, free_cities, || {
                execute(session, standalone, Command::EndTurn).unwrap()
            });
        };
        let founding = actions(&session, &standalone)
            .representative_commands()
            .into_iter()
            .find(|command| matches!(command, Command::FoundCity { .. }))
            .unwrap();
        execute(&mut session, &mut standalone, founding).unwrap();
        let city = session.game().players.get(actor).unwrap().capital.unwrap();
        let production = |production| Command::SetProduction { city, production };
        let scout = production(crate::model::Production::Unit(UnitKind::Scout.into()));
        let monument = production(crate::model::Production::Building(BuildingKind::Monument));
        let project = production(crate::model::Production::Project(
            crate::model::ProjectKind::HarborShipping,
        ));
        let check = |actions: &ActionSpace, expected| {
            assert_eq!(
                [&scout, &monument, &project].map(|command| actions.contains(command)),
                expected
            );
        };
        check(&actions(&session, &standalone), [false; 3]);
        execute(
            &mut session,
            &mut standalone,
            production(crate::model::Production::Unit(UnitKind::Warrior.into())),
        )
        .unwrap();
        // Complete the civic requirement a turn before Pottery to check both gates.
        execute(
            &mut session,
            &mut standalone,
            Command::ChooseResearch {
                technology: TechnologyId::Mining,
            },
        )
        .unwrap();
        execute(
            &mut session,
            &mut standalone,
            Command::ChooseCivic {
                civic: CivicId::CodeOfLaws,
            },
        )
        .unwrap();
        next_round(&mut session, &mut standalone);
        let policies = actions(&session, &standalone)
            .representative_commands()
            .into_iter()
            .find(|command| matches!(command, Command::SetPolicies { .. }))
            .expect("Code of Laws completion offers a policy loadout");
        execute(&mut session, &mut standalone, policies).unwrap();
        check(&actions(&session, &standalone), [false; 3]);
        execute(
            &mut session,
            &mut standalone,
            Command::ChooseCivic {
                civic: CivicId::Craftsmanship,
            },
        )
        .unwrap();
        execute(
            &mut session,
            &mut standalone,
            Command::ChooseResearch {
                technology: TechnologyId::Pottery,
            },
        )
        .unwrap();
        next_round(&mut session, &mut standalone);
        check(&actions(&session, &standalone), [true; 3]);
        execute(
            &mut session,
            &mut standalone,
            Command::ChooseResearch {
                technology: TechnologyId::Writing,
            },
        )
        .unwrap();
        next_round(&mut session, &mut standalone);
        check(&actions(&session, &standalone), [false, true, true]);
        assert!(matches!(
            execute(&mut session, &mut standalone, scout.clone()),
            Err(Error::Invalid(reason)) if reason == "unit permanently obsolete"
        ));
        drop(session);

        let saved = managed.snapshot_json().unwrap();
        assert_eq!(saved, standalone.snapshot_json().unwrap());
        let mut restored = Simulator::from_snapshot_json(rules.clone(), &saved).unwrap();
        assert_eq!(saved, restored.snapshot_json().unwrap());
        let mut session = restored.decision_session();
        check(&actions(&session, &standalone), [false, true, true]);
        execute(&mut session, &mut standalone, project.clone()).unwrap();
        drop(session);
        assert_eq!(
            restored.snapshot_json().unwrap(),
            standalone.snapshot_json().unwrap()
        );
    }
}
#[derive(Serialize, Deserialize)]
struct Snapshot {
    format: String,
    version: u32,
    rules_digest: String,
    game: Game,
}
impl Simulator {
    /// Borrow the active player's disclosed knowledge and choices.
    pub fn player_view(&self) -> Result<crate::player_view::PlayerView<'_>, Error> {
        crate::player_view::PlayerView::new(&self.rules, &self.game)
    }

    pub fn new(rules: Arc<Ruleset>, mut game: Game) -> Result<Self, Error> {
        if game.schema_version != SNAPSHOT_VERSION {
            return Err(Error::Snapshot("unsupported game schema".into()));
        }
        for (_, player) in game.players.iter_mut() {
            player.faith.normalize_stock();
        }
        crate::district_pricing::initialize(&rules, &mut game);
        crate::bridges::normalize_legacy_embarkation(&rules, &mut game);
        crate::espionage::restore_legacy_detached_spies(&rules, &mut game);
        crate::validation::validate_game(&rules, &game).map_err(Error::Snapshot)?;
        {
            crate::canals::initialize_missing_city_access(&mut game);
        }
        crate::diplomacy::restore_legacy_stock_governor_establishment(&mut game);
        crate::religion::restore_legacy_stock_passive_pressure(&mut game);
        crate::city_economy::initialize_workforces(&rules, &mut game);
        crate::research::initialize_graphs(&rules, &mut game);
        crate::research::restore_legacy_queues(&rules, &mut game);
        crate::environment::initialize_river_flood_history(&mut game);
        crate::culture::initialize_tourists(&mut game);
        crate::culture::initialize_stock_archaeology(&rules, &mut game);
        crate::visibility::intelligence::bootstrap(&rules, &mut game);
        crate::systems::initialize_domination(&mut game);
        crate::systems::initialize_religious_victory(&mut game);
        crate::systems::initialize_stock_activation_victory(&mut game);
        game.rebuild_bookkeeping();
        Ok(Self { rules, game })
    }
    pub fn snapshot_json(&self) -> Result<String, Error> {
        #[derive(Serialize)]
        struct SnapshotRef<'a> {
            format: &'a str,
            version: u32,
            rules_digest: String,
            game: &'a Game,
        }
        serde_json::to_string(&SnapshotRef {
            format: "c6-sim",
            version: SNAPSHOT_VERSION,
            rules_digest: rules_digest(&self.rules)?,
            game: &self.game,
        })
        .map_err(|e| Error::Snapshot(e.to_string()))
    }
    pub fn from_snapshot_json(rules: Arc<Ruleset>, json: &str) -> Result<Self, Error> {
        let mut snapshot: Snapshot =
            serde_json::from_str(json).map_err(|e| Error::Snapshot(e.to_string()))?;
        if snapshot.format != "c6-sim" || snapshot.version != SNAPSHOT_VERSION {
            return Err(Error::Snapshot("snapshot format or rules mismatch".into()));
        }
        if snapshot.rules_digest != rules_digest(&rules)? {
            let Some(legacy) = legacy_stock_rules(&rules, &snapshot.rules_digest)? else {
                return Err(Error::Snapshot("snapshot format or rules mismatch".into()));
            };
            if matches!(legacy, LegacyStockRules::Fortification) {
                let board = &snapshot.game.board;
                for (_, unit) in snapshot.game.units.iter_mut() {
                    if let Some(improvement) =
                        board.get(unit.plot).and_then(|p| p.improvement.as_ref())
                    {
                        let grant =
                            crate::tactics::improvement_fortification_turns(&rules, improvement);
                        unit.fortified_turns = unit.fortified_turns.max(grant);
                    }
                }
            }
        }
        if matches!(
            snapshot.game.systems.district_pricing,
            crate::district_pricing::State::Uninitialized
        ) {
            return Err(Error::Snapshot(
                "uninitialized district pricing history".into(),
            ));
        }
        let mut simulator = Self::new(rules, snapshot.game)?;
        {
            crate::canals::restore_stock_naval_access(&simulator.rules, &mut simulator.game);
            crate::npc::restore_raid_completion_notices(&mut simulator.game);
        }
        Ok(simulator)
    }
    fn validate_actor(game: &Game, actor: PlayerId) -> Result<(), Error> {
        if game.phase == Phase::Finished || game.world.winner.is_some() {
            return Err(Error::GameOver);
        }
        if actor != game.active_player {
            return Err(Error::WrongPlayer);
        }
        Ok(())
    }
    pub fn validate(&self, actor: PlayerId, command: &Command) -> Result<(), Error> {
        Self::validate_actor(&self.game, actor)?;
        actions::validate(&self.rules, &self.game, actor, command).map_err(Error::Invalid)
    }
    /// Keep the game exclusively borrowed while publishing a sequence of decisions.
    /// Set `C6_VERIFY_PUBLICATION=1` to also run and compare full publication,
    /// or `C6_FULL_PUBLICATION=1` to use only the full publisher.
    pub fn decision_session(&mut self) -> DecisionSession<'_> {
        let force_full = std::env::var_os("C6_FULL_PUBLICATION").is_some_and(|value| value == "1");
        if force_full {
            self.game.bookkeeping.sight_sites = None;
        }
        let research = Compiled::new(&self.rules, &self.game);
        let boost_catalog = crate::research_boosts::IndexedTriggers::new(&self.rules);
        let resource_reveals =
            crate::rules::compiled_resources::ResourceRevealRequirements::new(&self.rules);
        DecisionSession {
            rules: &self.rules,
            compiled_rules: DecisionRules::new(&self.rules),
            game: &mut self.game,
            publication: events::PublicationState::managed(!force_full)
                .with_boost_catalog(boost_catalog)
                .with_resource_reveals(resource_reveals),
            verify: std::env::var_os("C6_VERIFY_PUBLICATION").is_some_and(|value| value == "1"),
            research,
            terms_budget: OnceLock::new(),
        }
    }

    pub fn execute(&mut self, actor: PlayerId, command: Command) -> Result<Report, Error> {
        Self::execute_with_publication(
            &self.rules,
            &mut self.game,
            actor,
            command,
            &mut events::PublicationState::standalone(),
            None,
        )
    }

    fn execute_with_publication(
        rules: &Ruleset,
        game: &mut Game,
        actor: PlayerId,
        command: Command,
        publication: &mut events::PublicationState,
        compiled: Option<(&Compiled, &ConstructionCatalog<'_, '_>)>,
    ) -> Result<Report, Error> {
        Self::validate_actor(game, actor)?;
        let opening_turn = game.turn;
        let mut changes = publication.command(rules, game, actor, &command);
        let action =
            actions::prepare(rules, game, actor, command, compiled).map_err(Error::Invalid)?;
        if matches!(
            &action,
            actions::PreparedAction::Attack {
                target: ResolvedAttackTarget::Physical(AttackTarget::Unit(_)),
                ..
            }
        ) {
            changes.mark_unit_attack(publication);
        }
        let (routed_unit, wanderer) = match &action {
            actions::PreparedAction::UnitOrder(plan) => (plan.routed_unit(), None),
            actions::PreparedAction::WanderNearCamp { unit, .. } => (Some(*unit), Some(*unit)),
            _ => (None, None),
        };
        let resume_routes = routes::resolves_gate(rules, game, actor, &action);
        let activation_rules =
            compiled.map(|(research, catalog)| (research, catalog.decision_rules()));
        let (mut events, movement) = match action {
            actions::PreparedAction::SwapUnits(plan) => {
                let mut events = Vec::new();
                routes::stock_swap::apply(rules, game, actor, plan, &mut events, publication);
                (events, None)
            }
            action => {
                publication.start(game, &changes);
                let actions::AppliedAction {
                    mut events,
                    movement,
                } = actions::apply(rules, game, actor, action, activation_rules);
                if let Some(unit) = routed_unit {
                    routes::advance(rules, game, unit, &mut events, publication);
                }
                if let Some(unit) = wanderer {
                    let members: Vec<_> =
                        crate::tactics::movement_participants(game, unit).collect();
                    for member in members {
                        if let Some(state) = game.units.get_mut(member) {
                            // Finish the tactical activation while keeping any pending Move To.
                            state.movement = crate::MovementPoints::ZERO;
                        }
                    }
                }
                publication.publish(rules, game, &mut events, None, changes);
                (events, movement)
            }
        };
        let mut resume_routes =
            resume_routes || (opening_turn, actor) != (game.turn, game.active_player);
        loop {
            if resume_routes {
                routes::advance_activation(rules, game, &mut events, publication);
            }
            let active = game.active_player;
            if game.phase != Phase::Decisions || game.players.get(active).unwrap().alive {
                break;
            }
            // Finish the outgoing command before settling the incoming player's upkeep.
            let changes = events::PublicationChanges::full();
            publication.start(game, &changes);
            turn::advance_after_activation(rules, game, active, &mut events, activation_rules);
            publication.publish(rules, game, &mut events, None, changes);
            resume_routes = true;
        }
        Ok(Report {
            movement: movement.map(|attempt| attempt.finish(rules, game)),
            events,
            next_player: (game.phase != Phase::Finished).then_some(game.active_player),
            round: game.turn,
        })
    }
}

struct RulesDigest(u64);

impl RulesDigest {
    fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x100000001b3);
        }
    }
}

impl std::io::Write for RulesDigest {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn rules_digest(rules: &Ruleset) -> Result<String, Error> {
    let mut digest = RulesDigest(0xcbf29ce484222325);
    // Bind snapshots to the mechanics revision as well as installed definitions.
    digest.update(b"c6-sim/rules/mechanics/v350\0");
    serde_json::to_writer(&mut digest, rules).map_err(|e| Error::Snapshot(e.to_string()))?;
    Ok(format!("fnv1a64:{:016x}", digest.0))
}

enum LegacyStockRules {
    OilRevelation,
    Fortification,
}

fn legacy_stock_rules(rules: &Ruleset, digest: &str) -> Result<Option<LegacyStockRules>, Error> {
    if legacy_fortification_digest_matches(rules, digest)? {
        return Ok(Some(LegacyStockRules::Fortification));
    }
    if !rules
        .resources
        .get(ResourceKind::Oil)
        .is_some_and(|oil| oil.reveal_technology == Some(TechnologyId::Refining))
    {
        return Ok(None);
    }
    let mut legacy = rules.clone();
    legacy
        .resources
        .get_mut(ResourceKind::Oil)
        .unwrap()
        .reveal_technology = Some(TechnologyId::Combustion);
    if rules_digest(&legacy)? == digest {
        return Ok(Some(LegacyStockRules::OilRevelation));
    }
    Ok(legacy_fortification_digest_matches(&legacy, digest)?
        .then_some(LegacyStockRules::Fortification))
}

fn legacy_fortification_digest_matches(rules: &Ruleset, digest: &str) -> Result<bool, Error> {
    use crate::ordinary_content::WonderEffect::GrantFortification;

    // The preceding stock catalog had the same definitions without these grants.
    let mut legacy = rules.clone();
    for wonder in [WonderKind::Alhambra, WonderKind::MontStMichel] {
        let Some(definition) = legacy.wonders.get_mut(wonder) else {
            return Ok(false);
        };
        if !matches!(definition.effects.pop(), Some(GrantFortification(2))) {
            return Ok(false);
        }
    }
    Ok(rules_digest(&legacy)? == digest)
}

/// Transfer ownership while keeping authoritative membership and plot references coherent.
/// Callers choose the recipient externally or through an explicit NPC system.
pub fn transfer_city(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    new_owner: PlayerId,
) -> Result<(), String> {
    crate::lifecycle::transfer_city(rules, game, city, new_owner)
}

/// Resolve completion of the selected order once it has enough work.
pub fn complete_city_production(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    trace: &mut Vec<String>,
) -> bool {
    let result = resolve_city_production(rules, game, city, false, trace);
    if result == ProductionResolution::NotReady {
        // Direct production credits can finish outer-defense recovery in place.
        crate::production::advance_queue(rules, game, city);
    }
    result == ProductionResolution::Completed
}

#[derive(PartialEq, Eq)]
enum ProductionResolution {
    NotReady,
    Unavailable,
    DeploymentBlocked,
    Completed,
}

fn resolve_city_production(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    defer_citizens: bool,
    trace: &mut Vec<String>,
) -> ProductionResolution {
    let Some(c) = game.cities.get(city) else {
        return ProductionResolution::NotReady;
    };
    let Some(item) = c.production.clone() else {
        return ProductionResolution::NotReady;
    };
    if !game.players.contains(c.owner) {
        return ProductionResolution::Unavailable;
    }
    if crate::fortifications::recovery(rules, &item) {
        return ProductionResolution::NotReady;
    }
    let Some(cost) = crate::query::production_cost_in_city(rules, game, city, &item) else {
        return ProductionResolution::NotReady;
    };
    if crate::production::progress(game, city) < cost {
        return ProductionResolution::NotReady;
    }
    let placement = if let Production::Unit(key) = &item {
        if let Err(reason) = crate::founding::check_settler_recruitment(
            rules,
            game,
            c.owner,
            rules.units.get(key.kind),
        ) {
            trace.push(format!("City {} production blocked: {reason}", city.0));
            return ProductionResolution::Unavailable;
        }
        // Direct completion can encounter a ready order after a museum changes.
        // Check that the simulator can record a home before spending its investment.
        if key.kind == UnitKind::Archaeologist
            && let Err(reason) = crate::culture::archaeologist_home_capacity(game, city)
        {
            trace.push(format!("City {} production blocked: {reason}", city.0));
            return ProductionResolution::Unavailable;
        }
        // Training checks run when work arrives. A ready front still tries to deploy.
        let aircraft = rules
            .units
            .get(key.kind)
            .is_some_and(|unit| unit.domain == crate::rules::Domain::Air);
        if aircraft {
            Some(actions::CompletionPlacement::Unit {
                deployment: actions::UnitCompletionDeployment::StockAircraft(
                    crate::air::stock_training_site(rules, game, city, key.kind),
                ),
                defer_citizens,
            })
        } else {
            let deployment =
                crate::query::construction::truth_unit_recruitment(rules, game, city, key.kind);
            let stock_surface =
                crate::query::construction::uses_stock_surface_recruitment(rules, key.kind);
            if deployment.is_none() && !stock_surface && !aircraft {
                return ProductionResolution::DeploymentBlocked;
            }
            (deployment.is_some() || stock_surface).then_some(actions::CompletionPlacement::Unit {
                deployment: actions::UnitCompletionDeployment::Recruitment(deployment),
                defer_citizens,
            })
        }
    } else {
        if crate::query::can_continue_production(rules, game, city, &item).is_err() {
            return ProductionResolution::Unavailable;
        }
        Some(actions::CompletionPlacement::Default)
    };
    let defer_overflow = matches!(item, Production::Wonder { .. });
    let overflow = crate::production::take_completed_order(rules, game, city, &item, cost)
        .expect("ready production investment");
    if !defer_overflow {
        crate::production::bank_overflow(game, city, overflow);
    }
    if let Some(placement) = placement {
        let janissary = matches!(
            &item,
            Production::Unit(order) if crate::production::is_stock_janissary(rules, order.kind)
        );
        actions::complete_production(
            rules,
            game,
            city,
            item,
            ProductionSource::Production,
            placement,
            trace,
        );
        if janissary {
            crate::production::charge_janissary_population(rules, game, city);
        }
    } else {
        trace.push(format!(
            "City {} completed aircraft production without a legal deployment slot",
            city.0
        ));
    }
    if defer_overflow {
        crate::production::bank_overflow(game, city, overflow);
    }
    crate::production::advance_queue(rules, game, city);
    ProductionResolution::Completed
}

/// Complete one research cycle, preserving first discovery and repeat history.
/// Ordinary grants are idempotent. Each explicit repeatable grant advances a cycle.
pub fn grant_research(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &ResearchKey,
    civic: bool,
) -> Result<bool, String> {
    grant_research_with_planning(rules, game, actor, key, civic, None)
}

pub(crate) fn grant_research_with_planning(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &ResearchKey,
    civic: bool,
    compiled: Option<&Compiled>,
) -> Result<bool, String> {
    let kind = crate::research::ResearchKind::from_civic(civic);
    if key.kind() != kind {
        return Err("research belongs to the other tree".into());
    }
    kind.definitions(rules).get(key).ok_or("unknown research")?;
    let repeatable = key == kind.repeatable_key();
    let changed = kind.insert_game_completion(game, actor, key).ok_or("unknown player")?;
    let p = game.players.get_mut(actor).unwrap();
    let track = kind.track_mut(p);
    if !changed {
        if !repeatable {
            return Ok(false);
        }
        track.additional_completions = track
            .additional_completions
            .checked_add(1)
            .ok_or("too many repeat research completions")?;
    }
    track.clear_completed(key);
    if civic && p.kind == PlayerKind::Major {
        p.free_configuration = true;
    }
    if changed {
        apply_research_completion_reward(rules, p, kind, key);
    }
    if repeatable && civic {
        p.grant_governor_titles(rules, 1);
        crate::congress::add_favor(game, actor, 50);
    }
    if changed && let ResearchKey::Civic(id) = key {
        crate::culture::on_stock_archaeology_civic_completed(rules, game, actor, *id);
    }
    crate::research::share_completion_boost(rules, game, actor, key, kind, compiled);
    emit_game_event(
        game,
        GameEvent::ResearchCompleted {
            actor,
            key: *key,
            civic,
        },
    );
    crate::research::advance_destination(rules, game, actor, kind, compiled);
    {
        crate::district_pricing::refresh(rules, game, actor);
    }
    Ok(true)
}

pub(crate) fn apply_research_completion_reward(
    rules: &Ruleset,
    player: &mut Player,
    kind: crate::research::ResearchKind,
    key: &ResearchKey,
) {
    if let Some(reward) = rules.research_completion_rewards.get(kind, key) {
        player.unassigned_envoys = player.unassigned_envoys.saturating_add(reward.envoys);
        player.grant_governor_titles(rules, reward.governor_titles);
        player.diplomatic_victory_points = player
            .diplomatic_victory_points
            .saturating_add(reward.diplomatic_victory_points);
    }
}

/// Internal constructor; callers preflight owner, rule identity and deployment.
pub(crate) fn create_unit(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: UnitKind,
    plot: PlotId,
) -> UnitId {
    actions::spawn_unit(rules, game, actor, key, plot)
}

/// Change a unit's owner while preserving identity and clearing incompatible orders.
pub fn transfer_unit(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
    new_owner: PlayerId,
) -> Result<(), String> {
    crate::lifecycle::transfer_unit(
        rules,
        game,
        unit,
        new_owner,
        crate::lifecycle::UnitTransfer::Exhaust,
    )
}

fn completed_building_site<'a>(
    rules: &Ruleset,
    game: &'a Game,
    city: &City,
    key: BuildingKind,
) -> Option<(DistrictId, &'a District)> {
    let required = &rules.buildings.get(key)?.district;
    let hydroelectric = key == BuildingKind::HydroelectricDam;
    let mut districts = city
        .districts
        .iter()
        .filter_map(|&id| game.districts.get(id).map(|district| (id, district)))
        .filter(|(_, district)| {
            crate::production::district_completed(district)
                && (!hydroelectric || !district.pillaged)
                && is_district(rules, district.kind, *required)
        });
    if hydroelectric {
        districts.min_by_key(|&(id, _)| id)
    } else {
        districts.next()
    }
}

fn installed_and_pending_buildings<'a>(
    district: &'a District,
    pending: &'a [(PlotId, BuildingKind)],
) -> impl Iterator<Item = BuildingKind> + 'a {
    district.buildings.installed().chain(
        pending
            .iter()
            .filter_map(|(plot, key)| (*plot == district.plot).then_some(*key)),
    )
}

/// Prepare a free building, accounting for earlier grants in the same ability.
pub(crate) fn prepare_building_grant(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    key: BuildingKind,
    pending: &[(PlotId, BuildingKind)],
) -> Result<Option<PlotId>, String> {
    use crate::civilization::infrastructure;

    let c = game.cities.get(city).ok_or("unknown city")?;
    let definition = rules.buildings.get(key).ok_or("unknown building")?;
    if key == BuildingKind::HydroelectricDam
        && c.districts
            .iter()
            .filter_map(|&id| game.districts.get(id))
            .any(|district| {
                installed_and_pending_buildings(district, pending)
                    .any(|actual| infrastructure::same_building_family(rules, actual, key))
            })
    {
        return Ok(None);
    }
    let (_, district) =
        completed_building_site(rules, game, c, key).ok_or("grant requires matching district")?;
    infrastructure::check_building_grant(
        rules,
        key,
        definition,
        installed_and_pending_buildings(district, pending),
    )
    .map(|install| install.then_some(district.plot))
}

/// Apply a free building through the authoritative construction callback.
/// The granting ability validates its own prerequisites; existing buildings are explicit no-ops.
pub fn grant_building(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    key: BuildingKind,
) -> Result<bool, String> {
    if prepare_building_grant(rules, game, city, key, &[])?.is_none() {
        return Ok(false);
    }
    let mut trace = Vec::new();
    let item = Production::Building(key);
    actions::complete_production(
        rules,
        game,
        city,
        item,
        ProductionSource::Grant,
        actions::CompletionPlacement::Default,
        &mut trace,
    );
    Ok(true)
}

/// Internal free-unit constructor with its actual source city, even on adjacent deployment.
pub(crate) fn create_unit_in_city(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: UnitKind,
    plot: PlotId,
    city: CityId,
) -> UnitId {
    create_unit_in_city_with_origin(
        rules,
        game,
        actor,
        key,
        plot,
        city,
        UnitAcquisitionSource::Grant,
    )
}

pub(crate) fn create_unit_in_city_with_origin(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: UnitKind,
    plot: PlotId,
    city: CityId,
    source: UnitAcquisitionSource,
) -> UnitId {
    crate::formation_production::pricing::record_city_unit(rules, game, actor, key);
    actions::spawn_unit_with_origin(rules, game, actor, key, plot, Some(city), source)
}

/// A district completion grant acquires permanent movement instruction, without
/// production/purchase experience training or spending unit production resources.
pub(crate) fn create_district_granted_unit_in_city(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: UnitKind,
    plot: PlotId,
    city: CityId,
) -> UnitId {
    create_unit_in_city_with_origin(
        rules,
        game,
        actor,
        key,
        plot,
        city,
        UnitAcquisitionSource::DistrictGrant,
    )
}
