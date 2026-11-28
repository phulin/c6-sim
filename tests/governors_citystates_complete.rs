use super::city_state_opening::found_city_state_capital;
use c6_sim::city_economy::FoodBank;
use c6_sim::model::DistrictKind;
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
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    found_city_state_capital(&mut sim, PlayerId(2));
    let c = add_city(&mut sim.game, PlayerId(0), PlotId(0), 5);
    (std::sync::Arc::unwrap_or_clone(sim.rules), sim.game, c)
}

fn free_cities(game: &Game) -> PlayerId {
    game.players
        .iter()
        .find_map(|(id, p)| (p.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap()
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
fn anshan_grants_science_to_the_city_displaying_writing_relics_and_artifacts() {
    use c6_sim::culture::{Slot, Work, WorkKind, WorkLocation};

    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            city_state_pool: Some(vec!["anshan".into()]),
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let owner = PlayerId(0);
    let city = add_city(&mut game, owner, PlotId(0), 1);
    game.cities.get_mut(city).unwrap().amenities_bonus = 1;
    for (kind, building) in [
        (WorkKind::Writing, "amphitheater"),
        (WorkKind::Relic, "temple"),
        (WorkKind::Artifact, "archaeological_museum"),
        (WorkKind::Music, "broadcast_center"),
    ] {
        game.systems.culture.works.push(Work {
            name: format!("{kind:?}"),
            creator: String::new(),
            kind,
            era: Era::Ancient,
            origin: owner,
            location: Slot {
                city,
                building: building.into(),
                index: 0,
            }
            .into(),
        });
    }
    game.systems.culture.works.push(Work {
        name: "Writing in reserve".into(),
        creator: String::new(),
        kind: WorkKind::Writing,
        era: Era::Ancient,
        origin: owner,
        location: WorkLocation::Reserve { owner },
    });
    let science = |game: &Game| c6_sim::query::city_yields(&rules, game, city).science;
    let baseline = science(&game);
    let (&anshan, _) = game
        .systems
        .diplomacy
        .city_states
        .first_key_value()
        .unwrap();
    game.players
        .get_mut(owner)
        .unwrap()
        .envoys
        .insert(anshan, 3);
    assert_eq!(science(&game) - baseline, 400);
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
    g.players.get_mut(actor).unwrap().gold.set_cents(100000);
    let old_cost = d::levy_cost(&r, &g, cs);
    let plot = g
        .board
        .ids()
        .find(|&plot| {
            let tile = g.board.get(plot).unwrap();
            tile.owner.is_none()
                && c6_sim::query::is_passable_land(tile)
                && g.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    let u = g.units.insert(Unit {
        owner: cs,
        kind: "warrior".into(),
        plot,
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
        c6_sim::MovementPoints::ZERO
    );
    assert_eq!(g.units.get(u).unwrap().attacks_remaining, 1);
    assert_eq!(g.players.get(actor).unwrap().gold.cents(), 100000 - cost);
    let expires = g.systems.diplomacy.levies.last().unwrap().expires;
    assert_eq!(expires, g.turn + 29);
    g.turn = expires;
    for _ in 0..29 {
        assert!(d::on_player_turn(&r, &mut g, cs).is_empty());
    }
    assert!(d::advance_levies(&r, &mut g).is_empty());
    assert_eq!(g.units.get(u).unwrap().owner, actor);
    d::on_player_turn(&r, &mut g, cs);
    assert_eq!(g.units.get(u).unwrap().owner, cs);
    let returned = g.units.get(u).unwrap();
    assert_eq!(returned.experience, 21);
    assert_eq!(returned.movement, c6_sim::MovementPoints::ZERO);
    assert_eq!(returned.attacks_remaining, 1);
    assert_eq!(returned.plot, plot);
    assert_eq!(rng, serde_json::to_string(&g.rng).unwrap());
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let view = sim.player_view().unwrap();
    let levies: Vec<_> = view.owned_levies().collect();
    assert_eq!(levies.len(), 1);
    assert_eq!(levies[0].city_state, cs);
    assert_eq!(levies[0].paid, cost);
    assert!(levies[0].returned);
    sim.game.active_player = PlayerId(1);
    assert_eq!(sim.player_view().unwrap().owned_levies().count(), 0);
}
#[test]
fn levy_options_only_offer_an_executable_quote() {
    use c6_sim::{
        action_space::Availability,
        engine::{Command as EngineCommand, Error, Simulator},
        systems::SystemCommand,
    };

    let (mut rules, mut game, _) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let cs = PlayerId(2);
    let levy = Command::LevyArmy { city_state: cs };
    let order = EngineCommand::System(SystemCommand::Diplomacy(levy.clone()));
    let gold = 2_000;
    rules.units.get_mut("warrior").unwrap().cost = 4_100;
    let player = game.players.get_mut(actor).unwrap();
    player.civilization = "sumeria".into();
    player.leader = "gilgamesh".into();
    player.envoys.insert(cs, 3);
    player.gold.set_cents(gold + 1);
    let plot = game
        .board
        .ids()
        .find(|id| {
            let tile = game.board.get(*id).unwrap();
            tile.owner.is_none()
                && c6_sim::query::is_passable_land(tile)
                && game.units.iter().all(|(_, unit)| unit.plot != *id)
                && [actor, rival]
                    .iter()
                    .all(|&p| !game.players.get(p).unwrap().visible.contains(id))
        })
        .unwrap();
    let builder_plot = game
        .board
        .ids()
        .find(|&candidate| {
            candidate != plot
                && game
                    .board
                    .get(candidate)
                    .is_some_and(c6_sim::query::is_passable_land)
        })
        .unwrap();
    let state = game.players.get_mut(cs).unwrap();
    for id in std::mem::take(&mut state.units) {
        game.units.remove(id);
    }
    let builder = game.units.insert(Unit {
        owner: cs,
        kind: "builder".into(),
        plot: builder_plot,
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
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert_eq!(view.levy_quote(cs), expected);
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
    let rival_options = |sim: &mut Simulator| {
        sim.game.active_player = rival;
        let view = sim.player_view().unwrap();
        assert!(!view.is_visible(plot));
        let options = view.diplomatic_peer_options(cs);
        sim.game.active_player = actor;
        serde_json::to_vec(&options).unwrap()
    };
    let rival_before = rival_options(&mut sim);
    let warrior = sim.game.units.insert(Unit {
        owner: cs,
        kind: "warrior".into(),
        plot,
        hp: 77,
        ..Unit::default()
    });
    sim.game.players.get_mut(cs).unwrap().units.push(warrior);
    assert_eq!(rival_options(&mut sim), rival_before);
    let view = sim.player_view().unwrap();
    assert!(!view.is_visible(plot));
    assert!(!c6_sim::visibility::unit_visible(
        &sim.rules, &sim.game, actor, warrior
    ));
    assert_offer(&mut sim, Some(gold));

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(gold);
    assert_offer(&mut sim, None);
    assert_rejected(&mut sim, unavailable);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(gold + 1);
    sim.game.diplomacy.relation_mut(actor, cs).at_war = true;
    assert_offer(&mut sim, None);
    assert_rejected(&mut sim, "levy requires peaceful suzerainty");
    sim.game.diplomacy.relation_mut(actor, cs).at_war = false;

    sim.execute(actor, order.clone()).unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 1);
    assert_eq!(sim.game.units.get(warrior).unwrap().owner, actor);
    assert_eq!(sim.game.units.get(warrior).unwrap().hp, 77);
    assert_eq!(sim.game.units.get(builder).unwrap().owner, cs);
    let record = sim.game.systems.diplomacy.levies.last().unwrap();
    assert_eq!(record.units, [warrior]);
    assert_eq!(record.paid, gold);
    assert_eq!(record.stock_turns_remaining, Some(30));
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
    super::disable_domination(&mut game);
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
    let free = free_cities(&sim.game);
    for actor in [owner, rival, city_state, free] {
        sim.execute(actor, engine::Command::EndTurn).unwrap();
    }
    let independent = sim.game.cities.get(city).unwrap();
    assert_eq!(independent.owner, free);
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
    site.food = FoodBank::from_hundredths(300);
    site.loyalty = 76;
    for actor in [owner, PlayerId(1)] {
        let player = game.players.get_mut(actor).unwrap();
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }

    assert_eq!(c6_sim::query::city_yields(&rules, &game, city).food, 200);
    let preview = d::loyalty_breakdown(&rules, &game, city);
    assert_eq!(preview.starvation, -4);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    assert_eq!(
        sim.player_view().unwrap().city_loyalty(city).as_ref(),
        Some(&preview)
    );
    sim.execute(
        owner,
        engine::Command::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
    )
    .unwrap();
    let free = free_cities(&sim.game);
    sim.execute(owner, engine::Command::EndTurn).unwrap();
    assert_eq!(
        sim.game.cities.get(city).unwrap().food,
        FoodBank::from_hundredths(300)
    );
    assert_eq!(sim.game.cities.get(city).unwrap().loyalty, 76);
    for actor in [PlayerId(1), PlayerId(2), free] {
        sim.execute(actor, engine::Command::EndTurn).unwrap();
    }
    assert_eq!(
        sim.game.cities.get(city).unwrap().food,
        FoodBank::from_hundredths(100)
    );
    assert_eq!(sim.game.cities.get(city).unwrap().population, 2);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty,
        76 + preview.total()
    );

    // Losing a citizen restores the projected balance for the next activation.
    sim.game.cities.get_mut(city).unwrap().loyalty = 76;
    for actor in [owner, PlayerId(1), PlayerId(2), free] {
        sim.execute(actor, engine::Command::EndTurn).unwrap();
    }
    assert_eq!(sim.game.cities.get(city).unwrap().population, 1);
    assert_eq!(
        sim.game.cities.get(city).unwrap().food,
        FoodBank::from_hundredths(1300)
    );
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
    let rules = std::sync::Arc::new(rules);
    let owner = PlayerId(0);
    let other = add_city(&mut game, owner, PlotId(2), 2);
    let plot = PlotId(1);
    let plaza = game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::GovernmentPlaza,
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
        let sim = Simulator {
            rules: rules.clone(),
            game: game.clone(),
        };
        let observed = sim.player_view().unwrap();
        for (id, expected) in [(city, local), (other, remote)] {
            let breakdown = d::loyalty_breakdown(&rules, game, id);
            assert_eq!(breakdown.infrastructure, expected);
            assert_eq!(observed.city_loyalty(id), Some(breakdown));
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
        kind: DistrictKind::Campus,
        plot: PlotId(1),
        buildings: ["library".into(), "university".into(), "research_lab".into()].into(),
        pillaged: false,
        naval_access_while_pillaged: false,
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
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    assert_eq!(
        sim.player_view()
            .unwrap()
            .envoy_influence_progress()
            .unwrap()
            .threshold,
        15000
    );
    sim.game.players.get_mut(p).unwrap().government = "classical_republic".into();
    assert_eq!(sim.game.systems.diplomacy.envoy_influence[&p], 14900);
    d::advance_envoy_influence(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.players.get(p).unwrap().unassigned_envoys, 1);
    assert_eq!(sim.game.systems.diplomacy.envoy_influence[&p], 5200);
}

#[test]
fn influence_quote_and_settlement_cover_all_government_tiers_and_speeds() {
    let (rules, game, _) = fixture();
    let rules = std::sync::Arc::new(rules);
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
            let sim = Simulator {
                rules: rules.clone(),
                game,
            };
            let view = sim.player_view().unwrap();
            assert_eq!(view.banked_envoy_influence(), bank);
            assert_eq!(
                view.envoy_influence_progress(),
                Some(d::EnvoyInfluenceProgress {
                    bank,
                    gain_per_round: gain,
                    threshold,
                    envoys_per_award: envoys,
                }),
                "{government}, {percent}%"
            );
            let mut game = sim.game;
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
    let view = sim.player_view().unwrap();
    assert!(view.city_state(rival).is_none());
    assert_eq!(view.envoy_influence_progress().unwrap().bank, 9900);

    let mut different = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    different.game.active_player = rival;
    let progress = different.player_view().unwrap().envoy_influence_progress();
    different.game.players.get_mut(actor).unwrap().government = "democracy".into();
    different
        .game
        .systems
        .diplomacy
        .envoy_influence
        .insert(actor, 388);
    let rival_view = different.player_view().unwrap();
    assert_eq!(rival_view.envoy_influence_progress(), progress);
    assert_eq!(rival_view.banked_envoy_influence(), 0);

    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let round = sim.game.turn;
    sim.execute(actor, engine::Command::EndTurn).unwrap();
    assert_eq!(sim.game.turn, round);
    assert_eq!(sim.game.systems.diplomacy.envoy_influence[&actor], 9900);
    assert_eq!(sim.game.players.get(actor).unwrap().unassigned_envoys, 0);
    sim.execute(rival, engine::Command::EndTurn).unwrap();
    let free = free_cities(&sim.game);
    sim.execute(free, engine::Command::EndTurn).unwrap();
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
        kind: DistrictKind::DiplomaticQuarter,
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
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.game.active_player = city_state;
    assert!(
        sim.player_view()
            .unwrap()
            .envoy_influence_progress()
            .is_none()
    );
    sim.game.active_player = actor;
    let gain = |sim: &Simulator| {
        sim.player_view()
            .unwrap()
            .envoy_influence_progress()
            .unwrap()
            .gain_per_round
    };
    assert_eq!(gain(&sim), 1950);
    d::advance_envoy_influence(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.systems.diplomacy.envoy_influence[&actor], 1950);

    sim.game.players.get_mut(actor).unwrap().government_phase =
        c6_sim::government::GovernmentPhase::Anarchy {
            remaining_owner_settlements: 1,
        };
    assert_eq!(gain(&sim), 600);
    sim.game.districts.get_mut(quarter).unwrap().pillaged = true;
    assert_eq!(gain(&sim), 100);
    d::advance_envoy_influence(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.systems.diplomacy.envoy_influence[&actor], 2050);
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
            ..Governor::default()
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
    g.players.get_mut(actor).unwrap().gold.set_cents(100000);
    let ids: Vec<_> = g.players.get(cs).unwrap().units.clone();
    let legal_plots: Vec<_> = g
        .board
        .ids()
        .filter(|&plot| {
            let tile = g.board.get(plot).unwrap();
            tile.owner.is_none()
                && c6_sim::query::is_passable_land(tile)
                && g.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .take(ids.len())
        .collect();
    for (&id, plot) in ids.iter().zip(legal_plots) {
        g.units.get_mut(id).unwrap().plot = plot;
    }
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
        kind: DistrictKind::Campus,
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
            ..Governor::default()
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
        kind: DistrictKind::Aqueduct,
        plot: PlotId(1),
        ..District::default()
    });
    g.cities.get_mut(c).unwrap().districts.push(district);
    assert_eq!(d::city_housing(&r, &g, c), 2);
    assign(&mut g, GovernorKind::Amani);
    assert_eq!(d::spy_defense_levels(&g, c), 3);
}
#[test]
fn city_state_standings_and_private_diplomacy_follow_the_active_players_knowledge() {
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
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let foreign_city = sim.game.players.get(cs).unwrap().capital.unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.met.remove(&foreign);
    player.met.remove(&cs);
    player.envoys.insert(cs, 3);
    sim.game
        .players
        .get_mut(foreign)
        .unwrap()
        .envoys
        .insert(cs, 3);
    let view = sim.player_view().unwrap();
    assert!(view.owned_governor(GovernorKind::Magnus).is_none());
    assert!(view.city_loyalty(c).is_some());
    assert!(view.city_loyalty(foreign_city).is_none());
    assert!(view.city_state(cs).is_none());
    assert!(view.city_state_quest(cs).is_none());

    sim.game.players.get_mut(actor).unwrap().met.insert(cs);
    let view = sim.player_view().unwrap();
    let standings = view.city_state(cs).unwrap();
    assert_eq!(standings.highest_envoys, 3);
    assert_eq!(standings.tied_leaders, 2);
    assert!(standings.known_rival_envoys.is_empty());
    assert_eq!(standings.known_suzerain, None);
    assert_eq!(view.city_state_quest(cs), None);

    sim.game
        .players
        .get_mut(foreign)
        .unwrap()
        .envoys
        .insert(cs, 5);
    let standings = sim.player_view().unwrap().city_state(cs).unwrap();
    assert_eq!(standings.highest_envoys, 5);
    assert_eq!(standings.tied_leaders, 1);
    assert!(standings.known_rival_envoys.is_empty());
    assert_eq!(standings.known_suzerain, None);

    sim.game.players.get_mut(actor).unwrap().met.insert(foreign);
    let view = sim.player_view().unwrap();
    let standings = view.city_state(cs).unwrap();
    assert_eq!(standings.known_rival_envoys.get(&foreign), Some(&5));
    assert_eq!(standings.known_suzerain, Some(foreign));
    assert_eq!(view.city_state_quest(cs), None);

    sim.game.active_player = foreign;
    let view = sim.player_view().unwrap();
    let governor = view.owned_governor(GovernorKind::Magnus).unwrap();
    assert!(governor.promotions.contains("black_marketeer"));
    assert_eq!(
        view.city_state_quest(cs),
        Some(&d::Quest::TrainUnit("warrior".into()))
    );
}
#[test]
fn final_city_loss_clears_envoys_and_liberation_restores_era_suzerainty() {
    use c6_sim::systems::{CaptureDisposition, PendingCapture, SystemCommand};

    let (rules, game, _) = fixture();
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let actor = PlayerId(0);
    let cs = PlayerId(2);
    let city = sim.game.players.get(cs).unwrap().capital.unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .envoys
        .insert(cs, 8);
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .envoys
        .insert(cs, 7);
    engine::transfer_city(&sim.rules, &mut sim.game, city, actor).unwrap();
    assert!(!sim.game.players.get(cs).unwrap().alive);
    assert_eq!(d::suzerain(&sim.game, cs), None);
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .envoys
            .contains_key(&cs)
    );
    sim.game.world.era = Era::Renaissance;
    sim.game.active_player = actor;
    sim.game.systems.pending_captures.insert(
        city,
        PendingCapture {
            captor: actor,
            previous_owner: cs,
        },
    );
    sim.execute(
        actor,
        engine::Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Liberate,
        }),
    )
    .unwrap();
    assert!(sim.game.players.get(cs).unwrap().alive);
    assert_eq!(d::effective_envoys(&sim.game, actor, cs), 6);
    assert_eq!(d::suzerain(&sim.game, cs), Some(actor));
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

fn install_training_site(game: &mut Game, city: CityId, keys: &[&str]) -> DistrictId {
    let state = game.cities.get(city).unwrap();
    let owner = state.owner;
    let plot = game
        .board
        .neighbors(state.plot)
        .into_iter()
        .find(|&plot| {
            let tile = game.board.get(plot).unwrap();
            tile.city.is_none() && tile.district.is_none() && tile.owner.is_none()
        })
        .unwrap();
    let id = game.districts.insert(District {
        city,
        kind: DistrictKind::Encampment,
        plot,
        buildings: keys.iter().map(|&key| key.into()).collect(),
        ..District::default()
    });
    let state = game.cities.get_mut(city).unwrap();
    state.districts.push(id);
    state.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.district = Some(id);
    id
}

fn station_nihang(game: &mut Game, owner: PlayerId, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        plot,
        kind: "nihang".into(),
        hp: 100,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

#[test]
fn stock_nihang_strength_tracks_distinct_live_training_tiers_and_city_ownership() {
    use c6_sim::{query::unit_stats, tactics::city_defense_strength};

    let (rules, mut game, home) = fixture();
    let owner = game.cities.get(home).unwrap().owner;
    let rival = PlayerId(1);
    let center = game.cities.get(home).unwrap().plot;
    let nihang = station_nihang(&mut game, owner, center);
    let rival_nihang = station_nihang(&mut game, rival, PlotId(3));
    assert!(!d::citystate_unit_available(&game, owner, "nihang"));

    game.systems.diplomacy.nihang_training.insert(
        owner,
        ["barracks", "armory", "military_academy"]
            .map(str::to_owned)
            .into(),
    );
    let base_defense = city_defense_strength(&rules, &game, home);
    let assert_strength = |game: &Game, melee| {
        assert_eq!(unit_stats(&rules, game, nihang).unwrap().melee, melee);
        assert_eq!(d::nihang_strength(game, owner), melee);
        assert_eq!(
            city_defense_strength(&rules, game, home),
            base_defense + melee - 25
        );
    };
    assert_strength(&game, 25);

    let primary_city = add_city(&mut game, owner, PlotId(20), 1);
    let primary = install_training_site(
        &mut game,
        primary_city,
        &["barracks", "armory", "military_academy"],
    );
    let backup_city = add_city(&mut game, owner, PlotId(30), 1);
    let backup = install_training_site(&mut game, backup_city, &["basilikoi_paides"]);
    assert_strength(&game, 70);

    let primary_site = game.districts.get_mut(primary).unwrap();
    primary_site.pillaged = true;
    assert_strength(&game, 70);
    game.districts
        .get_mut(primary)
        .unwrap()
        .buildings
        .set_pillaged("barracks", true);
    assert_strength(&game, 70);

    let backup_site = game.districts.get_mut(backup).unwrap();
    backup_site.construction = ConstructionStatus::Placed;
    assert_strength(&game, 55);
    let backup_site = game.districts.get_mut(backup).unwrap();
    backup_site.construction = ConstructionStatus::Complete;
    backup_site.buildings.set_pillaged("basilikoi_paides", true);
    assert_strength(&game, 55);
    game.districts
        .get_mut(backup)
        .unwrap()
        .buildings
        .set_pillaged("basilikoi_paides", false);
    assert_strength(&game, 70);

    engine::transfer_city(&rules, &mut game, primary_city, rival).unwrap();
    game.players
        .get_mut(owner)
        .unwrap()
        .cities
        .push(primary_city);
    assert_strength(&game, 40);
    assert_eq!(unit_stats(&rules, &game, rival_nihang).unwrap().melee, 55);

    let buildings = &mut game.districts.get_mut(backup).unwrap().buildings;
    buildings.remove("basilikoi_paides");
    buildings.install("stable".into());
    assert_strength(&game, 25);
}

#[test]
fn authored_nihang_strength_uses_saved_milestones() {
    let (mut rules, mut game, home) = fixture();
    rules.id = "authored_nihang_training".into();
    game.ruleset_id.clone_from(&rules.id);
    let owner = game.cities.get(home).unwrap().owner;
    let center = game.cities.get(home).unwrap().plot;
    let nihang = station_nihang(&mut game, owner, center);
    install_training_site(&mut game, home, &["basilikoi_paides", "armory"]);
    let strength = |game: &Game| {
        c6_sim::query::unit_stats(&rules, game, nihang)
            .unwrap()
            .melee
    };
    assert_eq!(strength(&game), 25);

    d::on_citystate_building_completed(&mut game, owner, "military_academy");
    let saved = serde_json::to_string(&game.systems.diplomacy).unwrap();
    game.systems.diplomacy = serde_json::from_str(&saved).unwrap();
    assert_eq!(strength(&game), 40);
}

#[test]
fn stock_nihang_purchase_records_current_strength_once() {
    use c6_sim::{production, query, tactics::RepairTarget};

    let (rules, mut game, city) = fixture();
    let owner = game.cities.get(city).unwrap().owner;
    let center = game.cities.get(city).unwrap().plot;
    let lahore = PlayerId(2);
    let state = game.systems.diplomacy.city_states.get_mut(&lahore).unwrap();
    state.identity = CityStateIdentity::Other("lahore".into());
    state.category = d::city_state_definition("lahore").unwrap().category;
    let player = game.players.get_mut(owner).unwrap();
    player.envoys.insert(lahore, 3);
    player.faith = 100_000.into();
    game.board.get_mut(center).unwrap().terrain = Terrain::Grassland;
    let district = install_training_site(&mut game, city, &["barracks", "armory"]);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("armory", true);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    assert!(d::citystate_unit_available(&sim.game, owner, "nihang"));
    sim.execute(
        owner,
        engine::Command::Purchase {
            city,
            item: Production::Unit("nihang".into()),
            currency: engine::Currency::Faith,
        },
    )
    .unwrap();
    let nihang = sim
        .game
        .units
        .iter()
        .find_map(|(id, unit)| (unit.owner == owner && unit.kind == "nihang").then_some(id))
        .unwrap();
    let assert_strengths = |sim: &Simulator, live| {
        assert_eq!(
            query::unit_stats(&sim.rules, &sim.game, nihang)
                .unwrap()
                .melee,
            live
        );
        assert_eq!(sim.game.systems.tactics.strongest_melee[&owner], 40);
    };
    assert_strengths(&sim, 40);

    let player = sim.game.players.get_mut(owner).unwrap();
    player.envoys.remove(&lahore);
    player.technologies.insert("military_engineering".into());
    assert!(!d::citystate_unit_available(&sim.game, owner, "nihang"));
    let repair = Production::Repair(RepairTarget::Building {
        district,
        building: "armory".into(),
    });
    sim.execute(
        owner,
        engine::Command::SetProduction {
            city,
            production: repair.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &repair).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new(),
    ));
    assert_strengths(&sim, 55);

    let buildings = &mut sim.game.districts.get_mut(district).unwrap().buildings;
    buildings.set_pillaged("barracks", true);
    buildings.set_pillaged("armory", true);
    assert_strengths(&sim, 25);
}
