use c6_sim::{
    content::stock_ruleset,
    diplomacy::{self as d, CityStateIdentity, Command, GovernorKind, Promotion},
    engine::{self, Simulator},
    ids::*,
    model::*,
    production::ConstructionStatus,
    setup::{GameConfig, new_game},
};
fn fixture() -> (c6_sim::rules::Ruleset, Game, CityId) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    for a in [PlayerId(0), PlayerId(1), PlayerId(2)] {
        for b in [PlayerId(0), PlayerId(1), PlayerId(2)] {
            if a != b {
                g.players.get_mut(a).unwrap().met.insert(b);
            }
        }
    }
    let c = add_city(&mut g, PlayerId(0), PlotId(0), 5);
    (r, g, c)
}

fn add_city(g: &mut Game, owner: PlayerId, plot: PlotId, population: u32) -> CityId {
    let c = g.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population,
        loyalty: 100,
        territory: [plot].into(),
        ..City::default()
    });
    g.players.get_mut(owner).unwrap().cities.push(c);
    g.board.get_mut(plot).unwrap().city = Some(c);
    g.board.get_mut(plot).unwrap().owner = Some(owner);
    c
}
#[test]
fn every_governor_tree_is_reachable_and_rejects_unowned_titles() {
    for kind in GovernorKind::ALL {
        let (r, mut g, c) = fixture();
        g.players.get_mut(PlayerId(0)).unwrap().governor_titles = 20;
        if kind == GovernorKind::Ibrahim {
            g.players.get_mut(PlayerId(0)).unwrap().leader = "suleiman".into();
        }
        d::apply(
            &r,
            &mut g,
            PlayerId(0),
            Command::AppointGovernor { kind, city: c },
        );
        let mut remaining: Vec<_> = Promotion::ALL
            .into_iter()
            .filter(|p| p.kind() == kind)
            .collect();
        assert_eq!(remaining.len(), 5);
        while !remaining.is_empty() {
            let i = remaining
                .iter()
                .position(|&p| {
                    d::validate(
                        &r,
                        &g,
                        PlayerId(0),
                        &Command::PromoteGovernor { kind, promotion: p },
                    )
                    .is_ok()
                })
                .expect("promotion tree must be connected");
            let p = remaining.remove(i);
            d::apply(
                &r,
                &mut g,
                PlayerId(0),
                Command::PromoteGovernor { kind, promotion: p },
            );
            assert!(
                d::validate(
                    &r,
                    &g,
                    PlayerId(0),
                    &Command::PromoteGovernor { kind, promotion: p }
                )
                .is_err()
            );
        }
        assert_eq!(
            g.players.get(PlayerId(0)).unwrap().governors[0]
                .promotions
                .len(),
            5
        );
    }
}
#[test]
fn full_roster_has_unique_keys_and_real_categories() {
    let keys: std::collections::BTreeSet<_> = d::CITY_STATE_ROSTER.iter().map(|s| s.key).collect();
    assert_eq!(keys.len(), 48);
    for def in d::CITY_STATE_ROSTER {
        assert_eq!(
            d::city_state_definition(def.key).unwrap().ability,
            def.ability
        );
    }
    assert_eq!(
        d::city_state_definition("nalanda").unwrap().content,
        "babylon"
    );
    assert_eq!(
        d::city_state_definition("mogadishu").unwrap().content,
        "portugal"
    );
}
#[test]
fn levy_has_real_cost_stable_identity_and_returns_without_rng() {
    let (r, mut g, _) = fixture();
    let actor = PlayerId(0);
    let cs = PlayerId(2);
    g.players.get_mut(actor).unwrap().envoys.insert(cs, 3);
    g.players.get_mut(actor).unwrap().gold = 100000;
    let old_cost = d::levy_cost(&r, &g, cs);
    let u = g.units.insert(Unit {
        owner: cs,
        kind: "warrior".into(),
        plot: PlotId(5),
        hp: 77,
        experience: 21,
        movement: c6_sim::MovementPoints::ONE,
        attacks_remaining: 2,
        activity: c6_sim::model::UnitActivity::Idle,
        fortified: true,
        fortified_turns: 2,
        ..Unit::default()
    });
    g.players.get_mut(cs).unwrap().units.push(u);
    let cost = d::levy_cost(&r, &g, cs);
    assert_eq!(cost, old_cost + r.units["warrior"].cost);
    let rng = serde_json::to_string(&g.rng).unwrap();
    d::validate_levy(&r, &g, actor, cs).unwrap();
    d::levy_army(&r, &mut g, actor, cs);
    assert_eq!(g.units.get(u).unwrap().owner, actor);
    assert_eq!(g.units.get(u).unwrap().hp, 77);
    assert_eq!(
        g.units.get(u).unwrap().movement,
        c6_sim::MovementPoints::ONE
    );
    assert_eq!(g.units.get(u).unwrap().attacks_remaining, 2);
    assert_eq!(g.players.get(actor).unwrap().gold, 100000 - cost);
    let expires = g.systems.diplomacy.levies.last().unwrap().expires;
    assert_eq!(expires, g.turn + 30);
    g.turn = expires - 1;
    d::advance_levies(&r, &mut g);
    assert_eq!(g.units.get(u).unwrap().owner, actor);
    g.turn = expires;
    d::advance_levies(&r, &mut g);
    assert_eq!(g.units.get(u).unwrap().owner, cs);
    let returned = g.units.get(u).unwrap();
    assert_eq!(returned.experience, 21);
    assert_eq!(returned.movement, c6_sim::MovementPoints::ONE);
    assert_eq!(returned.attacks_remaining, 2);
    assert!(returned.fortified);
    assert_eq!(returned.fortified_turns, 2);
    assert_eq!(rng, serde_json::to_string(&g.rng).unwrap());
}
#[test]
fn levy_decision_frame_only_offers_an_executable_quote() {
    use c6_sim::{
        action_space::Availability,
        engine::{Command as EngineCommand, Error, Simulator},
        systems::SystemCommand,
        visibility::observe_with_rules,
    };

    let (mut rules, mut game, _) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let cs = PlayerId(2);
    let levy = Command::LevyArmy { city_state: cs };
    let order = EngineCommand::System(SystemCommand::Diplomacy(levy.clone()));
    let gold = 50;
    rules.units.get_mut("warrior").unwrap().cost = 2 * gold + 1;
    let player = game.players.get_mut(actor).unwrap();
    player.civilization = "sumeria".into();
    player.leader = "gilgamesh".into();
    player.envoys.insert(cs, 3);
    player.gold = gold;
    let plot = game
        .board
        .ids()
        .find(|id| {
            [actor, rival]
                .iter()
                .all(|&p| !game.players.get(p).unwrap().visible.contains(id))
        })
        .unwrap();
    let state = game.players.get_mut(cs).unwrap();
    for id in std::mem::take(&mut state.units) {
        game.units.remove(id);
    }
    let builder = game.units.insert(Unit {
        owner: cs,
        kind: "builder".into(),
        plot,
        hp: 100,
        charges: 3,
        ..Unit::default()
    });
    state.units.push(builder);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let assert_offer = |sim: &mut Simulator, expected| {
        let frame = sim.decision_frame().unwrap();
        let view = frame.observation().domains.diplomacy.as_ref().unwrap();
        assert_eq!(view.governors_citystates.city_states[0].levy_gold, expected);
        assert_eq!(
            frame.action_space().availability(&order),
            expected.as_ref().map(|_| &Availability::Known)
        );
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert_eq!(
            view.diplomatic_availability(&levy),
            expected.map(|_| Availability::Known)
        );
        assert_eq!(view.allows(&order).unwrap(), expected.is_some());
        assert_eq!(
            view.diplomatic_peer_options(cs)
                .iter()
                .any(|family| family.choices.contains(&order)),
            expected.is_some()
        );
    };
    let assert_rejected = |sim: &mut Simulator, reason| {
        let before = serde_json::to_vec(&sim.game).unwrap();
        assert!(matches!(
            sim.execute(actor, order.clone()),
            Err(Error::Invalid(error)) if error == reason
        ));
        assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
    };
    let unavailable = "no eligible army or insufficient levy gold";
    assert_offer(&mut sim, None);
    assert_rejected(&mut sim, unavailable);
    let rival_before = observe_with_rules(&sim.rules, &sim.game, rival).unwrap();
    let warrior = sim.game.units.insert(Unit {
        owner: cs,
        kind: "warrior".into(),
        plot,
        hp: 77,
        ..Unit::default()
    });
    sim.game.players.get_mut(cs).unwrap().units.push(warrior);
    let rival_after = observe_with_rules(&sim.rules, &sim.game, rival).unwrap();
    assert_eq!(
        serde_json::to_vec(&rival_after).unwrap(),
        serde_json::to_vec(&rival_before).unwrap()
    );
    let own_view = sim.decision_frame().unwrap();
    assert!(
        !own_view
            .observation()
            .units
            .iter()
            .any(|(id, _)| *id == warrior)
    );
    assert_offer(&mut sim, Some(gold));

    sim.game.players.get_mut(actor).unwrap().gold = gold - 1;
    assert_offer(&mut sim, None);
    assert_rejected(&mut sim, unavailable);
    sim.game.players.get_mut(actor).unwrap().gold = gold;
    sim.game.diplomacy.relation_mut(actor, cs).at_war = true;
    assert_offer(&mut sim, None);
    assert_rejected(&mut sim, "levy requires peaceful suzerainty");
    sim.game.diplomacy.relation_mut(actor, cs).at_war = false;

    sim.execute(actor, order.clone()).unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().gold, 0);
    assert_eq!(sim.game.units.get(warrior).unwrap().owner, actor);
    assert_eq!(sim.game.units.get(warrior).unwrap().hp, 77);
    assert_eq!(sim.game.units.get(builder).unwrap().owner, cs);
    let record = sim.game.systems.diplomacy.levies.last().unwrap();
    assert_eq!(record.units, [warrior]);
    assert_eq!(record.paid, gold);
    assert_eq!(record.expires, sim.game.turn + 30);
    assert_offer(&mut sim, None);
    assert_rejected(&mut sim, "army already levied");
}
#[test]
fn low_loyalty_thresholds_and_age_pressure() {
    let (r, mut g, c) = fixture();
    for (loyalty, yield_penalty, growth_penalty) in [
        (100, 0, 0),
        (76, 0, 0),
        (75, -25, -25),
        (51, -25, -25),
        (50, -50, -75),
        (26, -50, -75),
        (25, -100, -100),
        (0, -100, -100),
    ] {
        g.cities.get_mut(c).unwrap().loyalty = loyalty;
        assert_eq!(d::loyalty_yield_percent(&g, c), yield_penalty);
        assert_eq!(d::loyalty_growth_percent(&g, c), growth_penalty);
    }
    g.systems
        .environment
        .eras
        .entry(PlayerId(0))
        .or_default()
        .age = c6_sim::environment::Age::Dark;
    let dark = d::citizen_pressure(&r, &g, c)[&PlayerId(0)];
    g.systems
        .environment
        .eras
        .get_mut(&PlayerId(0))
        .unwrap()
        .age = c6_sim::environment::Age::Golden;
    assert_eq!(d::citizen_pressure(&r, &g, c)[&PlayerId(0)], dark * 3);
}

#[test]
fn ordinary_revolt_resets_loyalty_and_free_city_resistance_offsets_pressure() {
    let (rules, mut game, city) = fixture();
    let owner = PlayerId(0);
    let rival = PlayerId(1);
    let city_state = PlayerId(2);
    let center = game.cities.get(city).unwrap().plot;
    let nearby = game
        .board
        .neighbors(center)
        .into_iter()
        .find(|&plot| game.board.get(plot).unwrap().city.is_none())
        .unwrap();
    let source = add_city(&mut game, rival, nearby, 30);
    *game.board.get_mut(center).unwrap() = Plot {
        terrain: Terrain::Grassland,
        city: Some(city),
        owner: Some(owner),
        ..Plot::default()
    };
    let target = game.cities.get_mut(city).unwrap();
    target.population = 1;
    target.loyalty = 1;
    for actor in [owner, rival] {
        let player = game.players.get_mut(actor).unwrap();
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    for id in [city, source] {
        c6_sim::production::select(&rules, &mut game, id, Production::Unit("warrior".into()))
            .unwrap();
    }
    let before = d::loyalty_breakdown(&rules, &game, city);
    assert_eq!(before.free_city, 0);
    assert!(before.total() < 0);
    let city_state_capital = game.players.get(city_state).unwrap().capital.unwrap();
    let city_state_loyalty = d::loyalty_breakdown(&rules, &game, city_state_capital);
    assert_eq!(city_state_loyalty.city_state, 20);
    assert_eq!(city_state_loyalty.free_city, 0);

    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    for actor in [owner, rival, city_state] {
        sim.execute(actor, engine::Command::EndTurn).unwrap();
    }
    let independent = sim.game.cities.get(city).unwrap();
    let free = independent.owner;
    assert_eq!(
        sim.game.players.get(free).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert_eq!(independent.loyalty, 100);
    assert!(!sim.game.systems.diplomacy.defections.contains_key(&city));
    assert!(
        !sim.game
            .systems
            .diplomacy
            .free_city_pressure_units
            .contains_key(&city)
    );

    for actor in [owner, rival] {
        sim.execute(actor, engine::Command::EndTurn).unwrap();
    }
    let breakdown = d::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert_eq!(breakdown.city_state, 0);
    assert_eq!(breakdown.free_city, 10);
    assert_eq!(breakdown.population, -20);
    let mut without_resistance = breakdown.clone();
    without_resistance.free_city = 0;
    assert_eq!(breakdown.total(), without_resistance.total() + 10);
    let pressure = d::citizen_pressure(&sim.rules, &sim.game, city);
    assert!(pressure[&free] > 0);
    sim.execute(city_state, engine::Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, free);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty,
        100 + breakdown.total()
    );
    assert_eq!(
        sim.game.systems.diplomacy.free_city_pressure_units[&city],
        pressure
            .into_iter()
            .filter(|(owner, _)| *owner != free)
            .collect()
    );
    assert!(!sim.game.systems.diplomacy.defections.contains_key(&city));
}

#[test]
fn starvation_costs_loyalty_while_the_city_draws_down_its_food_reserves() {
    let (rules, mut game, city) = fixture();
    let owner = PlayerId(0);
    let center = game.cities.get(city).unwrap().plot;
    *game.board.get_mut(center).unwrap() = Plot {
        terrain: Terrain::Grassland,
        city: Some(city),
        owner: Some(owner),
        ..Plot::default()
    };
    let site = game.cities.get_mut(city).unwrap();
    site.population = 2;
    site.food = 300;
    site.loyalty = 76;
    for actor in [owner, PlayerId(1)] {
        let player = game.players.get_mut(actor).unwrap();
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }

    assert_eq!(c6_sim::query::city_yields(&rules, &game, city).food, 200);
    let preview = d::loyalty_breakdown(&rules, &game, city);
    assert_eq!(preview.starvation, -4);
    assert_eq!(
        d::observe_governors_citystates(&rules, &game, owner).loyalty[&city],
        preview
    );

    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.execute(
        owner,
        engine::Command::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
    )
    .unwrap();
    sim.execute(owner, engine::Command::EndTurn).unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().food, 300);
    assert_eq!(sim.game.cities.get(city).unwrap().loyalty, 76);
    for actor in [PlayerId(1), PlayerId(2)] {
        sim.execute(actor, engine::Command::EndTurn).unwrap();
    }
    assert_eq!(sim.game.cities.get(city).unwrap().food, 100);
    assert_eq!(sim.game.cities.get(city).unwrap().population, 2);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty,
        76 + preview.total()
    );

    // Losing a citizen restores the projected balance for the next activation.
    sim.game.cities.get_mut(city).unwrap().loyalty = 76;
    for actor in [owner, PlayerId(1), PlayerId(2)] {
        sim.execute(actor, engine::Command::EndTurn).unwrap();
    }
    assert_eq!(sim.game.cities.get(city).unwrap().population, 1);
    assert_eq!(sim.game.cities.get(city).unwrap().food, 0);
    assert_eq!(
        c6_sim::query::city_yields(&sim.rules, &sim.game, city).food,
        200
    );
    let recovered = d::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert_eq!(recovered.starvation, 0);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty,
        76 + recovered.total() + preview.starvation
    );
}

#[test]
fn government_infrastructure_loyalty_tracks_construction_pillage_governors_and_transfer() {
    let (rules, mut game, city) = fixture();
    let owner = PlayerId(0);
    let other = add_city(&mut game, owner, PlotId(2), 2);
    let plot = PlotId(1);
    let plaza = game.districts.insert(District {
        city,
        plot,
        kind: "government_plaza".into(),
        construction: ConstructionStatus::Placed,
        ..District::default()
    });
    let site = game.cities.get_mut(city).unwrap();
    site.population = 10;
    site.districts.push(plaza);
    site.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.district = Some(plaza);
    tile.owner = Some(owner);

    let assert_infrastructure = |game: &Game, local: i32, remote: i32| {
        let observed = d::observe_governors_citystates(&rules, game, owner);
        for (id, expected) in [(city, local), (other, remote)] {
            let breakdown = d::loyalty_breakdown(&rules, game, id);
            assert_eq!(breakdown.infrastructure, expected);
            assert_eq!(observed.loyalty[&id], breakdown);
            assert_eq!(
                c6_sim::ordinary_content::loyalty_per_turn(&rules, game, id),
                expected
            );
        }
    };
    assert_infrastructure(&game, 0, 0);
    game.districts.get_mut(plaza).unwrap().construction = ConstructionStatus::Complete;
    assert_infrastructure(&game, 8, 0);
    game.districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .install("audience_chamber".into());
    assert_infrastructure(&game, 6, -2);

    game.players.get_mut(owner).unwrap().governor_titles = 1;
    d::apply(
        &rules,
        &mut game,
        owner,
        Command::AppointGovernor {
            kind: GovernorKind::Magnus,
            city: other,
        },
    );
    assert!(d::established_governor(&game, other).is_none());
    assert_infrastructure(&game, 6, 0);
    d::apply(
        &rules,
        &mut game,
        owner,
        Command::AssignGovernor {
            kind: GovernorKind::Magnus,
            city: None,
        },
    );
    assert_infrastructure(&game, 6, -2);

    game.districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .set_pillaged("audience_chamber", true);
    assert_infrastructure(&game, 8, 0);
    let district = game.districts.get_mut(plaza).unwrap();
    district.buildings.set_pillaged("audience_chamber", false);
    district.pillaged = true;
    assert_infrastructure(&game, 0, 0);
    game.districts.get_mut(plaza).unwrap().pillaged = false;
    assert_infrastructure(&game, 6, -2);

    assert_eq!(d::loyalty_breakdown(&rules, &game, city).starvation, -4);
    engine::transfer_city(&rules, &mut game, city, PlayerId(1)).unwrap();
    assert!(!game.districts.contains(plaza));
    let transferred = d::loyalty_breakdown(&rules, &game, city);
    assert_eq!(transferred.infrastructure, 0);
    assert_eq!(transferred.starvation, -4);
    assert_eq!(d::loyalty_breakdown(&rules, &game, other).infrastructure, 0);
}

#[test]
fn building_dependent_envoy_tiers() {
    let (r, mut g, c) = fixture();
    let cs = PlayerId(2);
    let state = g.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.identity = CityStateIdentity::Geneva;
    state.category = d::CityStateCategory::Scientific;
    g.players.get_mut(PlayerId(0)).unwrap().envoys.insert(cs, 6);
    assert_eq!(d::envoy_city_yield_amount(&r, &g, c, cs), 0);
    let district = g.districts.insert(District {
        fortification: None,
        layout: Default::default(),
        city: c,
        kind: "campus".into(),
        plot: PlotId(1),
        buildings: ["library".into(), "university".into(), "research_lab".into()].into(),
        pillaged: false,
        construction: Default::default(),
        construction_cost: 0,
        construction_cost_is_fixed: false,
    });
    g.cities.get_mut(c).unwrap().districts.push(district);
    assert_eq!(d::envoy_city_yield_amount(&r, &g, c, cs), 600);
    g.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(d::envoy_city_yield_amount(&r, &g, c, cs), 0);
}
#[test]
fn influence_uses_government_and_preserves_remainder() {
    let (r, mut g, _) = fixture();
    let p = PlayerId(0);
    let player = g.players.get_mut(p).unwrap();
    player.government = "merchant_republic".into();
    player.unassigned_envoys = 0;
    g.systems.diplomacy.envoy_influence.insert(p, 14900);
    assert_eq!(
        d::observe_governors_citystates(&r, &g, p)
            .envoy_influence_progress
            .unwrap()
            .threshold,
        15000
    );
    g.players.get_mut(p).unwrap().government = "classical_republic".into();
    assert_eq!(g.systems.diplomacy.envoy_influence[&p], 14900);
    d::advance_envoy_influence(&r, &mut g);
    assert_eq!(g.players.get(p).unwrap().unassigned_envoys, 1);
    assert_eq!(g.systems.diplomacy.envoy_influence[&p], 5200);
}

#[test]
fn influence_quote_and_settlement_cover_all_government_tiers_and_speeds() {
    let (rules, game, _) = fixture();
    let actor = PlayerId(0);
    for (government, gain, standard_threshold, envoys) in [
        ("chiefdom", 100, 100, 1),
        ("classical_republic", 300, 100, 1),
        ("merchant_republic", 500, 150, 2),
        ("democracy", 700, 200, 3),
        ("digital_democracy", 900, 250, 4),
    ] {
        for (saved_speed, percent) in [(50, 50), (67, 67), (0, 100), (150, 150), (300, 300)] {
            let mut game = game.clone();
            game.systems.environment.speed_percent = saved_speed;
            let player = game.players.get_mut(actor).unwrap();
            player.government = government.into();
            player.unassigned_envoys = 0;
            let threshold = standard_threshold * percent;
            let bank = threshold - gain as i32 - 1;
            game.systems.diplomacy.envoy_influence.insert(actor, bank);
            let view = d::observe_governors_citystates(&rules, &game, actor);
            assert_eq!(view.influence, bank);
            assert_eq!(
                view.envoy_influence_progress,
                Some(d::EnvoyInfluenceProgress {
                    bank,
                    gain_per_round: gain,
                    threshold,
                    envoys_per_award: envoys,
                }),
                "{government}, {percent}%"
            );
            d::advance_envoy_influence(&rules, &mut game);
            assert_eq!(game.players.get(actor).unwrap().unassigned_envoys, 0);
            assert_eq!(
                game.systems.diplomacy.envoy_influence[&actor],
                threshold - 1
            );
            d::advance_envoy_influence(&rules, &mut game);
            assert_eq!(game.players.get(actor).unwrap().unassigned_envoys, envoys);
            assert_eq!(
                game.systems.diplomacy.envoy_influence[&actor],
                gain as i32 - 1
            );
        }
    }
}

#[test]
fn influence_round_checkpoint_and_private_observation_work_without_city_states() {
    let rules = std::sync::Arc::new(stock_ruleset());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let (actor, rival) = (PlayerId(0), PlayerId(1));
    game.players.get_mut(actor).unwrap().met.insert(rival);
    game.players.get_mut(rival).unwrap().met.insert(actor);
    for (_, player) in game.players.iter_mut() {
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    let mut sim = Simulator::new(rules, game).unwrap();
    sim.game
        .systems
        .diplomacy
        .envoy_influence
        .insert(actor, 9900);
    let view = c6_sim::visibility::observe_with_rules(&sim.rules, &sim.game, actor)
        .unwrap()
        .domains
        .diplomacy
        .unwrap()
        .governors_citystates;
    assert!(view.city_states.is_empty());
    assert_eq!(view.envoy_influence_progress.unwrap().bank, 9900);

    let mut legacy = serde_json::to_value(&view).unwrap();
    legacy
        .as_object_mut()
        .unwrap()
        .remove("envoy_influence_progress");
    let legacy: d::GovernorCitystateObservation = serde_json::from_value(legacy).unwrap();
    assert_eq!(legacy.influence, 9900);
    assert!(legacy.envoy_influence_progress.is_none());

    let rival_view = d::observe_governors_citystates(&sim.rules, &sim.game, rival);
    let rival_view = serde_json::to_value(rival_view).unwrap();
    let mut different = sim.game.clone();
    different.players.get_mut(actor).unwrap().government = "democracy".into();
    different
        .systems
        .diplomacy
        .envoy_influence
        .insert(actor, 388);
    assert_eq!(
        serde_json::to_value(d::observe_governors_citystates(
            &sim.rules, &different, rival
        ))
        .unwrap(),
        rival_view,
    );
    assert_eq!(
        d::observe_governors_citystates(&sim.rules, &sim.game, PlayerId(u32::MAX))
            .envoy_influence_progress,
        None,
    );

    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let round = sim.game.turn;
    sim.execute(actor, engine::Command::EndTurn).unwrap();
    assert_eq!(sim.game.turn, round);
    assert_eq!(sim.game.systems.diplomacy.envoy_influence[&actor], 9900);
    assert_eq!(sim.game.players.get(actor).unwrap().unassigned_envoys, 0);
    sim.execute(rival, engine::Command::EndTurn).unwrap();
    assert_eq!(sim.game.turn, round + 1);
    assert_eq!(sim.game.systems.diplomacy.envoy_influence[&actor], 0);
    assert_eq!(sim.game.systems.diplomacy.envoy_influence[&rival], 100);
    assert_eq!(sim.game.players.get(actor).unwrap().unassigned_envoys, 1);
    assert!(sim.game.systems.diplomacy.city_states.is_empty());
}

#[test]
fn influence_rate_keeps_operational_sources_and_current_anarchy_behavior() {
    let (rules, mut game, city) = fixture();
    let (actor, ally, city_state) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let player = game.players.get_mut(actor).unwrap();
    player.government = "monarchy".into();
    player.civics.insert("political_philosophy".into());
    player.policies.insert("charismatic_leader".into());
    let quarter = game.districts.insert(District {
        city,
        kind: "diplomatic_quarter".into(),
        buildings: ["consulate".into(), "chancery".into()].into(),
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(quarter);
    game.players
        .get_mut(ally)
        .unwrap()
        .envoys
        .insert(city_state, 3);
    game.systems.diplomacy.alliances.insert(
        Diplomacy::key(actor, ally),
        d::Alliance {
            a: actor,
            b: ally,
            kind: d::AllianceKind::Economic,
            experience: 8000,
            until: game.turn + 10,
            boost_elapsed: 0,
        },
    );
    assert!(
        d::observe_governors_citystates(&rules, &game, city_state)
            .envoy_influence_progress
            .is_none()
    );
    let gain = |game: &Game| {
        d::observe_governors_citystates(&rules, game, actor)
            .envoy_influence_progress
            .unwrap()
            .gain_per_round
    };
    assert_eq!(gain(&game), 1950);
    d::advance_envoy_influence(&rules, &mut game);
    assert_eq!(game.systems.diplomacy.envoy_influence[&actor], 1950);

    game.players.get_mut(actor).unwrap().government_phase =
        c6_sim::government::GovernmentPhase::Anarchy {
            remaining_owner_settlements: 1,
        };
    assert_eq!(gain(&game), 600);
    game.districts.get_mut(quarter).unwrap().pillaged = true;
    assert_eq!(gain(&game), 100);
    d::advance_envoy_influence(&rules, &mut game);
    assert_eq!(game.systems.diplomacy.envoy_influence[&actor], 2050);
}

#[test]
fn influence_settlement_keeps_wide_credit_until_awards_and_remainder_split() {
    let (mut rules, mut game, _) = fixture();
    let actor = PlayerId(0);
    rules
        .governments
        .get_mut("chiefdom")
        .unwrap()
        .abilities
        .influence_percent = i32::MAX;
    game.players.get_mut(actor).unwrap().unassigned_envoys = u32::MAX - 1;
    game.systems
        .diplomacy
        .envoy_influence
        .insert(actor, i32::MAX);
    d::advance_envoy_influence(&rules, &mut game);
    assert_eq!(game.players.get(actor).unwrap().unassigned_envoys, u32::MAX);
    assert_eq!(game.systems.diplomacy.envoy_influence[&actor], 7394);
}
#[test]
fn promoted_queries_require_establishment_and_actual_context() {
    let (_, mut g, c) = fixture();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .governors
        .push(Governor {
            kind: "reyna".into(),
            city: Some(c),
            promotions: ["contractor".into(), "renewable_subsidizer".into()].into(),
            established_turn: 5,
            established_departures: Default::default(),
        });
    assert_eq!(d::district_purchase_currency(&g, c), None);
    g.turn = 5;
    assert_eq!(
        d::district_purchase_currency(&g, c),
        Some(d::GovernorPurchaseCurrency::Gold)
    );
    assert_eq!(d::renewable_extra_power(&g, c), 0);
    g.board.get_mut(PlotId(0)).unwrap().improvement = Some(Improvement {
        kind: "solar_farm".into(),
        pillaged: false,
    });
    assert_eq!(d::renewable_extra_power(&g, c), 2);
}
#[test]
fn nalanda_once_effect_survives_snapshot_and_preserves_other_streams() {
    let (r, mut g, _) = fixture();
    let actor = PlayerId(0);
    let before = g.players.get(actor).unwrap().technologies.len();
    let map = g.rng.map.clone();
    let policy = g.rng.policy.clone();
    let event = c6_sim::engine::GameEvent::ImprovementBuilt {
        actor,
        plot: PlotId(0),
        kind: "mahavihara".into(),
    };
    d::on_citystate_event(&r, &mut g, &event);
    assert_eq!(g.players.get(actor).unwrap().technologies.len(), before + 1);
    assert_eq!(g.rng.map, map);
    assert_eq!(g.rng.policy, policy);
    let mut restored: Game = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
    let after = restored.rng.gameplay.clone();
    d::on_citystate_event(&r, &mut restored, &event);
    assert_eq!(
        restored.players.get(actor).unwrap().technologies.len(),
        before + 1
    );
    assert_eq!(restored.rng.gameplay, after);
}
#[test]
fn first_contact_is_one_envoy_once_and_levy_loss_returns_immediately() {
    let (r, mut g, _) = fixture();
    let actor = PlayerId(0);
    let cs = PlayerId(2);
    g.systems.diplomacy.first_meet_envoys.remove(&cs);
    g.players.get_mut(PlayerId(1)).unwrap().envoys.remove(&cs);
    let initial = g
        .players
        .get(actor)
        .unwrap()
        .envoys
        .get(&cs)
        .copied()
        .unwrap_or(0);
    d::on_players_met(&r, &mut g, actor, cs);
    d::on_players_met(&r, &mut g, actor, cs);
    d::on_players_met(&r, &mut g, PlayerId(1), cs);
    assert_eq!(g.players.get(actor).unwrap().envoys[&cs], initial + 1);
    assert_eq!(g.players.get(PlayerId(1)).unwrap().envoys.get(&cs), None);
    g.players.get_mut(actor).unwrap().envoys.insert(cs, 3);
    g.players.get_mut(actor).unwrap().gold = 100000;
    let ids: Vec<_> = g.players.get(cs).unwrap().units.clone();
    d::levy_army(&r, &mut g, actor, cs);
    g.players.get_mut(PlayerId(1)).unwrap().envoys.insert(cs, 3);
    g.players.get_mut(PlayerId(1)).unwrap().unassigned_envoys = 1;
    d::apply(
        &r,
        &mut g,
        PlayerId(1),
        Command::SendEnvoy { city_state: cs },
    );
    for id in ids {
        assert_eq!(g.units.get(id).unwrap().owner, cs);
    }
    assert!(g.systems.diplomacy.levies[0].returned);
}
#[test]
fn special_improvement_conditions_apply_after_loss_of_suzerainty() {
    let (r, mut g, c) = fixture();
    let actor = PlayerId(0);
    let cs = PlayerId(2);
    let state = g.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.identity = CityStateIdentity::Other("nalanda".into());
    state.category = d::CityStateCategory::Scientific;
    g.players.get_mut(actor).unwrap().envoys.insert(cs, 3);
    let plot = PlotId(0);
    g.board.get_mut(plot).unwrap().hills = false;
    g.board.get_mut(plot).unwrap().feature = None;
    assert!(d::validate_special_improvement(&g, actor, c, plot, "mahavihara").is_ok());
    g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "mahavihara".into(),
        pillaged: false,
    });
    let nearby = g.board.neighbors(plot)[0];
    let district = g.districts.insert(District {
        city: c,
        plot: nearby,
        kind: "campus".into(),
        ..District::default()
    });
    g.board.get_mut(nearby).unwrap().district = Some(district);
    g.players.get_mut(actor).unwrap().envoys.clear();
    assert_eq!(d::special_improvement_yields(&r, &g, c, plot).science, 100);
    g.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("scientific_theory".into());
    assert_eq!(d::special_improvement_yields(&r, &g, c, plot).science, 200);
}
#[test]
fn persisted_promotions_require_their_actual_branch() {
    let mut governor = Governor {
        kind: "victor".into(),
        promotions: ["air_defense_initiative".into(), "garrison_commander".into()].into(),
        ..Governor::default()
    };
    assert!(d::validate_governor_promotions(&governor).is_err());
    governor
        .promotions
        .extend(["defense_logistics".into(), "embrasure".into()]);
    d::validate_governor_promotions(&governor).unwrap();
}
#[test]
fn every_citystate_ability_requires_unique_peaceful_suzerainty() {
    let (_, mut g, _) = fixture();
    let actor = PlayerId(0);
    let cs = PlayerId(2);
    for def in d::CITY_STATE_ROSTER {
        let state = g.systems.diplomacy.city_states.get_mut(&cs).unwrap();
        state.identity = CityStateIdentity::Other(def.key.into());
        state.category = def.category;
        g.players.get_mut(actor).unwrap().envoys.insert(cs, 3);
        g.players.get_mut(PlayerId(1)).unwrap().envoys.remove(&cs);
        assert!(
            d::has_suzerain_ability(&g, actor, def.ability),
            "{}",
            def.key
        );
        g.players.get_mut(PlayerId(1)).unwrap().envoys.insert(cs, 3);
        assert!(
            !d::has_suzerain_ability(&g, actor, def.ability),
            "tie {}",
            def.key
        );
    }
}
#[test]
fn governor_effect_families_read_city_context() {
    let (r, mut g, c) = fixture();
    let actor = PlayerId(0);
    let assign = |g: &mut Game, kind: GovernorKind| {
        g.players.get_mut(actor).unwrap().governors = vec![Governor {
            kind: kind.key().into(),
            city: Some(c),
            promotions: Promotion::ALL
                .iter()
                .filter(|p| p.kind() == kind)
                .map(|p| p.key().into())
                .collect(),
            established_turn: 0,
            established_departures: Default::default(),
        }];
    };
    assign(&mut g, GovernorKind::Magnus);
    assert_eq!(d::strategic_resource_requirement_percent(&g, c), 20);
    assert_eq!(d::growth_percent(&g, c), 20);
    assert_eq!(d::incoming_domestic_route_food(&g, c), 200);
    assert!(d::regional_industrial_stacks(&g, c));
    assign(&mut g, GovernorKind::Victor);
    assert_eq!(d::defensive_unit_bonus(&g, actor, PlotId(0)), 5);
    assert_eq!(d::anti_air_bonus(&g, actor, PlotId(0)), 25);
    assert_eq!(d::extra_city_ranged_attacks(&g, c), 1);
    assert!(d::prevents_siege(&g, c));
    assert_eq!(
        d::production_percent(&g, c, &Production::Project("build_nuclear_device".into())),
        30
    );
    assign(&mut g, GovernorKind::Moksha);
    assert_eq!(d::building_completion_faith(&g, c, 20000), 5000);
    assert_eq!(d::religious_extra_promotions(&g, c, "apostle"), 1);
    assert_eq!(d::religious_extra_promotions(&g, c, "missionary"), 0);
    assert_eq!(
        d::district_purchase_currency(&g, c),
        Some(d::GovernorPurchaseCurrency::Faith)
    );
    assign(&mut g, GovernorKind::Pingala);
    assert_eq!(d::great_people_percent(&g, c), 100);
    assert_eq!(
        d::great_work_tourism_percent(&g, c, c6_sim::culture::WorkKind::Relic),
        0
    );
    assert_eq!(
        d::great_work_tourism_percent(&g, c, c6_sim::culture::WorkKind::Writing),
        100
    );
    assign(&mut g, GovernorKind::Liang);
    assert!(d::environmental_damage_immune(&g, c));
    assert!(d::allows_improvement(&g, c, "fishery"));
    assert_eq!(d::city_housing(&r, &g, c), 0);
    let district = g.districts.insert(District {
        city: c,
        kind: "aqueduct".into(),
        plot: PlotId(1),
        ..District::default()
    });
    g.cities.get_mut(c).unwrap().districts.push(district);
    assert_eq!(d::city_housing(&r, &g, c), 2);
    assign(&mut g, GovernorKind::Amani);
    assert_eq!(d::spy_defense_levels(&g, c), 3);
}
#[test]
fn governor_citystate_observation_excludes_foreign_private_state() {
    let (r, mut g, c) = fixture();
    let actor = PlayerId(0);
    let foreign = PlayerId(1);
    let cs = PlayerId(2);
    g.players
        .get_mut(foreign)
        .unwrap()
        .governors
        .push(Governor {
            kind: "magnus".into(),
            city: None,
            promotions: ["black_marketeer".into()].into(),
            ..Governor::default()
        });
    g.systems
        .diplomacy
        .city_states
        .get_mut(&cs)
        .unwrap()
        .quests
        .insert(foreign, d::Quest::TrainUnit("warrior".into()));
    let observation = d::observe_governors_citystates(&r, &g, actor);
    assert!(observation.governors.is_empty());
    assert_eq!(
        observation.loyalty.keys().copied().collect::<Vec<_>>(),
        vec![c]
    );
    assert_eq!(observation.city_states[0].quest, None);
    let text = serde_json::to_string(&observation).unwrap();
    assert!(!text.contains("black_marketeer"));
    assert!(!text.contains("TrainUnit"));
}
#[test]
fn conquest_clears_envoys_and_liberation_restores_era_suzerainty() {
    let (r, mut g, _) = fixture();
    let actor = PlayerId(0);
    let cs = PlayerId(2);
    let c = g.players.get(cs).unwrap().capital.unwrap();
    g.players.get_mut(actor).unwrap().envoys.insert(cs, 8);
    g.players.get_mut(PlayerId(1)).unwrap().envoys.insert(cs, 7);
    c6_sim::engine::transfer_city(&r, &mut g, c, actor).unwrap();
    d::on_citystate_event(
        &r,
        &mut g,
        &c6_sim::engine::GameEvent::CityCaptured {
            actor,
            city: c,
            previous_owner: cs,
        },
    );
    assert_eq!(d::suzerain(&g, cs), None);
    assert!(!g.players.get(actor).unwrap().envoys.contains_key(&cs));
    c6_sim::engine::transfer_city(&r, &mut g, c, cs).unwrap();
    g.world.era = Era::Renaissance;
    d::on_citystate_event(
        &r,
        &mut g,
        &c6_sim::engine::GameEvent::CityLiberated { actor, city: c },
    );
    assert_eq!(d::effective_envoys(&g, actor, cs), 6);
    assert_eq!(d::suzerain(&g, cs), Some(actor));
}
#[test]
fn johannesburg_counts_resource_types_without_working_duplicate_tiles() {
    let (r, mut g, c) = fixture();
    let cs = PlayerId(2);
    let actor = PlayerId(0);
    let state = g.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.identity = CityStateIdentity::Other("johannesburg".into());
    state.category = d::CityStateCategory::Industrial;
    g.players.get_mut(actor).unwrap().envoys.insert(cs, 3);
    for plot in [PlotId(1), PlotId(2)] {
        g.cities.get_mut(c).unwrap().territory.insert(plot);
        let tile = g.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.resource = Some("iron".into());
        tile.improvement = Some(Improvement {
            kind: "mine".into(),
            pillaged: false,
        });
    }
    assert_eq!(d::citystate_extra_city_yields(&r, &g, c).production, 100);
    g.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("industrialization".into());
    assert_eq!(d::citystate_extra_city_yields(&r, &g, c).production, 200);
}

#[test]
fn renamed_governments_use_their_installed_influence_tier() {
    for stock in [
        "chiefdom",
        "classical_republic",
        "monarchy",
        "democracy",
        "digital_democracy",
    ] {
        let (mut rules, game, _) = fixture();
        rules
            .governments
            .insert("renamed".into(), rules.governments[stock].clone());
        let mut control = game.clone();
        let mut renamed = game;
        for (game, key) in [(&mut control, stock), (&mut renamed, "renamed")] {
            let p = game.players.get_mut(PlayerId(0)).unwrap();
            p.government = key.into();
            p.government_history = c6_sim::government::initial_history(key);
            p.last_adopted_government_by_tier =
                c6_sim::government::initial_tier_history(&rules, key);
            p.unassigned_envoys = 0;
            game.systems
                .diplomacy
                .envoy_influence
                .insert(PlayerId(0), 24900);
        }
        let rng = control.rng.clone();
        for _ in 0..2 {
            d::advance_envoy_influence(&rules, &mut control);
            d::advance_envoy_influence(&rules, &mut renamed);
            assert_eq!(
                control.systems.diplomacy.envoy_influence,
                renamed.systems.diplomacy.envoy_influence,
                "{stock}"
            );
            assert_eq!(
                control.players.get(PlayerId(0)).unwrap().unassigned_envoys,
                renamed.players.get(PlayerId(0)).unwrap().unassigned_envoys,
                "{stock}"
            );
        }
        assert_eq!(control.rng, rng);
        assert_eq!(renamed.rng, rng);
    }
}
