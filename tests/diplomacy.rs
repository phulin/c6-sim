use c6_sim::{
    content::stock_ruleset,
    diplomacy::{self as d, CasusBelli, Command, GovernorKind, Promotion, Terms},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    yields::Yields,
};
fn fixture() -> (Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.turn = 0;
    for a in [PlayerId(0), PlayerId(1), PlayerId(2)] {
        for b in [PlayerId(0), PlayerId(1), PlayerId(2)] {
            if a != b {
                game.players.get_mut(a).unwrap().met.insert(b);
            }
        }
    }
    game.players.get_mut(PlayerId(0)).unwrap().gold = 10000;
    game.players.get_mut(PlayerId(1)).unwrap().gold = 10000;
    (rules, game)
}
fn act(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) {
    d::validate(rules, game, actor, &cmd).unwrap();
    d::apply(rules, game, actor, cmd);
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
#[test]
fn offers_require_acceptance_have_directional_access_and_ten_installments() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    // Both sides must unlock border agreements; the assertions exercise a grant,
    // rather than the freely open borders of the pre-Early-Empire game.
    for actor in [a, b] {
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("early_empire".into());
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
    assert_eq!(game.players.get(a).unwrap().gold, 10000);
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
    assert_eq!(game.players.get(a).unwrap().gold, 9000);
    assert!(d::has_open_borders(&rules, &game, a, b));
    assert!(!d::has_open_borders(&rules, &game, b, a));
    for turn in 1..=10 {
        game.turn = turn;
        d::on_round(&rules, &mut game);
    }
    assert_eq!(game.players.get(a).unwrap().gold, 8000);
    assert_eq!(game.players.get(b).unwrap().gold, 12000);
    assert!(!d::has_open_borders(&rules, &game, a, b));
    game.turn = 11;
    d::on_round(&rules, &mut game);
    assert_eq!(game.players.get(a).unwrap().gold, 8000);
}
#[test]
fn acceptance_rechecks_resource_and_cash_affordability() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    game.players
        .get_mut(a)
        .unwrap()
        .resources
        .insert("iron".into(), 10);
    act(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: Terms {
                gold: 9000,
                resources: [("iron".into(), 10)].into(),
                ..Terms::default()
            },
            receive: Terms::default(),
            duration: 30,
        },
    );
    game.players
        .get_mut(a)
        .unwrap()
        .resources
        .insert("iron".into(), 0);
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
    assert_eq!(game.players.get(a).unwrap().gold, 10000);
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
    assert_eq!(d::modify_city_yields(&rules, &game, first, base).science, 1000);
    game.turn = 5;
    assert_eq!(d::modify_city_yields(&rules, &game, first, base).science, 1495);
    act(
        &rules,
        &mut game,
        a,
        Command::AssignGovernor {
            kind: GovernorKind::Pingala,
            city: Some(second),
        },
    );
    assert_eq!(d::modify_city_yields(&rules, &game, first, base).science, 1000);
    assert_eq!(d::modify_city_yields(&rules, &game, second, base).science, 1000);
    game.turn = 10;
    assert_eq!(d::modify_city_yields(&rules, &game, second, base).science, 1380);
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
fn rebellion_preserves_city_and_district_identity_then_defection_is_external() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let weak = city(&mut game, a, PlotId(5), 1);
    let _strong = city(&mut game, b, PlotId(6), 30);
    let district = game.districts.insert(District {
        city: weak,
        kind: "campus".into(),
        plot: PlotId(7),
        ..District::default()
    });
    game.cities.get_mut(weak).unwrap().districts.push(district);
    game.cities.get_mut(weak).unwrap().loyalty = 1;
    assert!(d::loyalty_change(&rules, &game, weak) < 0);
    d::on_round(&rules, &mut game);
    let free = game.cities.get(weak).unwrap().owner;
    assert_eq!(game.players.get(free).unwrap().kind, PlayerKind::FreeCities);
    assert_eq!(game.cities.get(weak).unwrap().districts, vec![district]);
    assert_eq!(game.districts.get(district).unwrap().city, weak);
    game.cities.get_mut(weak).unwrap().loyalty = 0;
    d::on_round(&rules, &mut game);
    assert_eq!(game.systems.diplomacy.defections.get(&weak).map(|i| i.recipient), Some(b));
    assert_eq!(game.cities.get(weak).unwrap().owner, free);
    act(
        &rules,
        &mut game,
        b,
        Command::RespondDefection {
            city: weak,
            accept: true,
        },
    );
    assert_eq!(game.cities.get(weak).unwrap().owner, b);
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
        .get_mut(a)
        .unwrap()
        .known_plots
        .insert(plot, game.board.get(plot).unwrap().clone());
    game.players.get_mut(a).unwrap().governor_titles = 1;
    game.players.get_mut(a).unwrap().envoys.insert(cs, 1);
    act(
        &rules,
        &mut game,
        a,
        Command::AppointGovernor {
            kind: GovernorKind::Amani,
            city: state_city,
        },
    );
    assert_eq!(d::suzerain(&game, cs), None);
    game.turn = 5;
    assert_eq!(d::effective_envoys(&game, a, cs), 3);
    assert_eq!(d::suzerain(&game, cs), Some(a));
    game.players.get_mut(b).unwrap().envoys.insert(cs, 3);
    assert_eq!(d::suzerain(&game, cs), None);
}
#[test]
fn formal_war_waits_five_turns_and_peace_requires_ten_turns() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    act(&rules, &mut game, a, Command::Denounce { target: b });
    let war = Command::DeclareWar {
        target: b,
        casus_belli: CasusBelli::Formal,
    };
    assert!(d::validate(&rules, &game, a, &war).is_err());
    game.turn = 5;
    act(&rules, &mut game, a, war);
    use c6_sim::research_boosts::Historical;
    assert_eq!(
        history_count(&game, b, Historical::DeclarationOfWarReceived),
        1
    );
    assert_eq!(
        history_count(&game, a, Historical::DeclarationOfWarReceived),
        0
    );
    assert_eq!(
        history_count(&game, a, Historical::WarDeclaredWithCasusBelli),
        0
    );
    let peace = Command::Propose {
        target: b,
        give: Terms {
            peace: true,
            ..Terms::default()
        },
        receive: Terms {
            peace: true,
            ..Terms::default()
        },
        duration: 10,
    };
    assert!(d::validate(&rules, &game, a, &peace).is_err());
    game.turn = 15;
    act(&rules, &mut game, a, peace);
    act(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert!(!c6_sim::systems::is_at_war(&game, a, b));
    assert!(
        d::validate(
            &rules,
            &game,
            a,
            &Command::DeclareWar {
                target: b,
                casus_belli: CasusBelli::Surprise
            }
        )
        .is_err()
    );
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
            quest: d::Quest::Research(tech.clone()),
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
    game.players.get_mut(a).unwrap().technologies.insert(tech);
    game.turn = 1;
    d::on_round(&rules, &mut game);
    assert_eq!(d::effective_envoys(&game, a, cs), 1);
    game.turn = 2;
    d::on_round(&rules, &mut game);
    assert_eq!(d::effective_envoys(&game, a, cs), 1);
}
#[test]
fn friendship_and_alliance_expire_without_allowing_early_war() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    // Civil Service enables alliances in both empires. Early Empire ensures
    // expired alliance access is tested against closed ordinary borders.
    for actor in [a, b] {
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .extend(["early_empire".into(), "civil_service".into()]);
    }
    let terms = Terms {
        friendship: true,
        ..Terms::default()
    };
    act(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: terms.clone(),
            receive: terms,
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
    assert!(
        d::validate(
            &rules,
            &game,
            a,
            &Command::DeclareWar {
                target: b,
                casus_belli: CasusBelli::Surprise
            }
        )
        .is_err()
    );
    let terms = Terms {
        alliance: Some(d::AllianceKind::Research),
        ..Terms::default()
    };
    act(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: b,
            give: terms.clone(),
            receive: terms,
            duration: 10,
        },
    );
    act(
        &rules,
        &mut game,
        b,
        Command::Respond {
            offer: 1,
            accept: true,
        },
    );
    for partner in [a, b] {
        assert_eq!(
            history_count(
                &game,
                partner,
                c6_sim::research_boosts::Historical::AllianceFormed
            ),
            1
        );
        assert_eq!(
            history_count(
                &game,
                partner,
                c6_sim::research_boosts::Historical::AllianceLevelTwo
            ),
            0
        );
    }
    assert!(d::has_open_borders(&rules, &game, a, b));
    assert!(d::has_open_borders(&rules, &game, b, a));
    for turn in 1..=10 {
        game.turn = turn;
        d::on_round(&rules, &mut game);
    }
    assert!(!d::has_open_borders(&rules, &game, a, b));
    assert!(
        d::validate(
            &rules,
            &game,
            a,
            &Command::DeclareWar {
                target: b,
                casus_belli: CasusBelli::Surprise
            }
        )
        .is_ok()
    );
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
    game.players.get_mut(cs).unwrap().civilization = "geneva".into();
    game.players.get_mut(cs).unwrap().name = "Geneva".into();
    let capital = city(&mut game, a, PlotId(1), 2);
    game.players.get_mut(a).unwrap().capital = Some(capital);
    let campus = game.districts.insert(District {
        city: capital,
        kind: "campus".into(),
        plot: PlotId(2),
        buildings: ["library".into()].into(),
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
        .install("university".into());
    game.players.get_mut(a).unwrap().envoys.insert(cs, 3);
    assert_eq!(d::city_yields(&rules, &game, capital).science, 400);
    assert_eq!(
        c6_sim::query::recurring_science_percent(&rules, &game, a),
        15
    );
    assert_eq!(
        c6_sim::query::player_recurring_science(&rules, &game, a),
        c6_sim::query::city_yields(&rules, &game, capital).science * 115 / 100
    );
    game.districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .install("research_lab".into());
    game.players.get_mut(a).unwrap().envoys.insert(cs, 6);
    assert_eq!(d::city_yields(&rules, &game, capital).science, 700);
    assert_eq!(
        c6_sim::query::player_recurring_science(&rules, &game, a),
        c6_sim::query::city_yields(&rules, &game, capital).science * 115 / 100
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
fn training_and_harvest_hooks_follow_establishment_and_promotions() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let first = city(&mut game, a, PlotId(1), 3);
    let second = city(&mut game, a, PlotId(2), 3);
    game.players.get_mut(a).unwrap().governor_titles = 3;
    act(
        &rules,
        &mut game,
        a,
        Command::AppointGovernor {
            kind: GovernorKind::Magnus,
            city: first,
        },
    );
    act(
        &rules,
        &mut game,
        a,
        Command::PromoteGovernor {
            kind: GovernorKind::Magnus,
            promotion: Promotion::Provision,
        },
    );
    act(
        &rules,
        &mut game,
        a,
        Command::AppointGovernor {
            kind: GovernorKind::Liang,
            city: second,
        },
    );
    assert_eq!(d::harvest_percent(&game, first), 0);
    assert_eq!(d::builder_charges(&game, second), 0);
    game.turn = 5;
    assert_eq!(d::harvest_percent(&game, first), 50);
    assert_eq!(d::builder_charges(&game, second), 1);
    assert!(!d::settler_consumes_population(&game, first));
}

#[test]
fn independent_citystate_peace_requires_explicit_citystate_response() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let cs = PlayerId(2);
    act(
        &rules,
        &mut game,
        a,
        Command::DeclareWar {
            target: cs,
            casus_belli: CasusBelli::Surprise,
        },
    );
    game.turn = 10;
    let terms = Terms {
        peace: true,
        ..Terms::default()
    };
    act(
        &rules,
        &mut game,
        a,
        Command::Propose {
            target: cs,
            give: terms.clone(),
            receive: terms,
            duration: 10,
        },
    );
    assert!(
        d::legal_commands(&rules, &game, cs).contains(&Command::Respond {
            offer: 0,
            accept: true
        })
    );
    assert!(c6_sim::systems::is_at_war(&game, a, cs));
    act(
        &rules,
        &mut game,
        cs,
        Command::Respond {
            offer: 0,
            accept: true,
        },
    );
    assert!(!c6_sim::systems::is_at_war(&game, a, cs));
}

fn history_count(game: &Game, actor: PlayerId, event: c6_sim::research_boosts::Historical) -> u32 {
    game.systems
        .research_boosts
        .players
        .get(&actor)
        .and_then(|h| h.counters.get(&event))
        .copied()
        .unwrap_or(0)
}


#[test]
fn geneva_recurring_science_credits_the_preview_once_on_actual_turn_and_resume() {
    use c6_sim::{
        engine::{Command as EngineCommand, Simulator},
        query,
    };
    use std::sync::Arc;
    let mut rules = stock_ruleset();
    rules.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 1,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = PlayerId(0);
    let cs = PlayerId(1);
    let state = game.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.identity = d::CityStateIdentity::Geneva;
    state.category = d::CityStateCategory::Scientific;
    game.players.get_mut(cs).unwrap().civilization = "geneva".into();
    game.players.get_mut(cs).unwrap().name = "Geneva".into();
    let mut s = Simulator::new(Arc::new(rules), game).unwrap();
    let found = s
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, EngineCommand::FoundCity { .. }))
        .unwrap();
    s.execute(actor, found).unwrap();
    let city = s.game.players.get(actor).unwrap().cities[0];
    s.execute(
        actor,
        EngineCommand::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    s.execute(
        actor,
        EngineCommand::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
    s.execute(
        actor,
        EngineCommand::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
    )
    .unwrap();
    s.game.players.get_mut(actor).unwrap().envoys.insert(cs, 3);
    s.game.players.get_mut(actor).unwrap().met.insert(cs);
    s.game.players.get_mut(cs).unwrap().met.insert(actor);
    let local = query::city_yields(&s.rules, &s.game, city).science;
    let rng = s.game.rng.clone();
    let expected = query::player_recurring_science(&s.rules, &s.game, actor);
    assert_eq!(expected, local * 115 / 100);
    assert!(expected > local);
    assert_eq!(s.game.rng, rng);
    let before = s
        .game
        .players
        .get(actor)
        .unwrap()
        .research
        .invested("pottery");
    let mut resumed =
        Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    let report = s.execute(actor, EngineCommand::EndTurn).unwrap();
    let replay = resumed.execute(actor, EngineCommand::EndTurn).unwrap();
    assert_eq!(
        s.game
            .players
            .get(actor)
            .unwrap()
            .research
            .invested("pottery")
            - before,
        expected
    );
    assert_eq!(report.events, replay.events);
    assert_eq!(s.game.rng, resumed.game.rng);
    assert_eq!(s.snapshot_json().unwrap(), resumed.snapshot_json().unwrap());
}
