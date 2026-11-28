mod actions;
pub(crate) mod capture;
mod combat_context;
pub(crate) mod defeat;
mod harvest;
pub(crate) mod workers;
pub(crate) use crate::lifecycle::remove_unit;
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
pub const SNAPSHOT_VERSION: u32 = 60;
mod commands;
mod routes;
pub(crate) use routes::stock_swap::allows_observed as allows_observed_swap;
mod turn;
use crate::{
    ids::*,
    model::{City, District, Feature, Game, Phase, Player, PlayerKind, Unit},
    modifier::UnitAcquisitionSource,
    research::planning::Compiled,
    rules::{DecisionRules, Ruleset, compiled_construction::ConstructionCatalog},
};
pub use commands::*;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

type ActivationRules<'a, 'r> = (
    &'a Compiled,
    &'a crate::rules::compiled_improvements::CompiledImprovements<'r>,
);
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
    publication: events::PublicationState<'a>,
    verify: bool,
    research: Compiled,
    terms_budget: OnceLock<crate::action_space::TermsBudget>,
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
        let mut oracle = Simulator {
            rules: Arc::clone(self.rules),
            game: self.game.clone(),
        };
        Compiled::unbind_membership(&mut oracle.game);
        oracle.game.unbind_building_types();
        oracle.game.unbind_district_types();
        oracle.game.unbind_wonder_types();
        oracle.game.unbind_improvement_types();
        crate::research_boosts::untrack(&mut oracle.game);
        let command_description = format!("{command:?}");
        let expected = oracle.execute(actor, command.clone());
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
            self.game.rng, oracle.game.rng,
            "scoped publication changed RNG"
        );
        assert_publication_equivalent(self.game, &oracle.game, &command_description);
        actual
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
    // Report the affected top-level field without including a complete map or game.
    for field in actual.keys().chain(expected.keys()) {
        assert!(
            actual.get(field) == expected.get(field),
            "scoped publication changed game field {field} during {context}",
        );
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
    fn managed_unit_identities_survive_snapshot_and_publish_founding() {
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
            .find(|(_, unit)| unit.kind.as_str() == "settler")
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
            let report = managed.execute(actor, command.clone()).unwrap();
            let expected = oracle.execute(actor, command).unwrap();
            assert_eq!(report.events, expected.events);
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
        let technology_budget = ["pottery", "writing"]
            .iter()
            .map(|key| research::full_cost(&rules, &game, technology, key).unwrap())
            .sum();
        research::credit_income(&rules, &mut game, actor, technology, technology_budget).unwrap();
        let civic_budget = research::full_cost(&rules, &game, civic, "code_of_laws").unwrap();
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
                technology: "pottery".into(),
            },
        );
        compare(
            &mut managed,
            &mut standalone,
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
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
            for (kind, key) in [(technology, "writing"), (civic, "foreign_trade")] {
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
                .insert("aaa_custom".into(), custom.clone());
            rules.civics.insert("aaa_custom".into(), custom);
        }
        let saved = managed.snapshot_json().unwrap();
        assert_eq!(saved, standalone.snapshot_json().unwrap());
        let mut restored =
            Simulator::from_snapshot_json(Arc::clone(&managed.rules), &saved).unwrap();
        assert_eq!(saved, restored.snapshot_json().unwrap());
        let command = Command::ChooseResearchDestination {
            kind: technology,
            destination: "writing".into(),
        };
        compare(&mut managed, &mut restored, command);
        compare(
            &mut managed,
            &mut restored,
            Command::ChooseCivic {
                civic: "foreign_trade".into(),
            },
        );
        next_round(&mut managed, &mut restored);
        let player = managed.game.players.get(actor).unwrap();
        assert!(player.technologies.contains("writing"));
        assert!(player.boosted_techs.contains("writing"));
        assert!(player.boosted_civics.contains("foreign_trade"));
        assert_eq!(
            managed.snapshot_json().unwrap(),
            restored.snapshot_json().unwrap()
        );
    }

    #[test]
    fn managed_construction_rechecks_research_completions_and_obsolescence() {
        let mut rules = stock_ruleset();
        let requirements = crate::rules::Requirements {
            technology: Some("pottery".into()),
            civic: Some("code_of_laws".into()),
            ..Default::default()
        };
        let scout = rules.units.get_mut("scout").unwrap();
        scout.requirements = requirements.clone();
        scout.obsolete_technology = Some("writing".into());
        rules.buildings.get_mut("monument").unwrap().requirements = requirements.clone();
        rules.projects.insert(
            "catalog_project".into(),
            crate::rules::ProjectDef {
                cost: 6_000,
                requirements,
                ..Default::default()
            },
        );
        let rules = Arc::new(rules);
        let (mut game, free_cities) = stock_research_replay_game(&rules);
        let actor = game.active_player;
        let technology_budget = ["mining", "pottery", "writing"]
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
        let civic_budget =
            research::full_cost(&rules, &game, ResearchKind::Civic, "code_of_laws").unwrap();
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
        let scout = production(crate::model::Production::Unit("scout".into()));
        let monument = production(crate::model::Production::Building("monument".into()));
        let project = production(crate::model::Production::Project("catalog_project".into()));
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
            production(crate::model::Production::Unit("warrior".into())),
        )
        .unwrap();
        // Complete the civic requirement a turn before Pottery to check both gates.
        execute(
            &mut session,
            &mut standalone,
            Command::ChooseResearch {
                technology: "mining".into(),
            },
        )
        .unwrap();
        execute(
            &mut session,
            &mut standalone,
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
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
                civic: "craftsmanship".into(),
            },
        )
        .unwrap();
        execute(
            &mut session,
            &mut standalone,
            Command::ChooseResearch {
                technology: "pottery".into(),
            },
        )
        .unwrap();
        next_round(&mut session, &mut standalone);
        check(&actions(&session, &standalone), [true; 3]);
        execute(
            &mut session,
            &mut standalone,
            Command::ChooseResearch {
                technology: "writing".into(),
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
    ruleset: String,
    rules_digest: String,
    game: Game,
}
impl Simulator {
    /// Borrow the active player's disclosed knowledge and choices.
    pub fn player_view(&self) -> Result<crate::player_view::PlayerView<'_>, Error> {
        crate::player_view::PlayerView::new(&self.rules, &self.game)
    }

    pub fn new(rules: Arc<Ruleset>, mut game: Game) -> Result<Self, Error> {
        if game.schema_version != SNAPSHOT_VERSION || game.ruleset_id != rules.id {
            return Err(Error::Snapshot(
                "schema or ruleset identity mismatch".into(),
            ));
        }
        if rules.id == crate::content::STOCK_RULESET_ID {
            for (_, player) in game.players.iter_mut() {
                player.gold.use_stock_precision();
                player.faith.normalize_stock();
            }
        }
        game.bind_civilization_and_leader_types(&rules);
        crate::district_pricing::initialize(&rules, &mut game);
        crate::bridges::normalize_legacy_embarkation(&rules, &mut game);
        crate::espionage::restore_legacy_detached_spies(&rules, &mut game);
        crate::validation::validate_game(&rules, &game).map_err(Error::Snapshot)?;
        if rules.id == crate::content::STOCK_RULESET_ID {
            crate::canals::initialize_missing_city_access(&mut game);
        }
        crate::diplomacy::restore_legacy_stock_governor_establishment(&mut game);
        crate::religion::restore_legacy_stock_passive_pressure(&mut game);
        crate::city_economy::initialize_workforces(&rules, &mut game);
        crate::research::initialize_graphs(&rules, &mut game);
        crate::research::restore_legacy_queues(&rules, &mut game);
        game.bind_district_types(&rules);
        game.bind_wonder_types(&rules);
        game.bind_unit_types(&rules);
        game.bind_resource_types(&rules);
        game.bind_improvement_types(&rules);
        game.bind_building_types(&rules);
        game.bind_policy_types(&rules);
        game.bind_government_types(&rules);
        game.bind_project_types(&rules);
        crate::environment::initialize_river_flood_history(&mut game);
        crate::culture::initialize_tourists(&mut game);
        crate::culture::settle_authored_dominance(&mut game);
        crate::culture::initialize_stock_archaeology(&rules, &mut game);
        crate::visibility::intelligence::bootstrap(&rules, &mut game);
        crate::systems::initialize_domination(&mut game);
        crate::systems::initialize_religious_victory(&mut game);
        crate::systems::initialize_stock_activation_victory(&mut game);
        Ok(Self { rules, game })
    }
    pub fn snapshot_json(&self) -> Result<String, Error> {
        #[derive(Serialize)]
        struct SnapshotRef<'a> {
            format: &'a str,
            version: u32,
            ruleset: &'a str,
            rules_digest: String,
            game: &'a Game,
        }
        serde_json::to_string(&SnapshotRef {
            format: "c6-sim",
            version: SNAPSHOT_VERSION,
            ruleset: &self.rules.id,
            rules_digest: rules_digest(&self.rules)?,
            game: &self.game,
        })
        .map_err(|e| Error::Snapshot(e.to_string()))
    }
    pub fn from_snapshot_json(rules: Arc<Ruleset>, json: &str) -> Result<Self, Error> {
        let mut snapshot: Snapshot =
            serde_json::from_str(json).map_err(|e| Error::Snapshot(e.to_string()))?;
        if snapshot.format != "c6-sim"
            || snapshot.version != SNAPSHOT_VERSION
            || snapshot.ruleset != rules.id
        {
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
        if simulator.rules.id == crate::content::STOCK_RULESET_ID {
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
        let research = Compiled::new(&self.rules, &self.game);
        research.bind_membership(&mut self.game);
        self.game.bind_civilization_and_leader_types(&self.rules);
        self.game.bind_district_types(&self.rules);
        self.game.ensure_wonder_types(&self.rules);
        let unit_names = self.game.bind_unit_types(&self.rules);
        let resource_names = self.game.ensure_resource_types(&self.rules);
        self.game.ensure_improvement_types(&self.rules);
        let building_names = self.game.bind_building_types(&self.rules);
        self.game.bind_policy_types(&self.rules);
        self.game.bind_government_types(&self.rules);
        let project_names = self.game.ensure_project_types(&self.rules);
        let boost_catalog =
            crate::research_boosts::IndexedTriggers::new(&self.rules, research.domains());
        let resource_reveals = crate::rules::compiled_resources::ResourceRevealRequirements::new(
            &self.rules,
            Arc::clone(&resource_names),
            research.domains().technologies,
        );
        DecisionSession {
            rules: &self.rules,
            compiled_rules: DecisionRules::new(
                &self.rules,
                unit_names,
                research.domains(),
                resource_names,
                building_names,
                project_names,
                &self.game.systems,
            ),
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
            &mut events::PublicationState::default(),
            None,
        )
    }

    fn execute_with_publication(
        rules: &Ruleset,
        game: &mut Game,
        actor: PlayerId,
        command: Command,
        publication: &mut events::PublicationState<'_>,
        compiled: Option<(&Compiled, &ConstructionCatalog<'_, '_>)>,
    ) -> Result<Report, Error> {
        Self::validate_actor(game, actor)?;
        let opening_turn = game.turn;
        let changes = publication.command(rules, game, actor, &command);
        let action =
            actions::prepare(rules, game, actor, command, compiled).map_err(Error::Invalid)?;
        let (routed_unit, wanderer) = match &action {
            actions::PreparedAction::UnitOrder(plan) => (plan.routed_unit(), None),
            actions::PreparedAction::WanderNearCamp { unit, .. } => (Some(*unit), Some(*unit)),
            _ => (None, None),
        };
        let resume_routes = routes::resolves_gate(rules, game, actor, &action);
        let activation_rules =
            compiled.map(|(research, catalog)| (research, catalog.improvements()));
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
            if rules.id != crate::content::STOCK_RULESET_ID
                || game.phase != Phase::Decisions
                || game.players.get(active).unwrap().alive
            {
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

fn rules_digest(rules: &Ruleset) -> Result<String, Error> {
    let bytes = serde_json::to_vec(rules).map_err(|e| Error::Snapshot(e.to_string()))?;
    let mut hash = 0xcbf29ce484222325u64;
    // Bind snapshots to the mechanics revision as well as installed definitions.
    for b in b"c6-sim/rules/mechanics/v350\0"
        .iter()
        .copied()
        .chain(bytes)
    {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    Ok(format!("fnv1a64:{hash:016x}"))
}

enum LegacyStockRules {
    OilRevelation,
    Fortification,
}

fn legacy_stock_rules(rules: &Ruleset, digest: &str) -> Result<Option<LegacyStockRules>, Error> {
    if rules.id != crate::content::STOCK_RULESET_ID {
        return Ok(None);
    }
    if legacy_fortification_digest_matches(rules, digest)? {
        return Ok(Some(LegacyStockRules::Fortification));
    }
    if !rules
        .resources
        .get("oil")
        .is_some_and(|oil| oil.reveal_technology.as_deref() == Some("refining"))
    {
        return Ok(None);
    }
    let mut legacy = rules.clone();
    legacy.resources.get_mut("oil").unwrap().reveal_technology = Some("combustion".into());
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
    for wonder in ["alhambra", "mont_st_michel"] {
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
        // Direct completion can encounter a ready order after a museum changes.
        // Check that the simulator can record a home before spending its investment.
        if key.as_str() == "archaeologist"
            && let Err(reason) = crate::culture::archaeologist_home_capacity(game, city)
        {
            trace.push(format!("City {} production blocked: {reason}", city.0));
            return ProductionResolution::Unavailable;
        }
        // Training checks run when work arrives. A ready front still tries to deploy.
        let aircraft = rules
            .units
            .get(key.as_str())
            .is_some_and(|unit| unit.domain == crate::rules::Domain::Air);
        if rules.id == crate::content::STOCK_RULESET_ID && aircraft {
            Some(actions::CompletionPlacement::Unit {
                deployment: actions::UnitCompletionDeployment::StockAircraft(
                    crate::air::stock_training_site(rules, game, city, key.as_str()),
                ),
                defer_citizens,
            })
        } else {
            let deployment =
                crate::query::construction::truth_unit_recruitment(rules, game, city, key.as_str());
            let stock_surface =
                crate::query::construction::uses_stock_surface_recruitment(rules, key.as_str());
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
    let defer_overflow =
        rules.id == crate::content::STOCK_RULESET_ID && matches!(item, Production::Wonder { .. });
    let overflow = crate::production::take_completed_order(rules, game, city, &item, cost)
        .expect("ready production investment");
    if !defer_overflow {
        crate::production::bank_overflow(game, city, overflow);
    }
    if let Some(placement) = placement {
        let janissary = matches!(
            &item,
            Production::Unit(order) if crate::production::is_stock_janissary(rules, order.as_str())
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
    key: &str,
    civic: bool,
) -> Result<bool, String> {
    grant_research_with_planning(rules, game, actor, key, civic, None)
}

pub(crate) fn grant_research_with_planning(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    civic: bool,
    compiled: Option<&Compiled>,
) -> Result<bool, String> {
    let kind = crate::research::ResearchKind::from_civic(civic);
    kind.definitions(rules).get(key).ok_or("unknown research")?;
    let p = game.players.get_mut(actor).ok_or("unknown player")?;
    let repeatable = key == kind.repeatable_key();
    let changed = kind.insert_completion(p, key);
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
        if changed {
            crate::government::open_new_governments(
                rules,
                p,
                key,
                game.systems.government_names.as_ref(),
            );
        }
    }
    if changed {
        apply_research_completion_reward(rules, p, kind, key);
    }
    if repeatable && civic {
        p.grant_governor_titles(rules, 1);
        crate::congress::add_favor(game, actor, 50);
    }
    if changed && civic && game.ruleset_id == crate::content::STOCK_RULESET_ID {
        crate::culture::on_stock_archaeology_civic_completed(rules, game, actor, key);
    }
    crate::research::share_completion_boost(rules, game, actor, key, kind, compiled);
    emit_game_event(
        game,
        GameEvent::ResearchCompleted {
            actor,
            key: key.into(),
            civic,
        },
    );
    crate::research::advance_destination(rules, game, actor, kind, compiled);
    if crate::district_pricing::uses_stock_prices(rules) {
        crate::district_pricing::refresh(rules, game, actor);
    }
    Ok(true)
}

pub(crate) fn apply_research_completion_reward(
    rules: &Ruleset,
    player: &mut Player,
    kind: crate::research::ResearchKind,
    key: &str,
) {
    if (player.kind == PlayerKind::Major || rules.id == crate::content::STOCK_RULESET_ID)
        && let Some(reward) = rules.research_completion_rewards.get(kind, key)
    {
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
    key: &str,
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
    key: &str,
) -> Option<(DistrictId, &'a District)> {
    use crate::civilization::{ContentKind, is_kind};

    let required = &rules.buildings.get(key)?.district;
    let hydroelectric = key == "hydroelectric_dam";
    let mut districts = city
        .districts
        .iter()
        .filter_map(|&id| game.districts.get(id).map(|district| (id, district)))
        .filter(|(_, district)| {
            crate::production::district_completed(district)
                && (!hydroelectric || !district.pillaged)
                && is_kind(rules, ContentKind::District, &district.kind, required)
        });
    if hydroelectric {
        districts.min_by_key(|&(id, _)| id)
    } else {
        districts.next()
    }
}

fn installed_and_pending_buildings<'a>(
    district: &'a District,
    pending: &'a [(PlotId, &'a str)],
) -> impl Iterator<Item = &'a str> {
    district.buildings.installed().map(String::as_str).chain(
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
    key: &str,
    pending: &[(PlotId, &str)],
) -> Result<Option<PlotId>, String> {
    use crate::civilization::{ContentKind, infrastructure};

    let c = game.cities.get(city).ok_or("unknown city")?;
    let definition = rules.buildings.get(key).ok_or("unknown building")?;
    if key == "hydroelectric_dam"
        && c.districts
            .iter()
            .filter_map(|&id| game.districts.get(id))
            .any(|district| {
                installed_and_pending_buildings(district, pending).any(|actual| {
                    infrastructure::same_family(rules, ContentKind::Building, actual, key)
                })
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
    key: &str,
) -> Result<bool, String> {
    if prepare_building_grant(rules, game, city, key, &[])?.is_none() {
        return Ok(false);
    }
    let mut trace = Vec::new();
    let item = Production::Building(game.building_kind_for_key(key));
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
    key: &str,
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
    key: &str,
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
    key: &str,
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
