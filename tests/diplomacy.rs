use c6_sim::model::BuildingKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    action_space::Availability,
    content::stock_ruleset,
    diplomacy::{self as d, CasusBelli, Command, GovernorKind, Promotion, Terms},
    engine::Simulator,
    environment::{Event as EnvironmentEvent, HistoricMoment},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    yields::Yields,
};
use std::sync::Arc;

#[path = "support/city_state_opening.rs"]
mod city_state_opening;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/owner_activation.rs"]
mod owner_activation;

fn fixture() -> (Ruleset, Game) {
    fixture_with_barbarians(false)
}

fn fixture_with_barbarians(barbarians: bool) -> (Ruleset, Game) {
    fixture_with_rules(stock_ruleset(), barbarians)
}

fn fixture_with_rules(rules: Ruleset, barbarians: bool) -> (Ruleset, Game) {
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let city_state = PlayerId(2);
    if sim.game.players.get(city_state).unwrap().capital.is_none() {
        city_state_opening::found_city_state_capital(&mut sim, city_state);
    }
    let (rules, mut game) = (Arc::unwrap_or_clone(sim.rules), sim.game);
    game.turn = 0;
    game.systems.environment.carbon = Default::default();
    for a in [PlayerId(0), PlayerId(1), PlayerId(2)] {
        for b in [PlayerId(0), PlayerId(1), PlayerId(2)] {
            if a != b {
                game.players.get_mut(a).unwrap().met.insert(b);
            }
        }
    }
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(10000);
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .gold
        .set_cents(10000);
    (rules, game)
}
fn act(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) {
    d::validate(rules, game, actor, &cmd).unwrap();
    d::apply(rules, game, actor, cmd);
}
fn advance_owner_to(rules: &Ruleset, game: &mut Game, owner: PlayerId, turn: u32) {
    while game.turn < turn {
        game.turn += 1;
        c6_sim::systems::on_player_turn(rules, game, owner);
    }
}
fn city(game: &mut Game, owner: PlayerId, plot: PlotId, population: u32) -> CityId {
    let id = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population,
        loyalty: 100,
        territory: [plot].into(),
        ..City::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(id);
    let p = game.board.get_mut(plot).unwrap();
    p.owner = Some(owner);
    p.city = Some(id);
    id
}

fn moments(game: &Game, actor: PlayerId) -> Vec<(HistoricMoment, i32)> {
    game.systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            EnvironmentEvent::HistoricMoment {
                player,
                moment,
                points,
            } if *player == actor => Some((moment.clone(), *points)),
            _ => None,
        })
        .collect()
}
#[test]
fn offers_require_acceptance_and_gold_outlasts_quick_open_borders() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};
    let (rules, mut game) = fixture();
    game.systems.environment.speed_percent = 67;
    game.turn = 1;
    let a = PlayerId(0);
    let b = PlayerId(1);
    let payer_plot = game
        .units
        .get(game.players.get(a).unwrap().units[0])
        .unwrap()
        .plot;
    let income = city(&mut game, a, payer_plot, 1);
    let district = game.districts.insert(District {
        city: income,
        plot: payer_plot,
        kind: DistrictKind::CityCenter,
        ..District::default()
    });
    game.board.get_mut(payer_plot).unwrap().district = Some(district);
    game.cities
        .get_mut(income)
        .unwrap()
        .districts
        .push(district);
    c6_sim::fortifications::initialize_district(&rules, &mut game, district);
    game.cities
        .get_mut(income)
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::FlatYields(Yields {
                gold: 500,
                ..Yields::ZERO
            }),
        });
    // Both sides must unlock border agreements; the assertions exercise a grant,
    // rather than the freely open borders of the pre-Early-Empire game.
    for actor in [a, b] {
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert(CivicId::EarlyEmpire);
    }
    act(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: Terms {
                gold: 1000,
                gold_per_turn: 100,
                open_borders: true,
                ..Terms::default()
            },
            receive: Terms::default(),
            duration: 10,
        },
    );
    assert_eq!(game.players.get(a).unwrap().gold.cents(), 10000);
    assert!(!d::has_open_borders(&rules, &game, a, b));
    act(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert_eq!(game.players.get(a).unwrap().gold.cents(), 9000);
    assert!(d::has_open_borders(&rules, &game, a, b));
    assert!(!d::has_open_borders(&rules, &game, b, a));
    assert_eq!(game.players.get(b).unwrap().gold.cents(), 11_000);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    for _ in 0..25 {
        owner_activation::next_activation(&mut sim, a);
    }
    assert!(!d::has_open_borders(&sim.rules, &sim.game, a, b));
    assert!(sim.game.systems.diplomacy.gold_installments[&0].registered);
    assert_eq!(sim.game.players.get(b).unwrap().gold.cents(), 13_500);
    for _ in 0..5 {
        owner_activation::next_activation(&mut sim, a);
    }
    assert_eq!(sim.game.players.get(b).unwrap().gold.cents(), 14_000);
    owner_activation::next_activation(&mut sim, a);
    assert_eq!(sim.game.players.get(b).unwrap().gold.cents(), 14_000);
    assert!(sim.game.systems.diplomacy.gold_installments.is_empty());
}
#[test]
fn acceptance_closes_an_offer_when_the_recipient_has_no_stockpile_room() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    game.players
        .get_mut(a)
        .unwrap()
        .resources
        .insert(ResourceKind::Iron, 10);
    act(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: Terms {
                gold: 9000,
                resources: [(ResourceKind::Iron, 10)].into(),
                ..Terms::default()
            },
            receive: Terms::default(),
            duration: 30,
        },
    );
    let cap = c6_sim::ordinary_content::resource_stockpile_capacity(&rules, &game, b);
    game.players
        .get_mut(b)
        .unwrap()
        .resources
        .insert(ResourceKind::Iron, cap);
    let mut expected = game.clone();
    expected.systems.diplomacy.offers[0].resolved = true;
    expected.systems.diplomacy.offers[0].outcome = Some(d::OfferOutcome::Unavailable);
    act(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert_eq!(
        serde_json::to_value(&expected).unwrap(),
        serde_json::to_value(&game).unwrap()
    );
    assert_eq!(game.players.get(a).unwrap().gold.cents(), 10000);
}

#[test]
fn strategic_deal_settles_authored_and_loaded_stock_balances() {
    let rules = stock_ruleset();
    let (rules, mut game) = fixture_with_rules(rules, false);
    let a = PlayerId(0);
    let b = PlayerId(1);
    let seller = game.players.get_mut(a).unwrap();
    seller.resources.insert(ResourceKind::Iron, 10);
    seller.resources.insert(ResourceKind::Aluminum, 8);
    let buyer = game.players.get_mut(b).unwrap();
    buyer.resources = serde_json::from_str(r#"{"niter":9}"#).unwrap();

    let give = Terms {
        resources: [(ResourceKind::Iron, 4), (ResourceKind::Aluminum, 2)].into(),
        ..Terms::default()
    };
    let receive = Terms {
        resources: [(ResourceKind::Niter, 3)].into(),
        ..Terms::default()
    };
    d::apply_checked(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: give.clone(),
            receive: receive.clone(),
            duration: 30,
        },
    )
    .unwrap();
    d::apply_checked(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();

    let seller = &game.players.get(a).unwrap().resources;
    let buyer = &game.players.get(b).unwrap().resources;
    assert_eq!(
        (
            seller[ResourceKind::Aluminum],
            seller[ResourceKind::Iron],
            seller[ResourceKind::Niter]
        ),
        (6, 6, 3)
    );
    assert_eq!(
        (
            buyer[ResourceKind::Aluminum],
            buyer[ResourceKind::Iron],
            buyer[ResourceKind::Niter]
        ),
        (2, 4, 6)
    );
    let offer = &game.systems.diplomacy.offers[0];
    assert_eq!(offer.outcome, Some(d::OfferOutcome::Accepted));
    assert_eq!(offer.give, give);
    assert_eq!(offer.receive, receive);
}

#[test]
fn governors_establish_promote_and_lose_effects_when_reassigned() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let first = city(&mut game, a, PlotId(1), 3);
    let second = city(&mut game, a, PlotId(2), 2);
    game.players.get_mut(a).unwrap().governor_titles = 4;
    act(
        &rules,
        &mut game,
        a,
        Command::AppointGovernor {
            kind: GovernorKind::Pingala,
            city: first,
        },
    );
    act(
        &rules,
        &mut game,
        a,
        Command::PromoteGovernor {
            kind: GovernorKind::Pingala,
            promotion: Promotion::Researcher,
        },
    );
    let base = Yields {
        science: 1000,
        ..Yields::ZERO
    };
    assert_eq!(
        d::modify_city_yields(&rules, &game, first, base).science,
        1000
    );
    advance_owner_to(&rules, &mut game, a, 5);
    assert_eq!(
        d::modify_city_yields(&rules, &game, first, base).science,
        1300
    );
    act(
        &rules,
        &mut game,
        a,
        Command::AssignGovernor {
            kind: GovernorKind::Pingala,
            city: Some(second),
        },
    );
    assert_eq!(
        d::modify_city_yields(&rules, &game, first, base).science,
        1000
    );
    assert_eq!(
        d::modify_city_yields(&rules, &game, second, base).science,
        1000
    );
    advance_owner_to(&rules, &mut game, a, 10);
    assert_eq!(
        d::modify_city_yields(&rules, &game, second, base).science,
        1200
    );
    assert!(
        d::validate(
            &rules,
            &game,
            a,
            &Command::AssignGovernor {
                kind: GovernorKind::Pingala,
                city: Some(second)
            }
        )
        .is_err()
    );
}
#[test]
fn emissary_loyalty_from_city_state_excludes_host_and_appointing_owner() {
    let (rules, mut game) = fixture();
    let owner = PlayerId(0);
    let rival = PlayerId(1);
    let city_state = PlayerId(2);
    let host = game.players.get(city_state).unwrap().cities[0];
    let host_plot = game.cities.get(host).unwrap().plot;
    let plots = game.board.neighbors(host_plot);
    let own = city(&mut game, owner, plots[0], 3);
    let foreign = city(&mut game, rival, plots[1], 3);
    let player = game.players.get_mut(owner).unwrap();
    player.governor_titles = 2;
    player
        .known_plots
        .insert(host_plot, game.board.get(host_plot).unwrap().clone());
    act(
        &rules,
        &mut game,
        owner,
        Command::AppointGovernor {
            kind: GovernorKind::Amani,
            city: host,
        },
    );
    act(
        &rules,
        &mut game,
        owner,
        Command::PromoteGovernor {
            kind: GovernorKind::Amani,
            promotion: Promotion::Emissary,
        },
    );

    let loyalty = |game: &Game, city| {
        let breakdown = d::loyalty_breakdown(&rules, game, city);
        (breakdown.governor, breakdown.governor_auras)
    };
    advance_owner_to(&rules, &mut game, owner, 4);
    assert_eq!(loyalty(&game, foreign), (0, 0));
    advance_owner_to(&rules, &mut game, owner, 5);
    assert_eq!(loyalty(&game, host), (0, 0));
    assert_eq!(loyalty(&game, own), (0, 0));
    assert_eq!(loyalty(&game, foreign), (0, -2));

    act(
        &rules,
        &mut game,
        owner,
        Command::DeclareWar {
            target: city_state,
            casus_belli: CasusBelli::Surprise,
        },
    );
    assert_eq!(loyalty(&game, foreign), (0, 0));
}
#[test]
fn envoy_threshold_and_amani_ties_are_deterministic() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let cs = PlayerId(2);
    let state_city = game.players.get(cs).unwrap().cities[0];
    let plot = game.cities.get(state_city).unwrap().plot;
    game.players
        .get_mut(b)
        .unwrap()
        .known_plots
        .insert(plot, game.board.get(plot).unwrap().clone());
    game.players.get_mut(b).unwrap().governor_titles = 1;
    game.players.get_mut(b).unwrap().envoys.insert(cs, 1);
    act(
        &rules,
        &mut game,
        b,
        Command::AppointGovernor {
            kind: GovernorKind::Amani,
            city: state_city,
        },
    );
    assert_eq!(d::suzerain(&game, cs), None);
    advance_owner_to(&rules, &mut game, b, 4);
    game.turn += 1;
    c6_sim::systems::on_player_turn(&rules, &mut game, a);
    assert_eq!(d::effective_envoys(&game, b, cs), 1);
    assert_eq!(d::suzerain(&game, cs), None);
    c6_sim::systems::on_player_turn(&rules, &mut game, b);
    assert_eq!(d::effective_envoys(&game, b, cs), 3);
    assert_eq!(d::suzerain(&game, cs), Some(b));
    game.players.get_mut(a).unwrap().envoys.insert(cs, 3);
    assert_eq!(d::suzerain(&game, cs), None);
}
#[test]
fn suzerain_can_overtake_an_earlier_tie_after_amani_establishes() {
    let (_, mut game) = fixture();
    let (a, b, cs) = (PlayerId(0), PlayerId(1), PlayerId(2));
    for rival in [a, b] {
        game.players.get_mut(rival).unwrap().envoys.insert(cs, 4);
    }
    let host = game.players.get(cs).unwrap().cities[0];
    let contender = game.players.insert(Player {
        kind: PlayerKind::Major,
        alive: true,
        envoys: [(cs, 1)].into(),
        governors: vec![Governor {
            city: Some(host),
            promotions: [Promotion::Puppeteer].into(),
            established_turn: 5,
            ..Governor::new(GovernorKind::Amani)
        }],
        ..Player::default()
    });
    game.turn = 4;
    assert_eq!(d::suzerain(&game, cs), None);

    game.turn = 5;
    assert_eq!(d::effective_envoys(&game, contender, cs), 6);
    assert_eq!(d::suzerain(&game, cs), Some(contender));
    game.players.get_mut(b).unwrap().envoys.insert(cs, 6);
    assert_eq!(d::suzerain(&game, cs), None);
}

#[test]
fn citystate_quest_completion_awards_exactly_one_envoy() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let cs = PlayerId(2);
    let tech = rules.technologies.keys().next().unwrap().clone();
    act(
        &rules,
        &mut game,
        cs,
        Command::IssueQuest {
            target: a,
            quest: d::Quest::Research(tech.technology().unwrap()),
        },
    );
    assert!(
        d::validate(
            &rules,
            &game,
            cs,
            &Command::IssueQuest {
                target: a,
                quest: d::Quest::TradeRoute
            }
        )
        .is_err()
    );
    game.players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert(tech.technology().unwrap());
    game.turn = 1;
    d::on_round(&rules, &mut game);
    assert_eq!(d::effective_envoys(&game, a, cs), 1);
    game.turn = 2;
    d::on_round(&rules, &mut game);
    assert_eq!(d::effective_envoys(&game, a, cs), 1);
}

#[test]
fn envoy_tiers_are_local_and_geneva_modifies_recurring_empire_science() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let cs = PlayerId(2);
    // This test concerns Geneva, independent of the configured roster's first
    // identity (Akkad in the complete ordinary city-state catalog).
    let state = game.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.identity = d::CityStateIdentity::Geneva;
    state.category = d::CityStateCategory::Scientific;
    game.players.get_mut(cs).unwrap().civilization = Some(PlayerCivilization::CityState(
        c6_sim::diplomacy::CityStateIdentity::Geneva,
    ));
    game.players.get_mut(cs).unwrap().name = "Geneva".into();
    let capital = city(&mut game, a, PlotId(1), 2);
    game.players.get_mut(a).unwrap().capital = Some(capital);
    let campus = game.districts.insert(District {
        city: capital,
        kind: DistrictKind::Campus,
        plot: PlotId(2),
        buildings: [BuildingKind::Library].into(),
        ..District::default()
    });
    game.cities.get_mut(capital).unwrap().districts.push(campus);
    game.players.get_mut(a).unwrap().envoys.insert(cs, 1);
    assert_eq!(d::city_yields(&rules, &game, capital).science, 200);
    // Ethiopia-pack tiers attach +1/+2/+3 to the corresponding buildings.
    // These flat envoy tiers remain city-local. Geneva's peaceful +15%
    // composes once at the recurring empire Science boundary after suzerainty.
    game.districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .install(BuildingKind::University);
    game.players.get_mut(a).unwrap().envoys.insert(cs, 3);
    assert_eq!(d::city_yields(&rules, &game, capital).science, 400);
    assert_eq!(
        c6_sim::query::city_yields(&rules, &game, capital).science,
        1700
    );
    assert_eq!(
        c6_sim::query::recurring_science_percent(&rules, &game, a),
        15
    );
    // Geneva adds 652 Q8 units to 4352. The resulting 5004 Q8 is 1954 hundredths.
    assert_eq!(
        c6_sim::query::player_recurring_science(&rules, &game, a),
        1954
    );
    game.districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .install(BuildingKind::ResearchLab);
    game.players.get_mut(a).unwrap().envoys.insert(cs, 6);
    assert_eq!(d::city_yields(&rules, &game, capital).science, 700);
    // The Research Lab and its envoy tier bring the base to 7680 Q8.
    assert_eq!(
        c6_sim::query::city_yields(&rules, &game, capital).science,
        3000
    );
    assert_eq!(
        c6_sim::query::player_recurring_science(&rules, &game, a),
        3450
    );

    game.diplomacy.relation_mut(a, PlayerId(1)).at_war = true;
    assert_eq!(d::city_yields(&rules, &game, capital).science, 700);
    assert_eq!(
        c6_sim::query::recurring_science_percent(&rules, &game, a),
        0
    );
    assert_eq!(
        c6_sim::query::player_recurring_science(&rules, &game, a),
        c6_sim::query::city_yields(&rules, &game, capital).science
    );
}

#[test]
fn aligned_citystate_war_retains_envoys_and_peace_restores_their_yields() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let cs = PlayerId(2);
    let home = city(&mut game, a, PlotId(1), 2);
    let state = game.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.category = d::CityStateCategory::Scientific;
    let attacker = game.players.get_mut(a).unwrap();
    attacker.capital = Some(home);
    attacker.envoys.insert(cs, 2);
    game.players.get_mut(b).unwrap().envoys.insert(cs, 3);
    assert_eq!(d::city_yields(&rules, &game, home).science, 100);
    act(
        &rules,
        &mut game,
        a,
        Command::DeclareWar {
            target: b,
            casus_belli: CasusBelli::Surprise,
        },
    );
    assert!(c6_sim::systems::is_at_war(&game, a, cs));
    let key = Diplomacy::key(a, cs);
    assert_eq!(game.systems.diplomacy.wars[&key].aggressor, cs);
    assert_eq!(game.systems.diplomacy.aligned_wars[&key], b);
    assert_eq!(game.players.get(a).unwrap().envoys[&cs], 2);
    assert_eq!(d::suzerain(&game, cs), Some(b));
    assert_eq!(d::city_yields(&rules, &game, home).science, 0);
    game.systems.diplomacy.weariness_by_war.extend([
        (d::directed_key(a, b), 5_800),
        (d::directed_key(b, a), 4_800),
    ]);

    let mut displaced = game.clone();
    displaced.players.get_mut(a).unwrap().unassigned_envoys = 1;
    act(
        &rules,
        &mut displaced,
        a,
        Command::SendEnvoy { city_state: cs },
    );
    assert!(c6_sim::systems::is_at_war(&displaced, a, b));
    assert!(!c6_sim::systems::is_at_war(&displaced, a, cs));
    assert_eq!(
        displaced.systems.diplomacy.weariness_by_war[&d::directed_key(a, b)],
        5_800
    );

    game.turn = 10;
    let peace = Terms {
        peace: true,
        ..Terms::default()
    };
    act(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: peace.clone(),
            receive: peace,
            duration: 10,
        },
    );
    act(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert!(!c6_sim::systems::is_at_war(&game, a, cs));
    assert_eq!(game.systems.diplomacy.weariness[&a], 3_800);
    assert_eq!(game.systems.diplomacy.weariness[&b], 2_800);
    assert_eq!(game.players.get(a).unwrap().envoys[&cs], 2);
    assert_eq!(d::city_yields(&rules, &game, home).science, 100);
    assert!(
        !moments(&game, a)
            .iter()
            .any(|(moment, _)| { matches!(moment, HistoricMoment::EnemyCityStatePacified { .. }) })
    );
    game.turn += 1;
    d::on_round(&rules, &mut game);
    d::settle_war_weariness(&mut game, a);
    assert_eq!(game.systems.diplomacy.weariness[&a], 3_600);
}

fn expire_test_levy(rules: &Ruleset, game: &mut Game, city_state: PlayerId) {
    game.systems
        .diplomacy
        .levies
        .last_mut()
        .unwrap()
        .stock_turns_remaining = Some(1);
    assert_eq!(d::on_player_turn(rules, game, city_state).len(), 1);
}

fn place_levy_on_open_plots(game: &mut Game, city_state: PlayerId) {
    let units = game.players.get(city_state).unwrap().units.clone();
    let plots: Vec<_> = game
        .board
        .ids()
        .filter(|&plot| {
            let tile = game.board.get(plot).unwrap();
            tile.owner.is_none()
                && c6_sim::query::is_passable_land(tile)
                && game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .take(units.len())
        .collect();
    for (id, plot) in units.into_iter().zip(plots) {
        game.units.get_mut(id).unwrap().plot = plot;
    }
}

#[test]
fn army_levy_scores_each_purchase_with_a_six_tile_wartime_threshold() {
    let (rules, mut game) = fixture();
    let (a, b, cs) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let state_plot = game
        .cities
        .get(game.players.get(cs).unwrap().cities[0])
        .unwrap()
        .plot;
    let free_plot_at = |distance| {
        (0..game.board.plots.len() as u32)
            .map(PlotId)
            .find(|&id| {
                game.board.get(id).is_some_and(|plot| plot.city.is_none())
                    && game.board.distance(id, state_plot) == Some(distance)
            })
            .unwrap()
    };
    let near = free_plot_at(6);
    let far = free_plot_at(7);
    let home = free_plot_at(1);
    city(&mut game, b, far, 1);
    let taj = city(&mut game, a, home, 1);
    game.world.wonders.insert(WonderKind::TajMahal, taj);
    d::grant_envoys(&rules, &mut game, a, cs, 3);
    game.players.get_mut(a).unwrap().gold.set_cents(50_000);
    place_levy_on_open_plots(&mut game, cs);
    let score = game.players.get(a).unwrap().era_score;
    act(
        &rules,
        &mut game,
        a,
        Command::DeclareWar {
            target: b,
            casus_belli: CasusBelli::Surprise,
        },
    );
    let levy = Command::LevyArmy { city_state: cs };
    act(&rules, &mut game, a, levy.clone());
    assert!(d::apply_checked(&rules, &mut game, a, levy.clone()).is_err());
    assert_eq!(game.players.get(a).unwrap().era_score, score + 1);
    game.turn = 30;
    expire_test_levy(&rules, &mut game, cs);
    city(&mut game, b, near, 1);
    act(&rules, &mut game, a, levy.clone());
    assert_eq!(game.players.get(a).unwrap().era_score, score + 4);
    game.turn = 60;
    expire_test_levy(&rules, &mut game, cs);
    d::peace_after_liberation(&mut game, a, b);
    act(&rules, &mut game, a, levy);
    assert_eq!(game.players.get(a).unwrap().era_score, score + 5);
    let levy_scores: Vec<_> = moments(&game, a)
        .into_iter()
        .filter_map(|(moment, points)| match moment {
            HistoricMoment::CityStateArmyLevied {
                city_state,
                near_enemy,
            } if city_state == cs => Some((near_enemy, points)),
            _ => None,
        })
        .collect();
    assert_eq!(levy_scores, [(false, 1), (true, 2), (false, 1)]);
}

#[test]
fn citystate_war_obligation_retains_the_enrolled_majors_envoys() {
    let (_, mut game) = fixture();
    let major = PlayerId(0);
    let cs = PlayerId(2);
    game.players.get_mut(major).unwrap().envoys.insert(cs, 2);
    d::enact_war_obligation(&mut game, major, cs).unwrap();
    assert!(c6_sim::systems::is_at_war(&game, major, cs));
    assert_eq!(game.players.get(major).unwrap().envoys[&cs], 2);
}

#[test]
fn combat_war_weariness_changes_city_amenities_and_happiness_until_decay() {
    use c6_sim::{
        MovementPoints,
        city_economy::{self, HappinessLevel},
        engine::{AttackMode, AttackTarget, Command as EngineCommand, Simulator},
        production::ProductionWork,
        query,
    };

    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let neutral = game.players.get(PlayerId(2)).unwrap().cities[0];
    let unowned_land = |plot| {
        game.board.get(plot).is_some_and(|p| {
            p.owner.is_none()
                && query::is_passable_land(p)
                && game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
    };
    let (from, battle) = game
        .board
        .ids()
        .filter(|&plot| unowned_land(plot))
        .find_map(|from| {
            game.board
                .neighbors(from)
                .into_iter()
                .find(|&plot| unowned_land(plot))
                .map(|battle| (from, battle))
        })
        .unwrap();
    let mut city_sites: Vec<_> = game
        .board
        .ids()
        .filter(|&plot| plot != from && plot != battle && unowned_land(plot))
        .collect();
    city_sites.sort_by_key(|&plot| game.board.distance(plot, battle).unwrap());
    let far = city(&mut game, a, *city_sites.last().unwrap(), 2);
    let near = city(&mut game, a, city_sites[0], 3);
    let near_city = game.cities.get_mut(near).unwrap();
    near_city.housing_bonus = 20;
    near_city.amenities_bonus = 2;
    for plot in [from, battle] {
        game.players.get_mut(a).unwrap().visible.insert(plot);
    }
    let mut insert_unit = |owner, kind: UnitKind, plot| {
        let id = game.units.insert(Unit {
            owner,
            kind: kind.into(),
            plot,
            hp: 100,
            movement: MovementPoints::from_whole(2),
            attacks_remaining: 1,
            ..Unit::default()
        });
        game.players.get_mut(owner).unwrap().units.push(id);
        id
    };
    let attacker = insert_unit(a, UnitKind::Archer, from);
    let defender = insert_unit(b, UnitKind::Warrior, battle);
    act(
        &rules,
        &mut game,
        a,
        Command::DeclareWar {
            target: b,
            casus_belli: CasusBelli::Surprise,
        },
    );
    for _ in 0..14 {
        d::record_combat(&rules, &mut game, a, b, true, false);
    }
    assert_eq!(game.systems.diplomacy.weariness[&a], 448);
    assert_eq!(query::amenities(&rules, &game, near), 0);
    assert_eq!(
        query::happiness(&rules, &game, near),
        HappinessLevel::Content
    );
    let yields = query::city_yields(&rules, &game, near);
    let neutral_amenities = query::amenities(&rules, &game, neutral);
    assert_eq!(d::loyalty_breakdown(&rules, &game, near).happiness, 0);
    assert_eq!(city_economy::growth_percent(&rules, &game, near), 100);

    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.execute(
        a,
        EngineCommand::Attack {
            mode: AttackMode::Ranged,
            attacker,
            target: AttackTarget::Unit(defender),
        },
    )
    .unwrap();
    let (rules, mut game) = (sim.rules, sim.game);
    assert_eq!(game.systems.diplomacy.weariness[&a], 480);
    assert_eq!(game.systems.diplomacy.weariness_battle_plots[&a], battle);
    assert_eq!(d::war_weariness_city_amenities(&game, near), 0);

    d::settle_war_weariness(&mut game, a);
    assert_eq!(game.systems.diplomacy.weariness[&a], 430);
    assert_eq!(d::war_weariness_city_amenities(&game, near), -1);
    assert_eq!(d::war_weariness_city_amenities(&game, far), 0);
    assert_eq!(query::amenities(&rules, &game, near), -1);
    assert_eq!(
        query::happiness(&rules, &game, near),
        HappinessLevel::Displeased
    );
    assert_eq!(query::amenities(&rules, &game, neutral), neutral_amenities);
    assert_eq!(yields.production, 100);
    let displeased_production = ProductionWork::from_raw_q8(256 * 90 / 100).hundredths();
    assert_eq!(
        query::city_yields(&rules, &game, near),
        Yields {
            food: yields.food,
            production: displeased_production,
            ..yields.scale_percent(90)
        }
    );
    assert_eq!(city_economy::growth_percent(&rules, &game, near), 85);
    assert_eq!(d::loyalty_breakdown(&rules, &game, near).happiness, -3);

    let serialized = serde_json::to_vec(&game).unwrap();
    let mut restored: Game = serde_json::from_slice(&serialized).unwrap();
    assert_eq!(d::war_weariness_city_amenities(&restored, near), -1);
    d::validate_state(&rules, &restored).unwrap();
    restored
        .systems
        .diplomacy
        .weariness_battle_plots
        .insert(a, PlotId(u32::MAX));
    assert_eq!(
        d::validate_state(&rules, &restored).unwrap_err(),
        "invalid war weariness battle location"
    );

    game.turn = 1;
    d::on_round(&rules, &mut game);
    assert_eq!(game.systems.diplomacy.weariness[&a], 430);
    d::settle_war_weariness(&mut game, a);
    assert_eq!(game.systems.diplomacy.weariness[&a], 380);
    assert_eq!(query::amenities(&rules, &game, near), 0);
    assert_eq!(query::city_yields(&rules, &game, near), yields);
    assert_eq!(city_economy::growth_percent(&rules, &game, near), 100);
    assert_eq!(d::loyalty_breakdown(&rules, &game, near).happiness, 0);
}

#[test]
fn war_weariness_allocates_opponent_tiers_before_pooling_and_uses_owner_slots() {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 5,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let [a, b, c, d, e] = [0, 1, 2, 3, 4].map(PlayerId);
    game.players.get_mut(a).unwrap().met.extend([b, c, d, e]);
    for opponent in [b, d] {
        game.diplomacy.relation_mut(a, opponent).at_war = true;
    }
    let cities = [(b, 5), (c, 3), (d, 10), (e, 1), (a, 4), (a, 4)]
        .into_iter()
        .enumerate()
        .map(|(index, (founder, population))| {
            let city = city(&mut game, a, PlotId(index as u32 + 1), population);
            game.cities.get_mut(city).unwrap().founder = founder;
            city
        })
        .collect::<Vec<_>>();
    // Put the later CityId in the earlier owner slot and place combat near the other city.
    game.players.get_mut(a).unwrap().cities.swap(4, 5);
    let balances = [(b, 2850), (c, 2200), (d, 449)];
    for (opponent, points) in balances {
        game.systems
            .diplomacy
            .weariness_by_war
            .insert(d::directed_key(a, opponent), points);
    }
    game.systems
        .diplomacy
        .weariness_battle_plots
        .insert(a, PlotId(5));
    let penalties = |game: &Game| {
        cities
            .iter()
            .map(|&city| d::war_weariness_city_amenities(game, city))
            .collect::<Vec<_>>()
    };
    assert_eq!(penalties(&game), [0; 6]);

    d::settle_war_weariness(&mut game, a);
    for (opponent, expected) in [(b, 2800), (c, 2000), (d, 399)] {
        assert_eq!(
            game.systems.diplomacy.weariness_by_war[&d::directed_key(a, opponent)],
            expected
        );
    }
    assert_eq!(penalties(&game), [-6, -3, 0, -2, 0, -1]);
    assert_eq!(d::war_weariness_amenities(&game, a), -12);

    let saved = serde_json::to_vec(&game).unwrap();
    let mut restored: Game = serde_json::from_slice(&saved).unwrap();
    assert_eq!(penalties(&restored), [-6, -3, 0, -2, 0, -1]);
    d::peace_after_liberation(&mut restored, a, b);
    assert_eq!(
        restored.systems.diplomacy.weariness_by_war[&d::directed_key(a, b)],
        800
    );
    assert_eq!(
        restored.systems.diplomacy.weariness_by_war[&d::directed_key(a, c)],
        2000
    );
    assert_eq!(penalties(&restored), [-6, -3, 0, -2, 0, -1]);

    c6_sim::engine::transfer_city(&rules, &mut restored, cities[0], b).unwrap();
    assert_eq!(penalties(&restored), [0, -3, 0, -2, 0, -1]);

    restored.players.get_mut(a).unwrap().met.remove(&c);
    restored.players.get_mut(d).unwrap().alive = false;
    d::settle_war_weariness(&mut restored, a);
    assert_eq!(
        restored.systems.diplomacy.weariness_by_war[&d::directed_key(a, c)],
        2000
    );
    assert_eq!(
        restored.systems.diplomacy.weariness_by_war[&d::directed_key(a, d)],
        399
    );
    assert_eq!(penalties(&restored), [0, -3, -3, 0, 0, 0]);
}

fn border_expiry_fixture() -> (Ruleset, Game) {
    let (rules, mut game) = fixture();
    game.board = c6_sim::hex::Board::new(
        8,
        5,
        true,
        Plot {
            terrain: Terrain::Mountain,
            ..Plot::default()
        },
    );
    game.units = Default::default();
    game.cities = Default::default();
    game.districts = Default::default();
    game.world = Default::default();
    game.systems = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.capital = None;
        player.capital_identity = None;
        player
            .civics
            .extend([CivicId::EarlyEmpire, CivicId::CivilService]);
    }
    (rules, game)
}

fn border_plot(game: &mut Game, at: u32, owner: Option<PlayerId>, terrain: Terrain) {
    let tile = game.board.get_mut(PlotId(at)).unwrap();
    tile.owner = owner;
    tile.terrain = terrain;
}

fn border_unit(game: &mut Game, owner: PlayerId, at: u32, kind: UnitKind) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        plot: PlotId(at),
        kind,
        hp: 100,
        movement: c6_sim::MovementPoints::from_quarters(5),
        attacks_remaining: 1,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn accept_border_agreement(
    rules: &Ruleset,
    game: &mut Game,
    from: PlayerId,
    to: PlayerId,
    give: Terms,
    receive: Terms,
    duration: u32,
) {
    let offer = game.systems.diplomacy.offers.len() as u32;
    act(
        rules,
        game,
        from,
        Command::Propose {
            target: to,
            give,
            receive,
            duration,
        },
    );
    act(
        rules,
        game,
        to,
        Command::Respond {
            offer,
            accept: true,
        },
    );
}

fn open_borders_terms() -> Terms {
    Terms {
        open_borders: true,
        ..Terms::default()
    }
}

#[test]
fn war_declaration_relocates_surface_units_and_recalls_active_trade() {
    use c6_sim::{query, trade};

    let (rules, mut game) = border_expiry_fixture();
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    for plot in [8, 9, 10, 11] {
        border_plot(&mut game, plot, Some(defender), Terrain::Grassland);
    }
    border_plot(&mut game, 12, None, Terrain::Grassland);
    border_plot(&mut game, 15, None, Terrain::Grassland);
    border_plot(&mut game, 17, Some(attacker), Terrain::Grassland);
    border_plot(&mut game, 18, Some(attacker), Terrain::Grassland);
    let origin = city(&mut game, attacker, PlotId(18), 2);
    let destination = city(&mut game, defender, PlotId(10), 2);
    let warrior = border_unit(&mut game, attacker, 8, UnitKind::Warrior);
    let missionary = border_unit(&mut game, attacker, 11, UnitKind::Missionary);
    let spy = border_unit(&mut game, attacker, 10, UnitKind::Spy);
    let defender_unit = border_unit(&mut game, defender, 17, UnitKind::Warrior);
    let idle_trader = border_unit(&mut game, attacker, 11, UnitKind::Trader);
    let trader = border_unit(&mut game, attacker, 9, UnitKind::Trader);
    let route = game.trade_routes.insert(trade::TradeRoute {
        owner: attacker,
        origin,
        destination,
        trader,
        path: vec![PlotId(18), PlotId(9), PlotId(10)],
        path_domains: vec![],
        path_index: 1,
        returning: false,
        elapsed_turns: 1,
        started_turn: None,
    });
    let prepared = game.units.get_mut(warrior).unwrap();
    prepared.fortified = true;
    prepared.fortified_turns = 2;
    prepared.standing_order = StandingOrder::MoveTo {
        destination: PlotId(9),
        allow_attack: false,
    };
    let movement = prepared.movement;
    accept_border_agreement(
        &rules,
        &mut game,
        defender,
        attacker,
        open_borders_terms(),
        open_borders_terms(),
        30,
    );

    game.players.get_mut(attacker).unwrap().discovered =
        [PlotId(8), PlotId(12), PlotId(15), PlotId(18)].into();
    game.players.get_mut(defender).unwrap().discovered =
        [PlotId(12), PlotId(15), PlotId(17)].into();
    let rng = game.rng.clone();
    let events = d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: defender,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();

    assert!(
        events.iter().any(|event| event.contains("expelled")),
        "{events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| event == "Diplomatic action completed")
    );
    assert!(c6_sim::systems::is_at_war(&game, attacker, defender));
    assert!(!d::has_open_borders(&rules, &game, defender, attacker));
    let relocated = game.units.get(warrior).unwrap();
    assert_eq!(relocated.plot, PlotId(15));
    assert_eq!(relocated.movement, movement);
    assert_eq!(relocated.attacks_remaining, 1);
    assert!(relocated.needs_orders());
    assert!(!relocated.fortified);
    assert_eq!(relocated.fortified_turns, 0);
    assert_eq!(game.units.get(missionary).unwrap().plot, PlotId(11));
    assert_eq!(game.units.get(spy).unwrap().plot, PlotId(10));
    assert_eq!(game.units.get(defender_unit).unwrap().plot, PlotId(12));
    assert_eq!(game.units.get(idle_trader).unwrap().plot, PlotId(11));
    assert!(!game.trade_routes.contains(route));
    let returned = game.units.get(trader).unwrap();
    assert_eq!(returned.plot, PlotId(18));
    assert_eq!(returned.movement, c6_sim::MovementPoints::ZERO);
    assert_eq!(game.rng, rng);
    assert_eq!(game.board.distance(relocated.plot, PlotId(8)), Some(1));
    assert!(query::can_enter(&rules, &game, warrior, PlotId(8)));
}

#[test]
fn war_declaration_reports_a_blocked_landing_before_and_after_early_empire() {
    let (rules, mut game) = border_expiry_fixture();
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    for plot in [8, 9] {
        border_plot(&mut game, plot, Some(defender), Terrain::Coast);
    }
    border_plot(&mut game, 15, None, Terrain::Grassland);
    let galley = border_unit(&mut game, attacker, 8, UnitKind::Galley);
    let declaration = Command::DeclareWar {
        target: defender,
        casus_belli: CasusBelli::Surprise,
    };
    let mut early = game.clone();
    early
        .players
        .get_mut(defender)
        .unwrap()
        .civics
        .remove(&CivicId::EarlyEmpire);
    let events = d::apply_checked(&rules, &mut early, attacker, declaration.clone()).unwrap();
    assert!(events.iter().any(|event| event.contains("no legal tile")));
    assert_eq!(early.units.get(galley).unwrap().plot, PlotId(8));

    accept_border_agreement(
        &rules,
        &mut game,
        defender,
        attacker,
        open_borders_terms(),
        Terms::default(),
        30,
    );
    let events = d::apply_checked(&rules, &mut game, attacker, declaration).unwrap();
    assert_eq!(
        events,
        [
            "War declaration left no legal tile for a displaced unit",
            "Diplomatic action completed",
        ]
    );
    assert!(c6_sim::systems::is_at_war(&game, attacker, defender));
    assert_eq!(game.units.get(galley).unwrap().plot, PlotId(8));
}

fn stock_war_displacement_board(width: u32, height: u32) -> (Ruleset, Game) {
    let (rules, mut game) = border_expiry_fixture();
    game.turn = 1;
    game.world.turn_limit = 500;
    game.board = c6_sim::hex::Board::new(
        width,
        height,
        false,
        Plot {
            terrain: Terrain::Mountain,
            ..Plot::default()
        },
    );
    for (_, player) in game.players.iter_mut() {
        player.civics.remove(&CivicId::EarlyEmpire);
        player.known_cliff_edges = Default::default();
        player.known_plots = Default::default();
        player.discovered.clear();
        player.visible = Default::default();
    }
    (rules, game)
}

#[test]
fn stock_war_expulsion_prefers_a_revealed_same_area_landing() {
    let (rules, mut game) = stock_war_displacement_board(9, 5);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 20, None, Terrain::Grassland);
    border_plot(&mut game, 21, None, Terrain::Grassland);
    border_plot(&mut game, 22, Some(defender), Terrain::Grassland);
    border_plot(&mut game, 23, None, Terrain::Coast);
    border_plot(&mut game, 31, Some(defender), Terrain::Grassland);
    let horseman = border_unit(&mut game, attacker, 22, UnitKind::Horseman);
    let prepared = game.units.get_mut(horseman).unwrap();
    prepared.movement = c6_sim::MovementPoints::from_whole(3);
    prepared.movement_start = Some(c6_sim::MovementPoints::from_whole(4));
    prepared.standing_order = StandingOrder::Sleep;
    prepared.fortified = true;
    prepared.fortified_turns = 2;
    let player = game.players.get_mut(attacker).unwrap();
    player.technologies.insert(TechnologyId::Shipbuilding);
    player.discovered.extend([20, 22, 23, 31].map(PlotId));
    let declaration = Command::DeclareWar {
        target: defender,
        casus_belli: CasusBelli::Surprise,
    };
    let mut coast_only = game.clone();
    coast_only
        .players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .remove(&PlotId(20));
    d::apply_checked(&rules, &mut coast_only, attacker, declaration.clone()).unwrap();
    let embarked = coast_only.units.get(horseman).unwrap();
    assert_eq!(embarked.plot, PlotId(23));
    assert!(embarked.embarked);
    assert_eq!(embarked.movement, c6_sim::MovementPoints::from_whole(2));
    assert_eq!(
        embarked.movement_start,
        Some(c6_sim::MovementPoints::from_whole(4))
    );
    assert_eq!(embarked.standing_order, StandingOrder::None);
    assert!(!embarked.fortified);
    assert_eq!(embarked.fortified_turns, 0);
    assert_eq!(embarked.attacks_remaining, 1);

    d::apply_checked(&rules, &mut game, attacker, declaration).unwrap();
    let landed = game.units.get(horseman).unwrap();
    assert_eq!(landed.plot, PlotId(20));
    assert!(!landed.embarked);
    assert_eq!(landed.movement, c6_sim::MovementPoints::from_whole(3));
}

#[test]
fn stock_war_naval_expulsion_prefers_open_sea_over_a_nearer_lake() {
    let (rules, mut game) = stock_war_displacement_board(16, 5);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 35, Some(defender), Terrain::Grassland);
    city(&mut game, defender, PlotId(35), 1);
    border_plot(&mut game, 34, None, Terrain::Coast);
    for plot in 37..=46 {
        border_plot(&mut game, plot, None, Terrain::Coast);
    }
    border_plot(&mut game, 37, Some(defender), Terrain::Coast);
    border_plot(&mut game, 52, None, Terrain::Coast);
    let galley = border_unit(&mut game, attacker, 35, UnitKind::Galley);
    let declaration = Command::DeclareWar {
        target: defender,
        casus_belli: CasusBelli::Surprise,
    };

    let mut nearby_sea = game.clone();
    nearby_sea
        .players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([34, 35, 52].map(PlotId));
    d::apply_checked(&rules, &mut nearby_sea, attacker, declaration.clone()).unwrap();
    assert_eq!(nearby_sea.units.get(galley).unwrap().plot, PlotId(52));

    game.players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([34, 35, 39].map(PlotId));
    d::apply_checked(&rules, &mut game, attacker, declaration).unwrap();
    assert_eq!(game.units.get(galley).unwrap().plot, PlotId(34));
}

#[test]
fn stock_war_naval_expulsion_uses_native_ring_order_for_lake_fallback() {
    let (rules, mut game) = stock_war_displacement_board(9, 5);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 22, Some(defender), Terrain::Grassland);
    city(&mut game, defender, PlotId(22), 1);
    border_plot(&mut game, 12, None, Terrain::Coast);
    border_plot(&mut game, 31, None, Terrain::Coast);
    let galley = border_unit(&mut game, attacker, 22, UnitKind::Galley);
    game.players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([12, 22, 31].map(PlotId));

    d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: defender,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();
    assert_eq!(game.units.get(galley).unwrap().plot, PlotId(31));
}

#[test]
fn stock_war_expulsion_reveals_a_landing_for_the_next_owner_slot() {
    let (rules, mut game) = stock_war_displacement_board(14, 3);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    let (first_origin, first_landing, second_landing, second_origin) = (15, 17, 19, 22);
    for plot in [first_origin, 16, 18, second_origin] {
        border_plot(&mut game, plot, Some(defender), Terrain::Grassland);
    }
    for plot in [first_landing, second_landing] {
        border_plot(&mut game, plot, None, Terrain::Grassland);
    }
    let first = border_unit(&mut game, attacker, first_origin, UnitKind::Warrior);
    let second = border_unit(&mut game, attacker, second_origin, UnitKind::Warrior);
    let (first_landing, second_landing) = (PlotId(first_landing), PlotId(second_landing));
    game.board.get_mut(second_landing).unwrap().resource = Some(ResourceKind::Iron);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let player = game.players.get(attacker).unwrap();
    assert!(player.discovered.contains(&first_landing));
    assert!(!player.discovered.contains(&second_landing));

    d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: defender,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();

    assert_eq!(game.units.get(first).unwrap().plot, first_landing);
    assert_eq!(game.units.get(second).unwrap().plot, second_landing);
    let player = game.players.get(attacker).unwrap();
    assert!(player.discovered.contains(&second_landing));
    let remembered = &player.known_plots[&second_landing];
    assert_eq!(remembered.terrain, Terrain::Grassland);
    assert_eq!(remembered.resource, None);
}

#[test]
fn stock_war_expulsion_keeps_partial_escort_placement_and_the_link() {
    use c6_sim::tactics;

    let (rules, mut game) = stock_war_displacement_board(8, 3);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 11, None, Terrain::Grassland);
    border_plot(&mut game, 12, Some(defender), Terrain::Grassland);
    let warrior = border_unit(&mut game, attacker, 12, UnitKind::Warrior);
    let builder = border_unit(&mut game, attacker, 12, UnitKind::Builder);
    border_unit(&mut game, attacker, 11, UnitKind::Warrior);
    tactics::apply(
        &rules,
        &mut game,
        attacker,
        tactics::Command::LinkEscortFrom {
            unit: builder,
            target: warrior,
        },
    );
    assert_eq!(tactics::escort_members(&game, warrior), [builder, warrior]);
    let waiting = game.units.get_mut(warrior).unwrap();
    waiting.standing_order = StandingOrder::Fortify;
    waiting.fortified = true;
    waiting.fortified_turns = 2;
    game.units.get_mut(builder).unwrap().standing_order = StandingOrder::Sleep;
    game.players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([11, 12].map(PlotId));

    d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: defender,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();

    let waiting = game.units.get(warrior).unwrap();
    assert_eq!(waiting.plot, PlotId(12));
    assert_eq!(waiting.standing_order, StandingOrder::None);
    assert!(waiting.fortified);
    assert_eq!(waiting.fortified_turns, 2);
    let moved = game.units.get(builder).unwrap();
    assert_eq!(moved.plot, PlotId(11));
    assert_eq!(moved.standing_order, StandingOrder::Sleep);
    assert_eq!(tactics::escort_members(&game, warrior), [builder, warrior]);
    tactics::validate_state(&rules, &game).unwrap();
}

#[test]
fn stock_war_expulsion_resets_fortification_for_an_escort_member_already_at_the_landing() {
    use c6_sim::tactics;

    let (rules, mut game) = stock_war_displacement_board(8, 3);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 11, None, Terrain::Grassland);
    border_plot(&mut game, 12, Some(defender), Terrain::Grassland);
    let warrior = border_unit(&mut game, attacker, 12, UnitKind::Warrior);
    let builder = border_unit(&mut game, attacker, 12, UnitKind::Builder);
    tactics::apply(
        &rules,
        &mut game,
        attacker,
        tactics::Command::LinkEscort {
            military: warrior,
            civilian: builder,
        },
    );
    let stationed = game.units.get_mut(warrior).unwrap();
    stationed.plot = PlotId(11);
    stationed.standing_order = StandingOrder::Fortify;
    stationed.fortified = true;
    stationed.fortified_turns = 2;
    game.players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([11, 12].map(PlotId));

    let events = d::apply_checked(
        &rules,
        &mut game,
        attacker,
        Command::DeclareWar {
            target: defender,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();

    let stationed = game.units.get(warrior).unwrap();
    assert_eq!(stationed.plot, PlotId(11));
    assert_eq!(stationed.standing_order, StandingOrder::Fortify);
    assert!(!stationed.fortified);
    assert_eq!(stationed.fortified_turns, 0);
    assert_eq!(game.units.get(builder).unwrap().plot, PlotId(11));
    assert_eq!(tactics::escort_members(&game, builder), [warrior, builder]);
    assert_eq!(
        events
            .iter()
            .filter(|event| event.as_str() == "A unit was expelled after a war declaration")
            .count(),
        1
    );
}

#[test]
fn stock_war_expulsion_applies_landing_improvement_fortification() {
    let (rules, mut game) = stock_war_displacement_board(8, 3);
    let (attacker, defender) = (PlayerId(0), PlayerId(1));
    let landing = PlotId(11);
    let origin = PlotId(12);
    border_plot(&mut game, landing.0, None, Terrain::Grassland);
    border_plot(&mut game, origin.0, Some(defender), Terrain::Grassland);
    let warrior = border_unit(&mut game, attacker, origin.0, UnitKind::Warrior);
    game.units.get_mut(warrior).unwrap().fortified_turns = 1;
    game.players
        .get_mut(attacker)
        .unwrap()
        .discovered
        .extend([landing, origin]);

    for (pillaged, expected) in [(false, 2), (true, 0)] {
        let mut game = game.clone();
        game.board.get_mut(landing).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::Fort,
            pillaged,
        });
        d::apply_checked(
            &rules,
            &mut game,
            attacker,
            Command::DeclareWar {
                target: defender,
                casus_belli: CasusBelli::Surprise,
            },
        )
        .unwrap();
        let unit = game.units.get(warrior).unwrap();
        assert_eq!(unit.plot, landing);
        assert_eq!(unit.fortified_turns, expected, "pillaged = {pillaged}");
    }
}

fn team_war_fixture() -> (Ruleset, Game, [PlayerId; 2], [PlayerId; 2]) {
    let (rules, mut game) = stock_war_displacement_board(9, 5);
    let mut template = game.players.get(PlayerId(0)).unwrap().clone();
    template.met.clear();
    let source = [PlayerId(1), game.players.insert(template.clone())];
    let target = [PlayerId(0), game.players.insert(template)];
    for (team, members) in [(8, source), (4, target)] {
        for member in members {
            let player = game.players.get_mut(member).unwrap();
            player.team = Some(team);
            player.met.clear();
        }
    }
    game.players
        .get_mut(source[1])
        .unwrap()
        .met
        .insert(target[1]);
    game.players
        .get_mut(target[1])
        .unwrap()
        .met
        .insert(source[1]);
    (rules, game, source, target)
}

#[test]
fn stock_team_war_replays_each_living_cross_team_pair_in_order() {
    use c6_sim::engine::GameEvent;

    let (rules, mut game, [source_mate, actor], [target_mate, target]) = team_war_fixture();
    let mut dead_source = game.players.get(actor).unwrap().clone();
    dead_source.alive = false;
    let dead_source = game.players.insert(dead_source);
    let mut dead_target = game.players.get(target).unwrap().clone();
    dead_target.alive = false;
    let dead_target = game.players.insert(dead_target);
    let mut unaffiliated = game.players.get(target).unwrap().clone();
    unaffiliated.team = None;
    let unaffiliated = game.players.insert(unaffiliated);

    let repeat = Diplomacy::key(actor, target_mate);
    game.diplomacy.relation_mut(actor, target_mate).at_war = true;
    game.systems.diplomacy.wars.insert(
        repeat,
        d::War {
            aggressor: target_mate,
            started: 0,
            casus_belli: CasusBelli::Surprise,
            kind: d::WarKind::DefensivePact,
        },
    );
    game.diplomacy.relation_mut(source_mate, target).peace_until = 40;

    act(&rules, &mut game, actor, Command::Denounce { target });
    game.turn = 6;
    d::apply_checked(
        &rules,
        &mut game,
        actor,
        Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Formal,
        },
    )
    .unwrap();

    let expected = [
        (source_mate, target_mate),
        (source_mate, target),
        (actor, target_mate),
        (actor, target),
    ];
    let declarations: Vec<_> = game
        .flow
        .pending_events
        .iter()
        .filter_map(|event| match event {
            GameEvent::WarDeclared { actor, target } => Some((*actor, *target)),
            _ => None,
        })
        .collect();
    assert_eq!(declarations, expected);
    assert_eq!(game.systems.diplomacy.wars.len(), expected.len());
    let war_grievances: Vec<_> = game
        .systems
        .diplomacy
        .grievances
        .iter()
        .filter(|grievance| grievance.reason == "war declaration")
        .map(|grievance| (grievance.offender, grievance.victim, grievance.remaining))
        .collect();
    assert_eq!(
        war_grievances,
        expected.map(|(source, target)| (source, target, 100))
    );
    for (source, target) in expected {
        assert!(c6_sim::systems::is_at_war(&game, source, target));
        assert!(game.players.get(source).unwrap().met.contains(&target));
        assert!(game.players.get(target).unwrap().met.contains(&source));
        let war = &game.systems.diplomacy.wars[&Diplomacy::key(source, target)];
        assert_eq!(war.aggressor, source);
        assert_eq!(war.started, game.turn);
        assert_eq!(war.casus_belli, CasusBelli::Formal);
        assert_eq!(war.kind, d::WarKind::CasusBelli);
    }
    for (a, b) in [
        (actor, source_mate),
        (target, target_mate),
        (dead_source, target),
        (actor, dead_target),
        (actor, unaffiliated),
        (actor, PlayerId(2)),
    ] {
        assert!(!c6_sim::systems::is_at_war(&game, a, b));
    }
}

#[test]
fn stock_team_war_relocates_between_pair_updates() {
    let (rules, mut game, [source_mate, actor], [target_mate, target]) = team_war_fixture();
    game.diplomacy.relation_mut(actor, target_mate).at_war = true;
    for (plot, owner) in [
        (10, Some(target_mate)),
        (11, Some(target)),
        (12, None),
        (19, Some(source_mate)),
        (34, Some(actor)),
        (35, None),
    ] {
        border_plot(&mut game, plot, owner, Terrain::Grassland);
    }
    let outgoing = border_unit(&mut game, source_mate, 10, UnitKind::Warrior);
    // This unit takes the first unit's vacated plot before the next war pair.
    let returning = border_unit(&mut game, target_mate, 19, UnitKind::Warrior);
    let incoming = border_unit(&mut game, target_mate, 34, UnitKind::Warrior);
    for (player, plots) in [
        (source_mate, [10, 11, 12].as_slice()),
        (target_mate, &[10, 19, 34, 35]),
    ] {
        game.players
            .get_mut(player)
            .unwrap()
            .discovered
            .extend(plots.iter().copied().map(PlotId));
    }

    let events = d::apply_checked(
        &rules,
        &mut game,
        actor,
        Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();

    assert_eq!(game.units.get(outgoing).unwrap().plot, PlotId(12));
    assert_eq!(game.units.get(returning).unwrap().plot, PlotId(10));
    assert_eq!(game.units.get(incoming).unwrap().plot, PlotId(35));
    assert_eq!(
        events
            .iter()
            .filter(|event| event.as_str() == "A unit was expelled after a war declaration")
            .count(),
        4
    );
}

fn establish_team_war_suzerain(
    rules: &Ruleset,
    game: &mut Game,
    suzerain: PlayerId,
    city_state: PlayerId,
    other_majors: [PlayerId; 3],
) {
    game.players.get_mut(city_state).unwrap().team = Some(city_state.0 + 32);
    for player in [suzerain].into_iter().chain(other_majors) {
        game.players.get_mut(player).unwrap().met.insert(city_state);
        d::on_players_met(rules, game, player, city_state);
    }
    d::grant_envoys(rules, game, suzerain, city_state, 2);
    assert_eq!(d::suzerain(game, city_state), Some(suzerain));
}

#[test]
fn stock_team_war_replays_both_first_contact_suzerain_declarations() {
    use c6_sim::engine::GameEvent;

    let (rules, mut game) = stock_war_displacement_board(9, 5);
    let [suzerain, enemy, city_state] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    for id in [suzerain, enemy, city_state] {
        game.players.get_mut(id).unwrap().team = Some(id.0);
    }
    game.players.get_mut(city_state).unwrap().met.remove(&enemy);
    game.players.get_mut(enemy).unwrap().met.remove(&city_state);
    d::on_players_met(&rules, &mut game, suzerain, city_state);
    d::grant_envoys(&rules, &mut game, suzerain, city_state, 2);
    assert_eq!(d::suzerain(&game, city_state), Some(suzerain));

    let declaration = Command::DeclareWar {
        target: enemy,
        casus_belli: CasusBelli::Surprise,
    };
    let declarations = |game: &Game| {
        game.flow
            .pending_events
            .iter()
            .filter_map(|event| match event {
                GameEvent::WarDeclared { actor, target } => Some((*actor, *target)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    let mut standalone = game.clone();
    act(&rules, &mut standalone, suzerain, declaration.clone());
    assert_eq!(
        declarations(&standalone),
        [
            (city_state, enemy),
            (city_state, enemy),
            (city_state, enemy),
            (suzerain, enemy),
        ]
    );
    assert!(
        standalone
            .players
            .get(enemy)
            .unwrap()
            .met
            .contains(&city_state)
    );
    assert!(
        standalone
            .players
            .get(city_state)
            .unwrap()
            .met
            .contains(&enemy)
    );
    let key = Diplomacy::key(city_state, enemy);
    let war = &standalone.systems.diplomacy.wars[&key];
    assert_eq!(war.aggressor, city_state);
    assert_eq!(war.kind, d::WarKind::Suzerain);
    assert_eq!(standalone.systems.diplomacy.aligned_wars[&key], suzerain);

    let mut enemy_teammate = game.players.get(enemy).unwrap().clone();
    enemy_teammate.met.clear();
    let enemy_teammate = game.players.insert(enemy_teammate);
    act(&rules, &mut game, suzerain, declaration);
    assert_eq!(
        declarations(&game),
        [
            (city_state, enemy),
            // This forced pair first meets before the Suzerain fights the teammate.
            (city_state, enemy_teammate),
            (city_state, enemy),
            (city_state, enemy_teammate),
            (city_state, enemy),
            (city_state, enemy_teammate),
            (suzerain, enemy),
            (city_state, enemy),
            (city_state, enemy_teammate),
            (suzerain, enemy_teammate),
        ]
    );
    assert!(
        game.players
            .get(enemy_teammate)
            .unwrap()
            .met
            .contains(&city_state)
    );
    assert!(
        game.players
            .get(city_state)
            .unwrap()
            .met
            .contains(&enemy_teammate)
    );
    assert!(c6_sim::systems::is_at_war(
        &game,
        city_state,
        enemy_teammate
    ));
}

#[test]
fn stock_team_war_repeats_nested_suzerain_wars_between_opposing_city_states() {
    use c6_sim::engine::GameEvent;

    let (rules, mut game, [source_mate, actor], [target_mate, target]) = team_war_fixture();
    let source_city_state = PlayerId(2);
    let mut city_state = game.players.get(source_city_state).unwrap().clone();
    city_state.met.clear();
    let target_city_state = game.players.insert(city_state);
    establish_team_war_suzerain(
        &rules,
        &mut game,
        source_mate,
        source_city_state,
        [actor, target_mate, target],
    );
    establish_team_war_suzerain(
        &rules,
        &mut game,
        target_mate,
        target_city_state,
        [actor, source_mate, target],
    );

    act(
        &rules,
        &mut game,
        actor,
        Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Surprise,
        },
    );

    let declarations: Vec<_> = game
        .flow
        .pending_events
        .iter()
        .filter_map(|event| match event {
            GameEvent::WarDeclared { actor, target } => Some((*actor, *target)),
            _ => None,
        })
        .collect();
    assert_eq!(
        declarations,
        [
            (target_city_state, source_city_state),
            (source_city_state, target_mate),
            (source_city_state, target),
            (source_city_state, target_city_state),
            (target_city_state, source_mate),
            (target_city_state, actor),
            (source_mate, target_mate),
            (target_city_state, source_city_state),
            (source_city_state, target_mate),
            (source_city_state, target),
            (source_mate, target),
            (source_city_state, target_city_state),
            (target_city_state, source_mate),
            (target_city_state, actor),
            (actor, target_mate),
            (actor, target),
        ]
    );
    let key = Diplomacy::key(source_city_state, target_city_state);
    let war = &game.systems.diplomacy.wars[&key];
    assert!(c6_sim::systems::is_at_war(
        &game,
        source_city_state,
        target_city_state
    ));
    assert_eq!(war.kind, d::WarKind::Suzerain);
    assert_eq!(war.aggressor, source_city_state);
    assert_eq!(game.systems.diplomacy.aligned_wars[&key], source_mate);
}

#[test]
fn stock_team_war_is_unavailable_while_another_cross_team_pair_is_friendly() {
    use c6_sim::systems::SystemCommand;

    let (rules, mut game, [source_mate, actor], [target_mate, target]) = team_war_fixture();
    game.active_player = actor;
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    configuration_fixture::repair(&mut sim, actor);
    let declaration = Command::DeclareWar {
        target,
        casus_belli: CasusBelli::Surprise,
    };
    let order = c6_sim::Command::System(SystemCommand::Diplomacy(declaration.clone()));
    let check = |sim: &Simulator, available: bool| {
        let view = sim.player_view().unwrap();
        assert_eq!(
            view.diplomatic_availability(&declaration),
            available.then_some(Availability::Known)
        );
        assert_eq!(view.allows(&order).unwrap(), available);
        assert_eq!(
            view.diplomatic_scope_options(d::DecisionScope::Relationship(target))
                .iter()
                .any(|family| family.choices.contains(&order)),
            available
        );
        assert_eq!(
            d::validate(&sim.rules, &sim.game, actor, &declaration).is_ok(),
            available
        );
    };
    check(&sim, true);
    sim.game
        .diplomacy
        .relation_mut(source_mate, target_mate)
        .friendship = true;
    check(&sim, false);
    assert!(
        d::apply_checked(&sim.rules, &mut sim.game, actor, declaration.clone())
            .unwrap_err()
            .contains("Declared Friendship or Alliance")
    );
    assert!(sim.game.systems.diplomacy.wars.is_empty());
    sim.game
        .diplomacy
        .relation_mut(source_mate, target_mate)
        .friendship = false;
    sim.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(source_mate, target_mate),
        d::Alliance {
            a: source_mate,
            b: target_mate,
            kind: d::AllianceKind::Economic,
            experience: 0,
            until: sim.game.turn + 5,
            boost_elapsed: 0,
        },
    );
    check(&sim, false);
    sim.game.players.get_mut(target_mate).unwrap().alive = false;
    check(&sim, true);
}

#[test]
fn stock_team_war_with_either_selected_seat_unassigned_stays_bilateral() {
    let (rules, mut game, [source_mate, actor], [target_mate, target]) = team_war_fixture();
    game.diplomacy
        .relation_mut(source_mate, target_mate)
        .friendship = true;
    for unassigned in [actor, target] {
        let mut game = game.clone();
        game.players.get_mut(unassigned).unwrap().team = None;

        d::apply_checked(
            &rules,
            &mut game,
            actor,
            Command::DeclareWar {
                target,
                casus_belli: CasusBelli::Surprise,
            },
        )
        .unwrap();

        assert!(c6_sim::systems::is_at_war(&game, actor, target));
        assert!(!c6_sim::systems::is_at_war(&game, source_mate, target));
        assert!(!c6_sim::systems::is_at_war(&game, actor, target_mate));
        assert_eq!(game.systems.diplomacy.wars.len(), 1);
    }
}

#[test]
fn team_war_skips_defeated_team_members() {
    let (rules, mut game, [source_mate, actor], [target_mate, target]) = team_war_fixture();
    game.players.get_mut(source_mate).unwrap().alive = false;

    d::apply_checked(
        &rules,
        &mut game,
        actor,
        Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();

    assert!(c6_sim::systems::is_at_war(&game, actor, target));
    assert!(!c6_sim::systems::is_at_war(&game, source_mate, target));
    assert!(c6_sim::systems::is_at_war(&game, actor, target_mate));
    assert!(!c6_sim::systems::is_at_war(&game, source_mate, target_mate));
    assert_eq!(game.systems.diplomacy.wars.len(), 2);
}

#[test]
fn accepted_joint_war_expels_only_newly_declaring_partners() {
    let (rules, mut game) = border_expiry_fixture();
    let (first, second, defender) = (PlayerId(0), PlayerId(1), PlayerId(2));
    game.players.get_mut(defender).unwrap().kind = PlayerKind::Major;
    let next_defender = game
        .players
        .insert(game.players.get(defender).unwrap().clone());
    border_plot(&mut game, 0, Some(next_defender), Terrain::Grassland);
    for plot in [8, 9] {
        border_plot(&mut game, plot, Some(defender), Terrain::Grassland);
    }
    for plot in [15, 17] {
        border_plot(&mut game, plot, None, Terrain::Grassland);
    }
    let first_unit = border_unit(&mut game, first, 8, UnitKind::Warrior);
    let second_unit = border_unit(&mut game, second, 9, UnitKind::Warrior);
    for partner in [first, second] {
        let player = game.players.get_mut(partner).unwrap();
        player.civics.insert(CivicId::ForeignTrade);
        player.met.insert(next_defender);
        accept_border_agreement(
            &rules,
            &mut game,
            defender,
            partner,
            open_borders_terms(),
            Terms::default(),
            30,
        );
    }
    act(
        &rules,
        &mut game,
        first,
        Command::Denounce { target: defender },
    );
    act(
        &rules,
        &mut game,
        first,
        Command::Denounce {
            target: next_defender,
        },
    );
    game.turn = 5;

    for second_at_war in [false, true] {
        let mut game = game.clone();
        if second_at_war {
            game.diplomacy.relation_mut(second, defender).at_war = true;
        }
        let terms = Terms {
            joint_wars: vec![defender, next_defender],
            ..Terms::default()
        };
        let offer = game.systems.diplomacy.offers.len() as u32;
        act(
            &rules,
            &mut game,
            first,
            Command::Propose {
                target: second,
                give: terms.clone(),
                receive: terms,
                duration: 30,
            },
        );
        assert_eq!(game.units.get(first_unit).unwrap().plot, PlotId(8));
        assert_eq!(game.units.get(second_unit).unwrap().plot, PlotId(9));
        let events = d::apply_checked(
            &rules,
            &mut game,
            second,
            Command::Respond {
                offer,
                accept: true,
            },
        )
        .unwrap();

        assert_eq!(
            events
                .iter()
                .filter(|&event| event == "A unit was expelled after a war declaration")
                .count(),
            if second_at_war { 1 } else { 2 }
        );
        assert_eq!(game.units.get(first_unit).unwrap().plot, PlotId(15));
        let second_plot = if second_at_war { PlotId(9) } else { PlotId(17) };
        assert_eq!(game.units.get(second_unit).unwrap().plot, second_plot);
        assert!(c6_sim::systems::is_at_war(&game, first, defender));
        assert!(c6_sim::systems::is_at_war(&game, second, defender));
        assert!(c6_sim::systems::is_at_war(&game, first, next_defender));
        assert!(c6_sim::systems::is_at_war(&game, second, next_defender));
    }
}

#[test]
fn early_empire_completion_enforces_the_researchers_borders_before_the_next_decision() {
    use c6_sim::{
        engine::{Command as EngineCommand, Error as EngineError, ResolutionPhase, Simulator},
        query,
        research::{self, ResearchKind},
    };
    use std::sync::Arc;

    let rules = Arc::new(stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let (owner, visitor, enemy) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let mut sim = Simulator::new(rules, game).unwrap();
    let found = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|command| matches!(command, EngineCommand::FoundCity { .. }))
        .unwrap();
    sim.execute(owner, found).unwrap();
    let city = sim.game.players.get(owner).unwrap().capital.unwrap();
    let capital = sim.game.cities.get(city).unwrap();
    let mut outskirts = capital
        .territory
        .iter()
        .copied()
        .filter(|&plot| plot != capital.plot);
    let inside = outskirts.next().unwrap();
    let religious_plot = outskirts.next().unwrap();
    let enemy_plot = outskirts.next().unwrap();
    let outside = sim
        .game
        .board
        .neighbors(inside)
        .into_iter()
        .find(|&plot| {
            sim.game.board.get(plot).unwrap().owner.is_none()
                && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    for plot in [inside, religious_plot, enemy_plot, outside] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.hills = false;
    }
    let warrior = border_unit(&mut sim.game, visitor, inside.0, UnitKind::Warrior);
    let missionary = border_unit(
        &mut sim.game,
        visitor,
        religious_plot.0,
        UnitKind::Missionary,
    );
    let invader = border_unit(&mut sim.game, enemy, enemy_plot.0, UnitKind::Warrior);
    sim.game.diplomacy.relation_mut(owner, enemy).at_war = true;
    let player = sim.game.players.get_mut(owner).unwrap();
    for civic in [CivicId::CodeOfLaws, CivicId::ForeignTrade] {
        player.civics.insert(civic);
        player.civic_research.investments.remove(&civic.into());
    }
    let cost = research::remaining_cost(
        &sim.rules,
        &sim.game,
        owner,
        ResearchKind::Civic,
        &ResearchKey::Civic(CivicId::EarlyEmpire),
    )
    .unwrap();
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .civic_research
        .investments
        .insert(ResearchKey::Civic(CivicId::EarlyEmpire), cost - 1);
    for command in [
        EngineCommand::SetPolicies {
            policies: vec![PolicyKind::Discipline, PolicyKind::UrbanPlanning],
        },
        EngineCommand::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
        EngineCommand::ChooseCivic {
            civic: CivicId::EarlyEmpire,
        },
        EngineCommand::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    ] {
        sim.execute(owner, command).unwrap();
    }
    assert!(query::can_enter(&sim.rules, &sim.game, warrior, inside));
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, inside);
    let report = sim.execute(owner, EngineCommand::EndTurn).unwrap();
    assert_eq!(report.next_player, Some(visitor));
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, inside);

    for actor in [visitor, enemy] {
        assert_eq!(sim.game.active_player, actor);
        sim.execute(
            actor,
            EngineCommand::ChooseResearch {
                technology: TechnologyId::Pottery,
            },
        )
        .unwrap();
        if actor == visitor {
            sim.execute(actor, EngineCommand::EndTurn).unwrap();
        }
    }
    // The new round can draw from the RNG. Compare the same activation with
    // the visitor's Warrior already outside the borders.
    let mut control_game = sim.game.clone();
    control_game.units.get_mut(warrior).unwrap().plot = outside;
    let mut control = Simulator::new(sim.rules.clone(), control_game).unwrap();
    let finish_round = |sim: &mut Simulator| {
        let next = sim.execute(enemy, EngineCommand::EndTurn).unwrap();
        let free_cities = next.next_player.unwrap();
        assert_eq!(
            sim.game.players.get(free_cities).unwrap().kind,
            PlayerKind::FreeCities
        );
        sim.execute(free_cities, EngineCommand::EndTurn).unwrap()
    };
    let control_report = finish_round(&mut control);
    let report = finish_round(&mut sim);
    assert_eq!(report.next_player, Some(owner));
    let completed = report
        .events
        .iter()
        .position(|event| event == "Completed civic early_empire")
        .unwrap();
    assert!(
        report.events[completed + 1..]
            .iter()
            .any(|event| event == "A unit was expelled after Early Empire closed the borders")
    );
    assert!(
        control_report
            .events
            .iter()
            .all(|event| event != "A unit was expelled after Early Empire closed the borders")
    );
    assert_eq!(sim.game.rng, control.game.rng);
    assert_eq!(sim.game.units.get(missionary).unwrap().plot, religious_plot);
    assert_eq!(sim.game.units.get(invader).unwrap().plot, enemy_plot);
    assert_eq!(sim.player_view().unwrap().player(), owner);
    assert_eq!(sim.game.flow.phase, ResolutionPhase::Decisions);
    assert!(sim.game.flow.pending_events.is_empty());
    let position = sim.game.units.get(warrior).unwrap().plot;
    assert_eq!(sim.game.board.distance(position, inside), Some(1));
    assert_ne!(sim.game.board.get(position).unwrap().owner, Some(owner));

    sim.execute(
        owner,
        EngineCommand::ChooseCivic {
            civic: CivicId::Craftsmanship,
        },
    )
    .unwrap();
    let report = sim.execute(owner, EngineCommand::EndTurn).unwrap();
    assert_eq!(report.next_player, Some(visitor));
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), visitor);
    assert!(!view.known_player(owner).unwrap().open_borders);
    assert!(d::has_open_borders(&sim.rules, &sim.game, visitor, owner));
    assert_eq!(view.owned_unit(warrior).unwrap().plot, position);
    let reentry = EngineCommand::MoveUnit {
        unit: warrior,
        to: inside,
    };
    assert!(!view.move_unit_destinations(warrior).contains(&inside));
    assert!(!view.allows(&reentry).unwrap());
    assert!(matches!(
        sim.validate(visitor, &reentry),
        Err(EngineError::Invalid(reason)) if reason == "destination is impassable, closed, or occupied"
    ));
}

#[test]
fn stock_open_borders_expiry_uses_revealed_axial_landings_after_settlement() {
    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    let outsider = PlayerId(2);
    game.players.get_mut(outsider).unwrap().kind = PlayerKind::Major;
    let giver = game
        .players
        .insert(game.players.get(owner).unwrap().clone());
    game.players.get_mut(outsider).unwrap().met.insert(giver);
    border_plot(&mut game, 8, Some(owner), Terrain::Grassland);
    border_plot(&mut game, 9, Some(visitor), Terrain::Grassland);
    for at in [0, 15] {
        border_plot(&mut game, at, None, Terrain::Grassland);
    }
    let unit = border_unit(&mut game, visitor, 8, UnitKind::Warrior);
    let reverse = border_unit(&mut game, owner, 9, UnitKind::Warrior);
    let missionary = border_unit(&mut game, visitor, 8, UnitKind::Missionary);
    game.players.get_mut(visitor).unwrap().discovered = [PlotId(0), PlotId(15)].into();
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        30,
    );
    game.turn = 1;
    accept_border_agreement(
        &rules,
        &mut game,
        visitor,
        owner,
        open_borders_terms(),
        Terms::default(),
        30,
    );
    game.turn = 30;
    d::on_round(&rules, &mut game);
    assert!(d::has_open_borders(&rules, &game, owner, visitor));
    assert_eq!(game.units.get(unit).unwrap().plot, PlotId(8));

    let rng = game.rng.clone();
    let events = enact_gift_for_open_borders_settlement(&rules, &mut game, giver, outsider);
    assert!(
        events
            .iter()
            .any(|event| event == "A unit was expelled after Open Borders expired")
    );
    assert!(!d::has_open_borders(&rules, &game, owner, visitor));
    assert!(d::has_open_borders(&rules, &game, visitor, owner));
    assert_eq!(game.units.get(unit).unwrap().plot, PlotId(15));
    assert_eq!(game.units.get(reverse).unwrap().plot, PlotId(9));
    assert_eq!(game.units.get(missionary).unwrap().plot, PlotId(8));
    assert_eq!(game.rng, rng);
}

#[test]
fn stock_open_borders_expiry_defers_until_the_last_directional_grant() {
    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 8, Some(owner), Terrain::Grassland);
    border_plot(&mut game, 15, None, Terrain::Grassland);
    let unit = border_unit(&mut game, visitor, 8, UnitKind::Warrior);
    game.players.get_mut(visitor).unwrap().discovered = [PlotId(15)].into();
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        30,
    );
    // The policy command rejects a redundant grant. Retain the older deal
    // while arranging a fixture with two references to the same access.
    let older = std::mem::take(&mut game.systems.diplomacy.treaties);
    game.turn = 1;
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        30,
    );
    game.systems.diplomacy.treaties.splice(..0, older);

    game.turn = 30;
    let events = enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    assert!(events.iter().all(|event| !event.contains("expelled")));
    assert!(d::has_open_borders(&rules, &game, owner, visitor));
    assert_eq!(game.units.get(unit).unwrap().plot, PlotId(8));

    game.turn = 31;
    let mut at_war = game.clone();
    at_war.world.turn_limit = 500;
    at_war.diplomacy.relation_mut(owner, visitor).at_war = true;
    let mut allied = game.clone();
    allied.diplomacy.relation_mut(owner, visitor).alliance = true;
    let events = enact_gift_for_open_borders_settlement(&rules, &mut allied, owner, visitor);
    assert!(events.iter().all(|event| !event.contains("expelled")));
    assert!(d::has_open_borders(&rules, &allied, owner, visitor));
    assert_eq!(allied.units.get(unit).unwrap().plot, PlotId(8));

    let mut teammates = game.clone();
    for id in [owner, visitor] {
        teammates.players.get_mut(id).unwrap().team = Some(0);
    }
    let events = enact_gift_for_open_borders_settlement(&rules, &mut teammates, owner, visitor);
    assert!(events.iter().all(|event| !event.contains("expelled")));
    assert!(teammates.systems.diplomacy.treaties.is_empty());
    assert_eq!(teammates.units.get(unit).unwrap().plot, PlotId(8));

    let mut early = game.clone();
    early
        .players
        .get_mut(owner)
        .unwrap()
        .civics
        .remove(&CivicId::EarlyEmpire);
    enact_gift_for_open_borders_settlement(&rules, &mut early, owner, visitor);
    assert_eq!(early.units.get(unit).unwrap().plot, PlotId(15));

    let events = enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    assert!(
        events
            .iter()
            .any(|event| event == "A unit was expelled after Open Borders expired")
    );
    assert!(!d::has_open_borders(&rules, &game, owner, visitor));
    assert_eq!(game.units.get(unit).unwrap().plot, PlotId(15));

    for (side, at) in [(owner, 17), (visitor, 28)] {
        border_plot(&mut at_war, at, Some(side), Terrain::Grassland);
        border_unit(&mut at_war, side, at, UnitKind::Settler);
    }
    for (_, player) in at_war.players.iter_mut() {
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
    }
    let mut sim = Simulator::new(Arc::new(rules), at_war).unwrap();
    owner_activation::next_activation(&mut sim, owner);
    assert!(sim.game.systems.diplomacy.treaties.is_empty());
    assert_eq!(sim.game.units.get(unit).unwrap().plot, PlotId(8));

    // With overlapping grants from two owners, each expiry settles units in
    // grant order and chooses the landing available at that point.
    let (rules, mut base) = border_expiry_fixture();
    let (first_owner, visitor, second_owner) = (PlayerId(0), PlayerId(1), PlayerId(2));
    base.players.get_mut(second_owner).unwrap().kind = PlayerKind::Major;
    for (plot, owner) in [
        (8, Some(first_owner)),
        (15, Some(second_owner)),
        (0, None),
        (14, None),
    ] {
        border_plot(&mut base, plot, owner, Terrain::Grassland);
    }
    let unit = border_unit(&mut base, visitor, 8, UnitKind::Warrior);
    base.players.get_mut(visitor).unwrap().discovered = [PlotId(0), PlotId(14), PlotId(15)].into();
    for (grantors, expected_plot, expected_expulsions) in [
        ([first_owner, second_owner], PlotId(14), 2),
        ([second_owner, first_owner], PlotId(0), 1),
    ] {
        let mut game = base.clone();
        for owner in grantors {
            accept_border_agreement(
                &rules,
                &mut game,
                owner,
                visitor,
                open_borders_terms(),
                Terms::default(),
                30,
            );
        }
        game.turn = 30;
        let events =
            enact_gift_for_open_borders_settlement(&rules, &mut game, first_owner, visitor);
        assert_eq!(game.units.get(unit).unwrap().plot, expected_plot);
        assert_eq!(
            events
                .iter()
                .filter(|&event| event == "A unit was expelled after Open Borders expired")
                .count(),
            expected_expulsions
        );
    }
}

fn enact_gift_for_open_borders_settlement(
    rules: &Ruleset,
    game: &mut Game,
    from: PlayerId,
    to: PlayerId,
) -> Vec<String> {
    let offer = game.systems.diplomacy.offers.len() as u32;
    act(
        rules,
        game,
        from,
        Command::Propose {
            target: to,
            give: Terms {
                gold: 100,
                ..Terms::default()
            },
            receive: Terms::default(),
            duration: 30,
        },
    );
    d::apply_checked(
        rules,
        game,
        to,
        Command::Respond {
            offer,
            accept: true,
        },
    )
    .unwrap()
}

#[test]
fn open_borders_expiry_is_directional_with_wrapped_stable_landing_slots() {
    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    for at in [8, 16] {
        border_plot(&mut game, at, Some(owner), Terrain::Grassland);
    }
    border_plot(&mut game, 17, Some(visitor), Terrain::Grassland);
    for at in [13, 15, 31] {
        border_plot(&mut game, at, None, Terrain::Grassland);
    }
    let first = border_unit(&mut game, visitor, 8, UnitKind::Warrior);
    let second = border_unit(&mut game, visitor, 16, UnitKind::Warrior);
    let reverse = border_unit(&mut game, owner, 17, UnitKind::Warrior);
    let missionary = border_unit(&mut game, visitor, 8, UnitKind::Missionary);
    let prepared = game.units.get_mut(first).unwrap();
    prepared.fortified = true;
    prepared.fortified_turns = 2;
    prepared.standing_order = StandingOrder::MoveTo {
        destination: PlotId(17),
        allow_attack: false,
    };
    let movement = prepared.movement;
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        10,
    );
    game.turn = 1;
    accept_border_agreement(
        &rules,
        &mut game,
        visitor,
        owner,
        open_borders_terms(),
        Terms::default(),
        20,
    );

    game.players.get_mut(visitor).unwrap().discovered =
        [PlotId(8), PlotId(15), PlotId(16), PlotId(31)].into();
    game.turn = 29;
    d::on_round(&rules, &mut game);
    assert_eq!(game.units.get(first).unwrap().plot, PlotId(8));
    let rng = game.rng.clone();
    game.turn = 30;
    enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    let relocated = game.units.get(first).unwrap();
    assert_eq!(relocated.plot, PlotId(15));
    assert_eq!(game.units.get(second).unwrap().plot, PlotId(31));
    assert_eq!(game.units.get(reverse).unwrap().plot, PlotId(17));
    assert_eq!(game.units.get(missionary).unwrap().plot, PlotId(8));
    assert_eq!(relocated.movement, movement);
    assert_eq!(relocated.attacks_remaining, 1);
    assert_eq!(relocated.activity, UnitActivity::Idle);
    assert_eq!(relocated.standing_order, StandingOrder::None);
    assert!(!relocated.fortified);
    assert_eq!(relocated.fortified_turns, 0);
    assert_eq!(game.rng, rng);
}

#[test]
fn open_borders_expiry_respects_overlapping_directional_and_alliance_access() {
    let (rules, mut game) = border_expiry_fixture();
    let (a, b) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 8, Some(a), Terrain::Grassland);
    border_plot(&mut game, 9, Some(b), Terrain::Grassland);
    border_plot(&mut game, 10, None, Terrain::Grassland);
    border_plot(&mut game, 15, None, Terrain::Grassland);
    let a_unit = border_unit(&mut game, a, 9, UnitKind::Warrior);
    let b_unit = border_unit(&mut game, b, 8, UnitKind::Warrior);
    accept_border_agreement(
        &rules,
        &mut game,
        a,
        b,
        open_borders_terms(),
        Terms::default(),
        20,
    );
    game.turn = 1;
    accept_border_agreement(
        &rules,
        &mut game,
        b,
        a,
        open_borders_terms(),
        Terms::default(),
        10,
    );
    let friendship = Terms {
        friendship: true,
        ..Terms::default()
    };
    accept_border_agreement(&rules, &mut game, a, b, friendship.clone(), friendship, 20);
    let alliance = Terms {
        alliance: Some(d::AllianceKind::Research),
        ..Terms::default()
    };
    accept_border_agreement(&rules, &mut game, a, b, alliance.clone(), alliance, 15);

    for owner in [a, b] {
        game.players.get_mut(owner).unwrap().discovered =
            [PlotId(8), PlotId(9), PlotId(10), PlotId(15)].into();
    }
    let expiry = game.systems.diplomacy.alliances[&Diplomacy::key(a, b)].until;
    game.turn = 30;
    enact_gift_for_open_borders_settlement(&rules, &mut game, a, b);
    assert!(d::has_open_borders(&rules, &game, a, b));
    assert!(d::has_open_borders(&rules, &game, b, a));
    assert_eq!(game.units.get(a_unit).unwrap().plot, PlotId(9));
    assert_eq!(game.units.get(b_unit).unwrap().plot, PlotId(8));
    game.turn = expiry;
    d::on_round(&rules, &mut game);
    enact_gift_for_open_borders_settlement(&rules, &mut game, a, b);
    assert!(!d::has_open_borders(&rules, &game, b, a));
    assert!(!d::has_open_borders(&rules, &game, a, b));
}

#[test]
fn open_borders_expiry_reconciles_aircraft_on_an_expelled_carrier() {
    use c6_sim::air::{self, Aircraft, Base};

    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 8, Some(owner), Terrain::Coast);
    border_plot(&mut game, 9, Some(visitor), Terrain::Coast);
    border_plot(&mut game, 15, None, Terrain::Coast);
    let carrier = border_unit(&mut game, visitor, 8, UnitKind::AircraftCarrier);
    let fighter = border_unit(&mut game, visitor, 8, UnitKind::Fighter);
    let reverse = border_unit(&mut game, owner, 9, UnitKind::Galley);
    let base = Base::Carrier(carrier);
    game.systems
        .air
        .aircraft
        .insert(fighter, Aircraft { base, patrol: None });
    air::validate_state(&rules, &game).unwrap();
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        open_borders_terms(),
        10,
    );

    for actor in [owner, visitor] {
        game.players.get_mut(actor).unwrap().discovered = [PlotId(8), PlotId(9), PlotId(15)].into();
    }
    game.turn = 30;
    enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    assert_eq!(game.units.get(carrier).unwrap().plot, PlotId(15));
    assert_eq!(game.units.get(reverse).unwrap().plot, PlotId(8));
    let aircraft = game.units.get(fighter).unwrap();
    assert_eq!(aircraft.plot, PlotId(15));
    assert_eq!(aircraft.activity, UnitActivity::Idle);
    assert_eq!(game.systems.air.aircraft[&fighter].base, base);
    air::validate_state(&rules, &game).unwrap();
}

#[test]
fn border_expulsion_checks_the_support_slot_for_a_three_unit_escort() {
    use c6_sim::tactics;

    let (rules, mut game) = border_expiry_fixture();
    let (owner, visitor) = (PlayerId(0), PlayerId(1));
    border_plot(&mut game, 8, Some(owner), Terrain::Grassland);
    border_plot(&mut game, 9, None, Terrain::Grassland);
    border_plot(&mut game, 15, None, Terrain::Grassland);
    let military = border_unit(&mut game, visitor, 8, UnitKind::Warrior);
    let civilian = border_unit(&mut game, visitor, 8, UnitKind::Builder);
    let support = border_unit(&mut game, visitor, 8, UnitKind::BatteringRam);
    border_unit(&mut game, visitor, 9, UnitKind::BatteringRam);
    for companion in [civilian, support] {
        tactics::apply(
            &rules,
            &mut game,
            visitor,
            tactics::Command::LinkEscort {
                military,
                civilian: companion,
            },
        );
    }
    accept_border_agreement(
        &rules,
        &mut game,
        owner,
        visitor,
        open_borders_terms(),
        Terms::default(),
        10,
    );
    game.players.get_mut(visitor).unwrap().discovered = [PlotId(8), PlotId(9), PlotId(15)].into();
    game.turn = 30;
    let members = vec![military, civilian, support];

    let mut split = game.clone();
    border_unit(&mut split, visitor, 15, UnitKind::BatteringRam);
    enact_gift_for_open_borders_settlement(&rules, &mut split, owner, visitor);
    for member in [military, civilian] {
        assert_ne!(split.units.get(member).unwrap().plot, PlotId(8));
    }
    assert_eq!(split.units.get(support).unwrap().plot, PlotId(8));
    assert!(tactics::escort_members(&split, military).contains(&support));
    assert!(tactics::escort_members(&split, civilian).contains(&support));
    tactics::validate_state(&rules, &split).unwrap();

    enact_gift_for_open_borders_settlement(&rules, &mut game, owner, visitor);
    for &member in &members {
        assert_eq!(game.units.get(member).unwrap().plot, PlotId(15));
        assert_eq!(tactics::escort_members(&game, member), members);
    }
    tactics::validate_state(&rules, &game).unwrap();
}
