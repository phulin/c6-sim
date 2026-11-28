//! Stock and legacy Governor establishment through normal command and activation paths.
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command, Simulator,
    content::stock_ruleset,
    diplomacy::{self as d, Command as Diplomatic, GovernorKind, Promotion},
    ids::*,
    model::*,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;
const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
fn fixture() -> (Simulator, [CityId; 3]) {
    fixture_at_speed(GameSpeed::Standard)
}

fn fixture_at_speed(game_speed: GameSpeed) -> (Simulator, [CityId; 3]) {
    let mut rules = stock_ruleset();
    rules.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            game_speed,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() {
        player.gold.set_cents(1_000_000);
        player.governor_titles = 20;
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
        player.met.extend([A, B]);
    }
    let cities = [(A, PlotId(0)), (A, PlotId(10)), (B, PlotId(50))].map(|(owner, plot)| {
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            population: 5,
            hp: 200,
            loyalty: 100,
            amenities_bonus: 20,
            territory: [plot].into(),
            ..Default::default()
        });
        let center = game.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(center);
        let tile = game.board.get_mut(plot).unwrap();
        tile.city = Some(city);
        tile.owner = Some(owner);
        tile.district = Some(center);
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.resource = None;
        let player = game.players.get_mut(owner).unwrap();
        player.cities.push(city);
        player.capital.get_or_insert(city);
        city
    });
    (Simulator::new(Arc::new(rules), game).unwrap(), cities)
}
fn act(s: &mut Simulator, command: Diplomatic) {
    s.execute(A, Command::System(SystemCommand::Diplomacy(command)))
        .unwrap();
}
fn assign(s: &mut Simulator, kind: GovernorKind, city: Option<CityId>) {
    act(s, Diplomatic::AssignGovernor { kind, city });
}
fn appoint(s: &mut Simulator, kind: GovernorKind, city: CityId) {
    act(s, Diplomatic::AppointGovernor { kind, city });
}
fn governor(s: &Simulator, kind: GovernorKind) -> &Governor {
    s.game
        .players
        .get(A)
        .unwrap()
        .governors
        .iter()
        .find(|g| g.kind == kind)
        .unwrap()
}
fn tenure(s: &Simulator, kind: GovernorKind, city: CityId) -> Option<u32> {
    governor(s, kind)
        .stock_establishment
        .as_ref()
        .unwrap()
        .tenure
        .get(&city)
        .copied()
}
fn rounds(s: &mut Simulator, rounds: u32) {
    let until = s.game.turn + rounds;
    while s.game.turn < until || s.game.active_player != A {
        end_active_turn(s);
    }
}
fn end_active_turn(s: &mut Simulator) {
    let actor = s.game.active_player;
    configuration_fixture::repair(s, actor);
    let cities = s.game.players.get(actor).unwrap().cities.clone();
    for city in cities {
        if s.game.cities.get(city).unwrap().production.is_none() {
            s.execute(
                actor,
                Command::SetProduction {
                    city,
                    production: Production::Unit("scout".into()),
                },
            )
            .unwrap();
        }
    }
    s.execute(actor, Command::EndTurn).unwrap();
}
#[test]
fn thresholds_returns_effects_and_promotions_use_real_rounds() {
    for kind in GovernorKind::ALL {
        let (mut s, [home, other, _]) = fixture();
        if kind == GovernorKind::Ibrahim {
            let p = s.game.players.get_mut(A).unwrap();
            p.civilization = "ottoman".into();
            p.leader = "suleiman".into();
        }
        appoint(&mut s, kind, home);
        let threshold = kind.establishment();
        assert_eq!(d::loyalty_breakdown(&s.rules, &s.game, home).governor, 8);
        rounds(&mut s, threshold - 1);
        assert!(d::established_governor(&s.game, home).is_none());
        rounds(&mut s, 1);
        assert!(d::established_governor(&s.game, home).is_some());
        let established_turn = s.game.turn;
        rounds(&mut s, 1);
        assert_eq!(tenure(&s, kind, home), Some(threshold));
        assert_eq!(governor(&s, kind).established_turn, established_turn);
        if kind == GovernorKind::Magnus {
            assert_eq!(d::harvest_percent(&s.game, home), 50);
        }
        if kind == GovernorKind::Liang {
            assert_eq!(d::builder_charges(&s.game, home), 1);
        }
        let rng = s.game.rng.clone();
        assign(&mut s, kind, Some(other));
        if kind == GovernorKind::Magnus {
            assert_eq!(d::harvest_percent(&s.game, home), 0);
        }
        if kind == GovernorKind::Liang {
            assert_eq!(d::builder_charges(&s.game, home), 0);
        }
        assert!(d::established_governor(&s.game, home).is_none());
        assert_eq!(
            governor(&s, kind)
                .return_establishment_delay(home, s.game.turn)
                .unwrap(),
            0
        );
        assign(&mut s, kind, Some(home));
        assert!(d::established_governor(&s.game, home).is_some());
        assert_eq!(s.game.rng, rng);
        assign(&mut s, kind, None);
        rounds(&mut s, 1);
        assign(&mut s, kind, Some(home));
        assert_eq!(governor(&s, kind).established_turn, s.game.turn + 1);
        let promotion = Promotion::ALL
            .into_iter()
            .find(|p| p.kind() == kind && p.prerequisites().is_empty())
            .unwrap();
        let deadline = governor(&s, kind).established_turn;
        act(&mut s, Diplomatic::PromoteGovernor { kind, promotion });
        assert_eq!(governor(&s, kind).established_turn, deadline);
        rounds(&mut s, 1);
        assert!(d::established_governor(&s.game, home).is_some());
        assign(&mut s, kind, None);
        rounds(&mut s, threshold);
        assign(&mut s, kind, Some(home));
        assert_eq!(governor(&s, kind).established_turn, s.game.turn + threshold);
    }
}

#[test]
fn establishment_waits_for_the_governors_owner_activation() {
    let (mut s, [_, _, city]) = fixture();
    end_active_turn(&mut s);
    assert_eq!(s.game.active_player, B);
    let kind = GovernorKind::Liang;
    s.execute(
        B,
        Command::System(SystemCommand::Diplomacy(Diplomatic::AppointGovernor {
            kind,
            city,
        })),
    )
    .unwrap();
    rounds(&mut s, kind.establishment());
    assert_eq!(s.game.active_player, A);
    assert_eq!(d::builder_charges(&s.game, city), 0);
    assert_eq!(d::loyalty_breakdown(&s.rules, &s.game, city).governor, 8);

    let mut resumed =
        Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    end_active_turn(&mut s);
    end_active_turn(&mut resumed);
    assert_eq!(s.game.active_player, B);
    assert_eq!(d::builder_charges(&s.game, city), 1);
    assert_eq!(s.snapshot_json().unwrap(), resumed.snapshot_json().unwrap());
}

#[test]
fn authored_governors_keep_the_round_based_clock() {
    let (mut s, [home, other, _]) = fixture();
    Arc::make_mut(&mut s.rules).id = "authored-governors".into();
    s.game.ruleset_id.clone_from(&s.rules.id);
    let kind = GovernorKind::Victor;
    appoint(&mut s, kind, home);
    s.game.turn += 2;
    assign(&mut s, kind, Some(other));
    let gov = governor(&s, kind);
    assert!(gov.stock_establishment.is_none());
    assert_eq!(gov.return_establishment_delay(home, s.game.turn), Some(1));
    s.game.turn += 1;
    assign(&mut s, kind, Some(home));
    assert_eq!(
        governor(&s, kind).return_establishment_delay(home, s.game.turn),
        Some(2)
    );
}

#[test]
fn reyna_refreshes_free_power_on_establishment_and_same_turn_return() {
    let (mut s, [home, _, _]) = fixture();
    let city_plot = s.game.cities.get(home).unwrap().plot;
    let plot = s.game.board.neighbors(city_plot)[0];
    let tile = s.game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.feature = None;
    tile.owner = Some(A);
    tile.improvement = Some(Improvement {
        kind: "solar_farm".into(),
        pillaged: false,
    });
    s.game.cities.get_mut(home).unwrap().territory.insert(plot);
    let kind = GovernorKind::Reyna;
    appoint(&mut s, kind, home);
    for promotion in [
        Promotion::ForestryManagement,
        Promotion::TaxCollector,
        Promotion::RenewableSubsidizer,
    ] {
        act(&mut s, Diplomatic::PromoteGovernor { kind, promotion });
    }
    rounds(&mut s, 4);
    let free_power = |s: &Simulator| s.game.cities.get(home).unwrap().power.free;
    let base = free_power(&s);
    assert!(base > 0);
    rounds(&mut s, 1);
    assert_eq!(free_power(&s), base + 2);
    assign(&mut s, kind, None);
    assert_eq!(free_power(&s), base);
    assign(&mut s, kind, Some(home));
    assert_eq!(free_power(&s), base + 2);
}

#[test]
fn interrupted_stays_displacement_and_multi_city_history() {
    let (mut s, [home, other, _]) = fixture();
    let kind = GovernorKind::Pingala;
    appoint(&mut s, kind, home);
    rounds(&mut s, 2);
    assign(&mut s, kind, Some(other));
    assert_eq!(tenure(&s, kind, home), Some(2));
    assert_eq!(
        governor(&s, kind).return_establishment_delay(home, s.game.turn),
        Some(3)
    );
    rounds(&mut s, 1);
    assign(&mut s, kind, Some(home));
    assert_eq!(governor(&s, kind).established_turn, s.game.turn + 4);
    assert_eq!(tenure(&s, kind, home), Some(1));
    assert_eq!(tenure(&s, kind, other), Some(1));
    let partial = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &partial).unwrap();
    rounds(&mut s, 1);
    rounds(&mut restored, 1);
    assign(&mut s, kind, None);
    assign(&mut restored, kind, None);
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(tenure(&s, kind, home), Some(2));
    assert_eq!(tenure(&s, kind, other), None);
    // The same-turn return preserves both the inherited and newly earned turns.
    assign(&mut s, kind, Some(home));
    assert_eq!(governor(&s, kind).established_turn, s.game.turn + 3);
    rounds(&mut s, 3);
    appoint(&mut s, GovernorKind::Magnus, home);
    assert_eq!(governor(&s, kind).city, None);
    assert_eq!(tenure(&s, kind, home), Some(5));
    assign(&mut s, kind, Some(other));
    rounds(&mut s, 5);
    assign(&mut s, kind, Some(home));
    assert_eq!(tenure(&s, kind, home), None);
    assert_eq!(tenure(&s, kind, other), Some(5));
    rounds(&mut s, 1);
    assign(&mut s, kind, None);
    assert_eq!(tenure(&s, kind, home), Some(1));
    assert_eq!(tenure(&s, kind, other), Some(4));
    assert_eq!(governor(&s, GovernorKind::Magnus).city, None);
    assert_eq!(tenure(&s, GovernorKind::Magnus, home), Some(4));
}
#[test]
fn snapshots_queries_rejected_commands_and_legacy_history() {
    let (mut s, [home, _, _]) = fixture();
    let kind = GovernorKind::Liang;
    appoint(&mut s, kind, home);
    rounds(&mut s, 5);
    assign(&mut s, kind, None);
    let json = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    rounds(&mut s, 1);
    rounds(&mut restored, 1);
    assign(&mut s, kind, Some(home));
    assign(&mut restored, kind, Some(home));
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    let before = s.snapshot_json().unwrap();
    assert!(
        s.execute(
            A,
            Command::System(SystemCommand::Diplomacy(Diplomatic::AssignGovernor {
                kind,
                city: Some(home)
            }))
        )
        .is_err()
    );
    let g = s.player_view().unwrap().owned_governor(kind).unwrap();
    assert_eq!(g.return_establishment_delay(home, s.game.turn).unwrap(), 1);
    assert_eq!(s.snapshot_json().unwrap(), before);
    // Governor's compatibility contract independently of snapshot registry layout.
    let mut value = serde_json::to_value(governor(&s, kind)).unwrap();
    value.as_object_mut().unwrap().remove("stock_establishment");
    let old: Governor = serde_json::from_value(value).unwrap();
    assert!(old.established_departures.is_empty());
    assert!(old.stock_establishment.is_none());
    assert_eq!(old.established_turn, governor(&s, kind).established_turn);
    fn strip_history(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                fields.remove("established_departures");
                fields.remove("stock_establishment");
                for value in fields.values_mut() {
                    strip_history(value);
                }
            }
            serde_json::Value::Array(values) => {
                for value in values {
                    strip_history(value);
                }
            }
            _ => {}
        }
    }
    let mut legacy: serde_json::Value = serde_json::from_str(&before).unwrap();
    strip_history(&mut legacy);
    let mut legacy = Simulator::from_snapshot_json(s.rules.clone(), &legacy.to_string()).unwrap();
    assert!(governor(&legacy, kind).established_departures.is_empty());
    assert_eq!(tenure(&legacy, kind, home), Some(4));
    assert_eq!(
        governor(&legacy, kind).established_turn,
        governor(&s, kind).established_turn
    );
    rounds(&mut legacy, 1);
    rounds(&mut s, 1);
    assert_eq!(tenure(&legacy, kind, home), Some(5));
    assert_eq!(s.snapshot_json().unwrap(), legacy.snapshot_json().unwrap());

    // Full current snapshots validate remembered city identities and tenure.
    let mut invalid = s.game.clone();
    invalid.players.get_mut(A).unwrap().governors[0]
        .stock_establishment
        .as_mut()
        .unwrap()
        .tenure
        .insert(home, 6);
    assert!(Simulator::new(s.rules.clone(), invalid).is_err());
    let mut invalid = s.game.clone();
    invalid.players.get_mut(A).unwrap().governors[0]
        .stock_establishment
        .as_mut()
        .unwrap()
        .tenure
        .insert(CityId(u32::MAX), 2);
    assert!(Simulator::new(s.rules.clone(), invalid).is_err());
    assert_eq!(
        Governor::default().return_establishment_delay(home, s.game.turn),
        None
    );
}
#[test]
fn transfer_while_elsewhere_removal_and_recapture_reset_memory() {
    let (mut s, [home, other, _]) = fixture();
    super::disable_domination(&mut s.game);
    s.game.cities.get_mut(home).unwrap().founder = B;
    let kind = GovernorKind::Victor;
    appoint(&mut s, kind, home);
    rounds(&mut s, 3);
    assign(&mut s, kind, Some(other));
    c6_sim::engine::transfer_city(&s.rules, &mut s.game, home, B).unwrap();
    assert_eq!(tenure(&s, kind, home), None);
    c6_sim::engine::transfer_city(&s.rules, &mut s.game, home, A).unwrap();
    assign(&mut s, kind, Some(home));
    assert_eq!(governor(&s, kind).established_turn, s.game.turn + 3);
    rounds(&mut s, 3);
    assign(&mut s, kind, Some(other));
    s.game.cities.get_mut(home).unwrap().owner_before_occupation = Some(B);
    s.game.systems.pending_captures.insert(
        home,
        c6_sim::systems::PendingCapture {
            captor: A,
            previous_owner: B,
        },
    );
    s.execute(
        A,
        Command::System(SystemCommand::ResolveCapturedCity {
            city: home,
            disposition: c6_sim::systems::CaptureDisposition::Raze,
        }),
    )
    .unwrap();
    assert_eq!(tenure(&s, kind, home), None);
    Simulator::new(s.rules.clone(), s.game.clone()).unwrap();
}

#[test]
fn amani_foreign_envoys_war_recall_and_hidden_history() {
    let (mut s, [_, _, foreign]) = fixture();
    s.game.players.get_mut(B).unwrap().kind = PlayerKind::CityState;
    s.game
        .systems
        .geography
        .river_names
        .retain(|_, name| name.discoverer != B);
    s.game.cities.get_mut(foreign).unwrap().founder = A;
    // Rebuild the next sample for the fixture's new roster of major players.
    s.game.systems.environment.carbon = Default::default();
    let plot = s.game.cities.get(foreign).unwrap().plot;
    let known = s.game.board.get(plot).unwrap().clone();
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .known_plots
        .insert(plot, known);
    appoint(&mut s, GovernorKind::Amani, foreign);
    rounds(&mut s, 4);
    assert_eq!(d::effective_envoys(&s.game, A, B), 0);
    rounds(&mut s, 1);
    assert_eq!(d::effective_envoys(&s.game, A, B), 2);
    assign(&mut s, GovernorKind::Amani, None);
    assert_eq!(d::effective_envoys(&s.game, A, B), 0);
    assign(&mut s, GovernorKind::Amani, Some(foreign));
    assert_eq!(d::effective_envoys(&s.game, A, B), 2);
    act(
        &mut s,
        Diplomatic::DeclareWar {
            target: B,
            casus_belli: d::CasusBelli::Surprise,
        },
    );
    assert_eq!(governor(&s, GovernorKind::Amani).city, None);
    assert_eq!(tenure(&s, GovernorKind::Amani, foreign), Some(5));
    assert_eq!(d::effective_envoys(&s.game, A, B), 0);
    Simulator::new(s.rules.clone(), s.game.clone()).unwrap();
    let json = s.snapshot_json().unwrap();
    Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    let exposed_history = |s: &Simulator| {
        s.player_view()
            .unwrap()
            .owned_governor(GovernorKind::Amani)
            .unwrap()
            .stock_establishment
            .unwrap()
            .tenure
    };
    let historical = s.game.players.get(A).unwrap().known_plots[&plot].clone();
    s.game.players.get_mut(A).unwrap().visible.insert(plot);
    assert!(exposed_history(&s).contains_key(&foreign));
    // Unknown IDs are withheld, even if the actor's visible set contains the plot.
    s.game.players.get_mut(A).unwrap().known_plots.remove(&plot);
    assert!(exposed_history(&s).is_empty());
    // Preserve the historically known city but remove current visibility. The old
    // known-only filter would expose this entry and fail the following assertion.
    let player = s.game.players.get_mut(A).unwrap();
    player.known_plots.insert(plot, historical);
    player.visible.remove(&plot);
    assert_eq!(player.known_plots[&plot].city, Some(foreign));
    assert!(!player.visible.contains(&plot));
    let before_history = exposed_history(&s);
    assert!(before_history.is_empty());
    assert_eq!(tenure(&s, GovernorKind::Amani, foreign), Some(5));
    let hidden = s.snapshot_json().unwrap();
    // The same observation filter also protects partially earned progress.
    let mut partial = Simulator::from_snapshot_json(s.rules.clone(), &hidden).unwrap();
    let memory = 2;
    partial.game.players.get_mut(A).unwrap().governors[0]
        .stock_establishment
        .as_mut()
        .unwrap()
        .tenure
        .insert(foreign, memory);
    assert!(exposed_history(&partial).is_empty());
    partial
        .game
        .players
        .get_mut(A)
        .unwrap()
        .visible
        .insert(plot);
    assert_eq!(exposed_history(&partial).get(&foreign), Some(&memory));
    // An unseen ownership cycle changes authoritative history but not its exposed map.
    let recipient = s.game.players.insert(Player {
        alive: true,
        kind: PlayerKind::FreeCities,
        ..Default::default()
    });
    c6_sim::engine::transfer_city(&s.rules, &mut s.game, foreign, recipient).unwrap();
    assert_eq!(tenure(&s, GovernorKind::Amani, foreign), None);
    assert_eq!(
        s.game.players.get(A).unwrap().known_plots[&plot].city,
        Some(foreign)
    );
    assert_eq!(exposed_history(&s), before_history);
    // The same invariant holds for unseen removal while the real timestamp still exists.
    let mut removed = Simulator::from_snapshot_json(s.rules.clone(), &hidden).unwrap();
    removed
        .game
        .cities
        .get_mut(foreign)
        .unwrap()
        .owner_before_occupation = Some(A);
    removed.game.systems.pending_captures.insert(
        foreign,
        c6_sim::systems::PendingCapture {
            captor: B,
            previous_owner: A,
        },
    );
    let command = SystemCommand::ResolveCapturedCity {
        city: foreign,
        disposition: c6_sim::systems::CaptureDisposition::Raze,
    };
    c6_sim::systems::validate(&removed.rules, &removed.game, B, &command).unwrap();
    c6_sim::systems::apply(&removed.rules, &mut removed.game, B, command);
    assert_eq!(tenure(&removed, GovernorKind::Amani, foreign), None);
    assert_eq!(
        removed.game.players.get(A).unwrap().known_plots[&plot].city,
        Some(foreign)
    );
    assert_eq!(exposed_history(&removed), before_history);
}

#[test]
fn conditional_foreign_ibrahim_assignment_is_rechecked_after_city_transfer() {
    use c6_sim::action_space::Availability;

    let (mut s, [home, _, foreign]) = fixture();
    let kind = GovernorKind::Ibrahim;
    let player = s.game.players.get_mut(A).unwrap();
    player.civilization = "ottoman".into();
    player.leader = "suleiman".into();
    d::apply_checked(
        &s.rules,
        &mut s.game,
        A,
        Diplomatic::AppointGovernor { kind, city: home },
    )
    .unwrap();
    assert_eq!(s.game.players.get(A).unwrap().governor_titles, 19);

    let plot = s.game.cities.get(foreign).unwrap().plot;
    let known = s.game.board.get(plot).unwrap().clone();
    let player = s.game.players.get_mut(A).unwrap();
    player.known_plots.insert(plot, known);
    player.visible.insert(plot);
    let assignment = Diplomatic::AssignGovernor {
        kind,
        city: Some(foreign),
    };
    let order = Command::System(SystemCommand::Diplomacy(assignment.clone()));
    assert!(matches!(
        s.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&order),
        Some(Availability::Conditional { .. })
    ));
    s.validate(A, &order).unwrap();
    let check_borrowed = |s: &mut Simulator, visible| {
        let expected = s
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&order)
            .cloned();
        let session = s.decision_session();
        let view = session.player_view().unwrap();
        assert_eq!(view.allows(&order).unwrap(), visible);
        assert_eq!(view.diplomatic_availability(&assignment), expected);
        assert_eq!(
            view.diplomatic_governor_options(kind)
                .iter()
                .any(|family| family.choices.contains(&order)),
            visible
        );
    };
    check_borrowed(&mut s, true);
    s.game.players.get_mut(A).unwrap().visible.remove(&plot);
    check_borrowed(&mut s, false);
    s.game.players.get_mut(A).unwrap().visible.insert(plot);

    let recipient = s.game.players.insert(Player {
        alive: true,
        kind: PlayerKind::FreeCities,
        ..Default::default()
    });
    c6_sim::engine::transfer_city(&s.rules, &mut s.game, foreign, recipient).unwrap();
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(A, order).is_err());
    assert!(d::apply_checked(&s.rules, &mut s.game, A, assignment).is_err());
    assert_eq!(s.snapshot_json().unwrap(), before);
    assert_eq!(governor(&s, kind).city, Some(home));
    assert_eq!(
        s.game.cities.get(home).unwrap().governor.as_deref(),
        Some("ibrahim")
    );
}

#[test]
fn neutralization_preserves_history_but_requires_recovery_then_external_assignment() {
    use c6_sim::espionage::{self as e, Mission, MissionState};
    let (mut s, [home, _, away]) = fixture_at_speed(GameSpeed::Online);
    let spy = s.game.units.insert(Unit {
        owner: B,
        kind: "spy".into(),
        plot: s.game.cities.get(away).unwrap().plot,
        hp: 100,
        ..Default::default()
    });
    s.game.players.get_mut(B).unwrap().units.push(spy);
    s.game
        .players
        .get_mut(B)
        .unwrap()
        .civics
        .insert("diplomatic_service".into());
    s.game.systems.espionage.spies.insert(
        spy,
        e::Spy {
            status: MissionState::Ready {
                city: home,
                owner: A,
            },
            owner: B,
            level: 0,
            promotions: Default::default(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Default::default(),
            intel: Vec::new(),
        },
    );
    let command = e::Command::Start {
        spy,
        mission: Mission::NeutralizeGovernor,
        district: None,
    };
    assert!(e::validate(&s.rules, &s.game, B, &command).is_err());
    let home_plot = s.game.cities.get(home).unwrap().plot;
    let known_home = s.game.board.get(home_plot).unwrap().clone();
    let visitor = s.game.players.get_mut(B).unwrap();
    visitor.civilization = "ottoman".into();
    visitor.leader = "suleiman".into();
    visitor.known_plots.insert(home_plot, known_home);
    d::apply_checked(
        &s.rules,
        &mut s.game,
        B,
        Diplomatic::AppointGovernor {
            kind: GovernorKind::Ibrahim,
            city: home,
        },
    )
    .unwrap();
    assert!(e::validate(&s.rules, &s.game, B, &command).is_err());
    appoint(&mut s, GovernorKind::Victor, home);
    assert!(d::established_governor(&s.game, home).is_none());
    e::validate(&s.rules, &s.game, B, &command).unwrap();
    e::apply(&s.rules, &mut s.game, B, command);
    let due = match s.game.systems.espionage.spies[&spy].status {
        MissionState::Active { due, .. } => due,
        _ => unreachable!(),
    };
    let turns_until_due = due - s.game.turn;
    rounds(&mut s, turns_until_due);
    // B's opening draws its city's border nomination before resolving the mission.
    s.game.rng.gameplay = (0..1000)
        .map(c6_sim::rng::Rng::stock_gameplay)
        .find(|rng| {
            let mut draws = rng.clone();
            draws.next_u64();
            draws.below(216).unwrap() == 215
        })
        .unwrap();
    end_active_turn(&mut s);
    assert_eq!((s.game.turn, s.game.active_player), (due, B));
    assert_eq!(
        s.game.systems.espionage.spies[&spy].status,
        MissionState::Ready {
            city: home,
            owner: A,
        }
    );
    assert!(governor(&s, GovernorKind::Victor).city.is_none());
    rounds(&mut s, 1);
    let g = governor(&s, GovernorKind::Victor);
    assert!(g.city.is_none());
    assert_eq!(tenure(&s, GovernorKind::Victor, home), Some(2));
    let recovery = g.recovery_remaining(s.game.turn);
    // Seven Standard activations truncate to three at Online speed. One has elapsed.
    assert_eq!(recovery, 2);
    let before = s.snapshot_json().unwrap();
    assert!(
        s.execute(
            A,
            Command::System(SystemCommand::Diplomacy(Diplomatic::AssignGovernor {
                kind: GovernorKind::Victor,
                city: Some(home)
            }))
        )
        .is_err()
    );
    assert_eq!(s.snapshot_json().unwrap(), before);
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &before).unwrap();
    rounds(&mut s, recovery);
    rounds(&mut restored, recovery);
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert!(governor(&s, GovernorKind::Victor).city.is_none());
    assign(&mut s, GovernorKind::Victor, Some(home));
    assert_eq!(
        governor(&s, GovernorKind::Victor).established_turn,
        s.game.turn + 3
    );
}
