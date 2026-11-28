use c6_sim::model::DistrictKind;
#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::{
    diplomacy,
    engine::{self, AttackMode, AttackTarget, Command, Error, Obligation, Simulator},
    espionage::{self, Mission, MissionState, Promotion, Spy},
    ids::*,
    model::{
        City, Diplomacy, Improvement, ImprovementOwnership, Player, PlayerKind, StandingOrder,
        Terrain, WonderLayout, WonderSite,
    },
    production::ConstructionStatus,
    systems::{CaptureDisposition, SystemCommand},
};
use support::{activate, attack, center, fixture, unit};

fn capture(sim: &mut Simulator, actor: PlayerId, city: CityId) -> UnitId {
    let target = sim.game.cities.get_mut(city).unwrap();
    target.hp = 1;
    let plot = target.plot;
    let from = sim.game.board.neighbors(plot)[0];
    let attacker = unit(sim, actor.0, "warrior", from);
    activate(sim, actor);
    sim.execute(
        actor,
        attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().owner, actor);
    attacker
}

fn keep(sim: &mut Simulator, actor: PlayerId, city: CityId) {
    sim.execute(
        actor,
        Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Keep,
        }),
    )
    .unwrap();
}

fn add_major(sim: &mut Simulator) -> PlayerId {
    sim.game.players.insert(Player {
        kind: PlayerKind::Major,
        alive: true,
        civilization: "rome".into(),
        leader: "trajan".into(),
        government: "chiefdom".into(),
        government_history: c6_sim::government::initial_history("chiefdom"),
        ..Default::default()
    })
}

#[test]
fn stock_city_capture_displaces_spies_from_rebuilt_territory() {
    let (mut sim, home, city, _, _) = fixture_without_domination();
    let [recipient, departing] = [0, 1].map(PlayerId);
    let outsider = add_major(&mut sim);
    c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, outsider);
    // The third Major still has a Settler but has no capital to receive its Spy.
    unit(&mut sim, outsider.0, "settler", PlotId(175));
    let new_capital = sim.game.players.get(departing).unwrap().cities[1];
    for (owner, capital) in [(recipient, home), (departing, city)] {
        sim.game.players.get_mut(owner).unwrap().capital = Some(capital);
    }
    let plaza = support::district(
        &sim.rules,
        &mut sim.game,
        city,
        DistrictKind::GovernmentPlaza.as_str(),
        PlotId(40),
        true,
    );
    let target = sim.game.cities.get(city).unwrap().plot;
    let home_plot = sim.game.cities.get(home).unwrap().plot;
    let replacement_plot = sim.game.cities.get(new_capital).unwrap().plot;
    let new_claim = PlotId(23);
    assert!(
        !sim.game
            .cities
            .get(city)
            .unwrap()
            .territory
            .contains(&new_claim)
    );
    assert!(sim.game.board.get(new_claim).unwrap().owner.is_none());

    let mut ready_spy = |owner: PlayerId, plot, city, host| {
        let id = unit(&mut sim, owner.0, "spy", plot);
        sim.game.systems.espionage.spies.insert(
            id,
            Spy {
                owner,
                level: 1,
                promotions: [Promotion::Disguise].into(),
                promotion_pending: false,
                promotion_offers: Vec::new(),
                sources_until: 0,
                status: MissionState::Ready { city, owner: host },
                intel: Vec::new(),
            },
        );
        id
    };
    let active = ready_spy(departing, replacement_plot, city, departing);
    let ready = ready_spy(recipient, home_plot, city, departing);
    let elsewhere = ready_spy(departing, target, new_capital, departing);
    espionage::apply(
        &sim.rules,
        &mut sim.game,
        departing,
        espionage::Command::Start {
            spy: active,
            mission: Mission::Counterspy,
            district: Some(plaza),
        },
    );
    for id in [active, ready, elsewhere] {
        sim.game.units.get_mut(id).unwrap().standing_order = StandingOrder::Sleep;
    }
    let without_capital = unit(&mut sim, outsider.0, "spy", new_claim);
    let traveling = unit(&mut sim, departing.0, "spy", target);
    espionage::apply(
        &sim.rules,
        &mut sim.game,
        departing,
        espionage::Command::Travel {
            spy: traveling,
            city,
        },
    );
    let travel = sim.game.systems.espionage.spies[&traveling].status.clone();

    capture(&mut sim, recipient, city);
    keep(&mut sim, recipient, city);
    assert!(!sim.game.districts.contains(plaza));
    assert!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .territory
            .contains(&new_claim)
    );
    let restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    for game in [&sim.game, &restored.game] {
        assert_eq!(
            game.players.get(departing).unwrap().capital,
            Some(new_capital)
        );
        for (id, owner, city) in [(active, departing, new_capital), (ready, recipient, home)] {
            let unit = game.units.get(id).unwrap();
            let spy = &game.systems.espionage.spies[&id];
            assert_eq!(spy.status, MissionState::Ready { city, owner });
            assert_eq!(spy.level, 1);
            assert_eq!(spy.promotions, [Promotion::Disguise].into());
            assert_eq!(unit.plot, game.cities.get(city).unwrap().plot);
            assert_eq!(unit.standing_order, StandingOrder::None);
        }
        assert_eq!(
            game.systems.espionage.spies[&elsewhere].status,
            MissionState::Ready {
                city: new_capital,
                owner: departing
            }
        );
        assert_eq!(
            game.units.get(elsewhere).unwrap().standing_order,
            StandingOrder::Sleep
        );
        assert_eq!(game.systems.espionage.spies[&traveling].status, travel);
        assert!(!game.units.contains(without_capital));
        assert!(!game.systems.espionage.spies.contains_key(&without_capital));
        let units = serde_json::to_value(&game.units).unwrap();
        assert!(
            units["owner_rosters"][outsider.0.to_string()]["slots"]
                .as_array()
                .unwrap()
                .iter()
                .any(|slot| slot["id"] == without_capital.0)
        );
    }
}

fn fixture_without_domination() -> (Simulator, CityId, CityId, DistrictId, DistrictId) {
    let (mut sim, home, city, first, second) = fixture();
    crate::disable_domination(&mut sim.game);
    (sim, home, city, first, second)
}

fn mark_occupied(sim: &mut Simulator, city: CityId, founder: PlayerId, previous: PlayerId) {
    let state = sim.game.cities.get_mut(city).unwrap();
    state.founder = founder;
    state.occupied = true;
    state.owner_before_occupation = Some(previous);
    sim.game.systems.diplomacy.occupations.insert(
        city,
        diplomacy::Occupation {
            occupier: state.owner,
            victim: previous,
            grievances: 0,
        },
    );
}

#[test]
fn nonmajor_city_combat_agrees_between_attack_and_move_to() {
    let defender = PlayerId(1);
    for kind in [PlayerKind::CityState, PlayerKind::FreeCities] {
        for original_capital in [false, true] {
            let (mut direct, _, city, first, second) = fixture_without_domination();
            let actor = if kind == PlayerKind::FreeCities {
                direct
                    .game
                    .players
                    .iter()
                    .find(|(_, player)| player.kind == kind)
                    .unwrap()
                    .0
            } else {
                direct.game.players.insert(Player {
                    kind,
                    alive: true,
                    government: "chiefdom".into(),
                    government_history: c6_sim::government::initial_history("chiefdom"),
                    ..Default::default()
                })
            };
            direct.game.diplomacy.relation_mut(actor, defender).at_war = true;
            let [mine, fort] = [40, 54].map(PlotId);
            let state = direct.game.cities.get_mut(city).unwrap();
            state.hp = 1;
            state.territory.extend([mine, fort]);
            let plot = state.plot;
            let territory = state.territory.clone();
            for (site, kind, pillaged) in [(mine, "mine", true), (fort, "fort", false)] {
                let tile = direct.game.board.get_mut(site).unwrap();
                tile.owner = Some(defender);
                tile.improvement = Some(Improvement {
                    kind: kind.into(),
                    pillaged,
                });
            }
            let foreign = PlayerId(0);
            direct.game.systems.improvement_ownership.insert(
                fort,
                ImprovementOwnership {
                    kind: "fort".into(),
                    owner: Some(foreign),
                    original_builder: Some(foreign),
                },
            );
            assert_eq!(direct.game.improvement_owner(fort), Some(foreign));
            let center = center(&direct.game, city);
            if original_capital {
                let player = direct.game.players.get_mut(defender).unwrap();
                player.capital = Some(city);
                player.capital_identity = Some(c6_sim::capital::CapitalIdentity {
                    first_founded_plot: plot,
                    domination_city: city,
                });
            }
            let from = direct
                .game
                .board
                .neighbors(plot)
                .into_iter()
                .find(|p| {
                    direct.game.board.get(*p).unwrap().district.is_none()
                        && !direct.game.systems.npc.villages.contains(p)
                })
                .unwrap();
            let attacker = unit(&mut direct, actor.0, "warrior", from);
            activate(&mut direct, actor);
            let mut route = Simulator {
                rules: direct.rules.clone(),
                game: direct.game.clone(),
            };
            let attack = attack(attacker, AttackTarget::City(city), AttackMode::Melee);
            let move_to = Command::MoveTo {
                unit: attacker,
                destination: plot,
            };
            for (sim, command) in [(&mut direct, attack), (&mut route, move_to)] {
                assert!(sim.player_view().unwrap().allows(&command).unwrap());
                let report = sim.execute(actor, command).unwrap();
                let destroyed = format!("City {} destroyed in combat", city.0);
                assert_eq!(
                    report
                        .events
                        .iter()
                        .filter(|event| **event == destroyed)
                        .count(),
                    usize::from(!original_capital),
                );
                assert!(sim.game.systems.pending_captures.is_empty());
                assert!(sim.game.systems.diplomacy.conquests.is_empty());
                assert!(sim.game.players.get(actor).unwrap().cities.is_empty());
                if original_capital {
                    let state = sim.game.cities.get(city).unwrap();
                    assert_eq!((state.owner, state.hp), (defender, 1));
                    assert_eq!(sim.game.units.get(attacker).unwrap().plot, from);
                    assert!(sim.game.board.get(mine).unwrap().improvement.is_some());
                    assert_eq!(sim.game.improvement_owner(fort), Some(foreign));
                } else {
                    assert!(!sim.game.cities.contains(city));
                    assert!(
                        !sim.game
                            .players
                            .get(defender)
                            .unwrap()
                            .cities
                            .contains(&city)
                    );
                    for district in [center, first, second] {
                        assert!(!sim.game.districts.contains(district));
                    }
                    for &plot in &territory {
                        let tile = sim.game.board.get(plot).unwrap();
                        assert_eq!((tile.owner, tile.city, tile.district), (None, None, None));
                        assert!(tile.improvement.is_none());
                    }
                    assert!(!sim.game.systems.improvement_ownership.contains_key(&fort));
                    assert_eq!(sim.game.units.get(attacker).unwrap().plot, plot);
                }
                assert_eq!(sim.game.units.get(attacker).unwrap().attacks_remaining, 0);
            }
            assert_eq!(route.game.rng, direct.game.rng);
        }
    }
}

#[test]
fn nonmajor_city_destruction_clears_only_defending_units_at_eligible_sites() {
    assert_city_capture_garrison_cleanup(PlayerKind::CityState);
}

#[test]
fn major_city_capture_clears_only_defending_units_at_eligible_sites() {
    assert_city_capture_garrison_cleanup(PlayerKind::Major);
}

fn assert_city_capture_garrison_cleanup(attacker_kind: PlayerKind) {
    let (mut sim, _, city, first, second) = fixture_without_domination();
    let actor = PlayerId(0);
    let defender = PlayerId(1);
    let third_party = add_major(&mut sim);
    let captor = sim.game.players.get_mut(actor).unwrap();
    captor.kind = attacker_kind;
    captor.civilization = "greece".into();
    captor.leader = "gorgo".into();
    let culture_overflow = captor.civic_research.overflow;
    sim.game.diplomacy.relation_mut(actor, third_party).at_war = true;
    let city_plot = sim.game.cities.get(city).unwrap().plot;
    let first_plot = sim.game.districts.get(first).unwrap().plot;
    let pillaged_plot = sim.game.districts.get(second).unwrap().plot;
    let campus_plot = PlotId(40);
    support::district(
        &sim.rules,
        &mut sim.game,
        city,
        DistrictKind::Campus.as_str(),
        campus_plot,
        true,
    );
    let zero_hp_plot = PlotId(56);
    let zero_hp_site = support::district(
        &sim.rules,
        &mut sim.game,
        city,
        DistrictKind::Encampment.as_str(),
        zero_hp_plot,
        true,
    );
    c6_sim::fortifications::set_inner(
        &mut sim.game,
        c6_sim::fortifications::FortifiedSiteId::District(zero_hp_site),
        0,
    );
    let first = sim.game.districts.get_mut(first).unwrap();
    first.construction = ConstructionStatus::Placed;
    sim.game.districts.get_mut(second).unwrap().pillaged = true;
    let from = sim
        .game
        .board
        .neighbors(city_plot)
        .into_iter()
        .find(|p| {
            sim.game.board.get(*p).unwrap().district.is_none()
                && !sim.game.systems.npc.villages.contains(p)
        })
        .unwrap();
    let attacker = unit(&mut sim, actor.0, "warrior", from);
    let prophet = unit(&mut sim, defender.0, "great_prophet", first_plot);
    sim.game.units.get_mut(prophet).unwrap().charges = 1;
    let retreat_city = sim.game.players.get(defender).unwrap().cities[1];
    let retreat_plot = sim.game.cities.get(retreat_city).unwrap().plot;
    sim.game.players.get_mut(defender).unwrap().capital = Some(city);
    let religious = unit(&mut sim, defender.0, "apostle", first_plot);
    let trader = unit(&mut sim, defender.0, "trader", first_plot);
    let spy = unit(&mut sim, defender.0, "spy", first_plot);
    let outsider = unit(&mut sim, third_party.0, "scout", first_plot);
    let pillaged_guard = unit(&mut sim, defender.0, "warrior", pillaged_plot);
    let campus_guard = unit(&mut sim, defender.0, "warrior", campus_plot);
    let zero_hp_guard = unit(&mut sim, defender.0, "warrior", zero_hp_plot);
    sim.game.cities.get_mut(city).unwrap().hp = 1;

    let command = attack(attacker, AttackTarget::City(city), AttackMode::Melee);
    let mut builder_entered_last = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    let prophet_first = unit(
        &mut builder_entered_last,
        defender.0,
        "great_prophet",
        city_plot,
    );
    builder_entered_last
        .game
        .units
        .get_mut(prophet_first)
        .unwrap()
        .charges = 1;
    let prophet_definition = "confucius";
    builder_entered_last
        .game
        .systems
        .culture
        .people
        .push(c6_sim::culture::Person {
            definition: prophet_definition.into(),
            owner: defender,
            charges: 0,
            location: c6_sim::culture::PersonLocation::Unit(prophet_first),
            activations: 0,
            charge_grants: Default::default(),
        });
    let builder_last = unit(&mut builder_entered_last, defender.0, "builder", city_plot);
    activate(&mut builder_entered_last, actor);
    let builder = unit(&mut sim, defender.0, "builder", city_plot);
    sim.game.units.get_mut(builder).unwrap().charges = 2;
    sim.game.units.get_mut(builder).unwrap().hp = 74;
    let guard = unit(&mut sim, defender.0, "warrior", city_plot);
    activate(&mut sim, actor);

    let report = sim.execute(actor, command.clone()).unwrap();
    assert_garrison_capture_disposition(&sim, attacker_kind, city, actor, defender);
    assert_eq!(
        sim.game.players.get(actor).unwrap().civic_research.overflow,
        culture_overflow,
        "garrison casualties must not award Thermopylae Culture"
    );
    for lost in [builder, guard, religious, trader, zero_hp_guard] {
        assert!(!sim.game.units.contains(lost));
    }
    let spy_plot = if attacker_kind == PlayerKind::Major {
        retreat_plot
    } else {
        first_plot
    };
    for (survivor, plot) in [
        (prophet, retreat_plot),
        (spy, spy_plot),
        (outsider, first_plot),
        (pillaged_guard, pillaged_plot),
        (campus_guard, campus_plot),
    ] {
        assert_eq!(sim.game.units.get(survivor).unwrap().plot, plot);
    }
    let (captured_id, captured) = sim
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == actor && unit.kind == "builder")
        .unwrap();
    assert_eq!(captured.plot, city_plot);
    assert_eq!((captured.hp, captured.charges), (74, 2));
    assert!(captured.movement.is_empty());
    assert_eq!(
        sim.game.systems.tactics.civilian_origins.get(&captured_id),
        Some(&defender)
    );
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| *e == "civilian captured")
            .count(),
        1
    );
    assert_eq!(sim.game.units.get(attacker).unwrap().plot, city_plot);

    let report = builder_entered_last.execute(actor, command).unwrap();
    assert_garrison_capture_disposition(
        &builder_entered_last,
        attacker_kind,
        city,
        actor,
        defender,
    );
    assert!(!builder_entered_last.game.units.contains(builder_last));
    assert_eq!(
        builder_entered_last
            .game
            .units
            .get(prophet_first)
            .unwrap()
            .plot,
        retreat_plot
    );
    let replacement_failed = report
        .events
        .iter()
        .position(|event| {
            event == "hostile civilian removed because the replacement could not be placed"
        })
        .unwrap();
    let prophet_retreated = report
        .events
        .iter()
        .position(|event| event == &format!("great person {prophet_definition} retreated"))
        .unwrap();
    assert!(replacement_failed < prophet_retreated);
    // A friendly Prophet can share the destination of a forced retreat.
    assert_eq!(
        builder_entered_last.game.units.get(prophet).unwrap().plot,
        retreat_plot
    );
}

fn assert_garrison_capture_disposition(
    sim: &Simulator,
    attacker_kind: PlayerKind,
    city: CityId,
    actor: PlayerId,
    defender: PlayerId,
) {
    if attacker_kind == PlayerKind::Major {
        assert_eq!(sim.game.cities.get(city).unwrap().owner, actor);
        let pending = &sim.game.systems.pending_captures[&city];
        assert_eq!((pending.captor, pending.previous_owner), (actor, defender));
    } else {
        assert!(!sim.game.cities.contains(city));
        assert!(sim.game.systems.pending_captures.is_empty());
    }
}

#[test]
fn founder_recapturing_from_an_occupation_of_their_own_city_keeps_it_automatically() {
    let (mut sim, _, city, _, _) = fixture_without_domination();
    let (actor, occupier) = (PlayerId(0), PlayerId(1));
    mark_occupied(&mut sim, city, actor, actor);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .capture_grievance_penalties = Some([(actor, 75)].into());

    capture(&mut sim, actor, city);

    let captured = sim.game.cities.get(city).unwrap();
    assert!(!captured.occupied);
    assert_eq!(captured.owner_before_occupation, Some(actor));
    assert!(
        captured
            .capture_grievance_penalties
            .as_ref()
            .unwrap()
            .is_empty()
    );
    assert!(!sim.game.systems.pending_captures.contains_key(&city));
    assert!(!sim.game.systems.diplomacy.occupations.contains_key(&city));
    assert!(sim.game.systems.diplomacy.grievances.is_empty());
    let view = sim.player_view().unwrap();
    assert!(!view.obligations().contains(&Obligation::CapturedCity(city)));
    assert_eq!(view.captured_city_dispositions(city).count(), 0);
    let report = view.conquest_reports().next().unwrap();
    assert_eq!((report.conqueror, report.victim), (actor, occupier));
    assert_eq!(
        sim.validate(
            actor,
            &Command::System(SystemCommand::ResolveCapturedCity {
                city,
                disposition: CaptureDisposition::Keep,
            }),
        ),
        Err(Error::Invalid("city has no pending disposition".into())),
    );
}

#[test]
fn nonfounder_recapturing_their_occupied_city_must_choose_and_cannot_raze() {
    let (mut sim, _, city, _, _) = fixture();
    let (actor, occupier) = (PlayerId(0), PlayerId(1));
    let founder = add_major(&mut sim);
    mark_occupied(&mut sim, city, founder, actor);
    // An older occupied city can carry its former owner only in the occupation record.
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .owner_before_occupation = None;
    let ally = add_major(&mut sim);
    let friend = add_major(&mut sim);
    let unknown_ally = add_major(&mut sim);
    for observer in [ally, friend] {
        sim.game
            .players
            .get_mut(observer)
            .unwrap()
            .met
            .insert(actor);
    }
    sim.game.diplomacy.relation_mut(ally, actor).alliance = true;
    sim.game.diplomacy.relation_mut(friend, actor).friendship = true;
    sim.game
        .diplomacy
        .relation_mut(unknown_ally, actor)
        .alliance = true;

    capture(&mut sim, actor, city);

    let captured = sim.game.cities.get(city).unwrap();
    assert!(!captured.occupied);
    assert_eq!(captured.owner_before_occupation, Some(actor));
    let pending = &sim.game.systems.pending_captures[&city];
    assert_eq!(pending.previous_owner, occupier);
    let view = sim.player_view().unwrap();
    assert!(view.obligations().contains(&Obligation::CapturedCity(city)));
    assert_eq!(
        view.captured_city_dispositions(city).collect::<Vec<_>>(),
        [CaptureDisposition::Keep, CaptureDisposition::Liberate],
    );
    assert_eq!(
        sim.execute(actor, Command::EndTurn).unwrap_err(),
        Error::Invalid("resolve captured city disposition before End Turn".into()),
    );
    assert_eq!(
        sim.execute(
            actor,
            Command::System(SystemCommand::ResolveCapturedCity {
                city,
                disposition: CaptureDisposition::Raze,
            }),
        )
        .unwrap_err(),
        Error::Invalid("city disposition unavailable".into()),
    );

    keep(&mut sim, actor, city);

    assert!(!sim.game.cities.get(city).unwrap().occupied);
    assert!(!sim.game.systems.pending_captures.contains_key(&city));
    assert!(!sim.game.systems.diplomacy.occupations.contains_key(&city));
    let amount = 75;
    assert_eq!(diplomacy::grievances(&sim.game, ally, actor), amount / 2);
    assert_eq!(diplomacy::grievances(&sim.game, friend, actor), amount / 4);
    for observer in [actor, occupier, founder, unknown_ally] {
        assert_eq!(diplomacy::grievances(&sim.game, observer, actor), 0);
    }
}

#[test]
fn founder_recapturing_another_players_occupied_city_can_only_keep() {
    for (at_war, met) in [(false, false), (false, true), (true, true)] {
        let (mut sim, _, city, _, _) = fixture();
        let (actor, occupier) = (PlayerId(0), PlayerId(1));
        let previous = add_major(&mut sim);
        mark_occupied(&mut sim, city, actor, previous);
        if met {
            sim.game
                .players
                .get_mut(previous)
                .unwrap()
                .met
                .insert(actor);
        }
        sim.game.diplomacy.relation_mut(actor, previous).at_war = at_war;
        sim.game.systems.diplomacy.wars.insert(
            c6_sim::model::Diplomacy::key(actor, previous),
            diplomacy::War {
                aggressor: actor,
                started: sim.game.turn,
                casus_belli: diplomacy::CasusBelli::HolyWar,
                kind: Default::default(),
            },
        );

        capture(&mut sim, actor, city);

        let captured = sim.game.cities.get(city).unwrap();
        assert_eq!(captured.owner_before_occupation, Some(previous));
        assert!(!captured.occupied);
        let view = sim.player_view().unwrap();
        assert!(view.obligations().contains(&Obligation::CapturedCity(city)));
        assert_eq!(
            view.captured_city_dispositions(city).collect::<Vec<_>>(),
            [CaptureDisposition::Keep],
        );

        keep(&mut sim, actor, city);

        assert_eq!(sim.game.cities.get(city).unwrap().occupied, at_war);
        let occupation = sim.game.systems.diplomacy.occupations.get(&city);
        assert_eq!(occupation.map(|o| o.victim), at_war.then_some(previous));
        assert_eq!(diplomacy::grievances(&sim.game, occupier, actor), 0);
        assert_eq!(
            diplomacy::grievances(&sim.game, previous, actor),
            match (at_war, met) {
                (true, _) => 25,
                (false, true) => 75,
                (false, false) => 0,
            },
        );
    }
}

#[test]
fn razing_an_occupied_city_attributes_grievances_to_its_saved_owner() {
    let (mut sim, _, city, _, _) = fixture();
    let (actor, occupier) = (PlayerId(0), PlayerId(1));
    let previous = add_major(&mut sim);
    mark_occupied(&mut sim, city, occupier, previous);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .capture_grievance_penalties = Some([(previous, 90)].into());
    sim.game
        .players
        .get_mut(previous)
        .unwrap()
        .met
        .insert(actor);

    capture(&mut sim, actor, city);

    let captured = sim.game.cities.get(city).unwrap();
    assert_eq!(captured.owner_before_occupation, Some(previous));
    assert!(
        captured
            .capture_grievance_penalties
            .as_ref()
            .unwrap()
            .is_empty()
    );
    let view = sim.player_view().unwrap();
    assert!(
        view.captured_city_dispositions(city)
            .any(|d| d == CaptureDisposition::Raze)
    );
    assert_eq!(view.conquest_reports().next().unwrap().victim, occupier);

    sim.execute(
        actor,
        Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Raze,
        }),
    )
    .unwrap();

    assert!(!sim.game.cities.contains(city));
    assert_eq!(diplomacy::grievances(&sim.game, occupier, actor), 0);
    assert_eq!(diplomacy::grievances(&sim.game, previous, actor), 225);
    assert!(
        sim.game
            .systems
            .diplomacy
            .grievances
            .iter()
            .all(|event| event.reason != "city ceded")
    );
}

#[test]
fn a_city_held_through_two_captures_is_ceded_by_the_owner_before_occupation() {
    let (mut sim, _, city, _, _) = fixture_without_domination();
    let [captor, occupier] = [0, 1].map(PlayerId);
    let prior_owner = add_major(&mut sim);
    mark_occupied(&mut sim, city, occupier, prior_owner);
    sim.game
        .players
        .get_mut(prior_owner)
        .unwrap()
        .met
        .insert(captor);
    capture(&mut sim, captor, city);
    keep(&mut sim, captor, city);
    assert_eq!(diplomacy::grievances(&sim.game, prior_owner, captor), 75);
    assert!(!sim.game.cities.get(city).unwrap().occupied);
    assert!(
        sim.game
            .systems
            .diplomacy
            .grievance_occupations
            .as_ref()
            .is_some_and(|pairs| pairs.contains(&diplomacy::directed_key(captor, prior_owner)))
    );

    let cede = diplomacy::Command::Propose {
        target: captor,
        give: diplomacy::Terms {
            ceded_cities: vec![city],
            ..Default::default()
        },
        receive: Default::default(),
        duration: 10,
    };
    assert!(diplomacy::apply_checked(&sim.rules, &mut sim.game, occupier, cede.clone()).is_err());
    diplomacy::apply_checked(&sim.rules, &mut sim.game, prior_owner, cede).unwrap();
    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        captor,
        diplomacy::Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().owner, captor);
    assert_eq!(diplomacy::grievances(&sim.game, prior_owner, captor), 150);
    assert_eq!(diplomacy::grievances(&sim.game, occupier, captor), 0);
}

#[test]
fn keeping_the_final_city_does_not_flag_occupation_of_the_defeated_owner() {
    let (mut sim, _, city, _, _) = fixture_without_domination();
    let (captor, previous) = (PlayerId(0), PlayerId(1));
    let spare = sim.game.players.get(previous).unwrap().cities[1];
    engine::transfer_city(&sim.rules, &mut sim.game, spare, captor).unwrap();
    capture(&mut sim, captor, city);
    assert!(!sim.game.players.get(previous).unwrap().alive);

    keep(&mut sim, captor, city);

    assert!(
        !sim.game
            .systems
            .diplomacy
            .grievance_occupations
            .as_ref()
            .is_some_and(|pairs| pairs.contains(&diplomacy::directed_key(captor, previous)))
    );
}

#[test]
fn keep_uses_legacy_pending_owner_and_distinguishes_a_surviving_city_state() {
    for last_city in [false, true] {
        let (mut sim, _, city, _, _) = fixture_without_domination();
        let (actor, previous) = (PlayerId(0), PlayerId(1));
        let owner = sim.game.players.get_mut(previous).unwrap();
        owner.kind = PlayerKind::CityState;
        owner.met.insert(actor);
        if last_city {
            // A city-state can own multiple cities in the simulator.
            let spare = owner.cities[1];
            engine::transfer_city(&sim.rules, &mut sim.game, spare, actor).unwrap();
        }
        capture(&mut sim, actor, city);
        let captured = sim.game.cities.get_mut(city).unwrap();
        captured.owner_before_occupation = None;

        keep(&mut sim, actor, city);

        let kept = sim.game.cities.get(city).unwrap();
        assert_eq!(kept.occupied, !last_city);
        assert_eq!(kept.owner_before_occupation, Some(previous));
        assert_eq!(diplomacy::grievances(&sim.game, previous, actor), 0);
    }
}

#[test]
fn stock_warrior_melee_matches_recorded_capture_and_keep_settlement() {
    use c6_sim::{
        MovementPoints,
        capital::CapitalIdentity,
        environment,
        fortifications::{self, FortifiedSiteId},
        geography::ContinentId,
        setup::{DifficultySettings, GameDifficulty, GameSpeed, StartEra},
    };

    let (mut sim, american_capital, japanese_capital, _, _) = fixture();
    let (america, japan) = (PlayerId(0), PlayerId(1));
    for (id, civilization, leader, capital, rival) in [
        (
            america,
            "america",
            // Rough Rider Teddy carries the recording's Roosevelt Corollary bonus.
            "rough_rider_teddy",
            american_capital,
            japan,
        ),
        (japan, "japan", "hojo_tokimune", japanese_capital, america),
    ] {
        let city = sim.game.cities.get_mut(capital).unwrap();
        // Keep Grievances scale with the average city population.
        city.population = 1;
        let home = city.plot;
        let player = sim.game.players.get_mut(id).unwrap();
        player.civilization = civilization.into();
        player.leader = leader.into();
        player.capital = Some(capital);
        player.capital_identity = Some(CapitalIdentity {
            first_founded_plot: home,
            domination_city: capital,
        });
        player.met.insert(rival);
    }
    sim.game.world.difficulty = Some(DifficultySettings {
        level: GameDifficulty::Prince,
        human_player: america,
    });
    assert_eq!(
        environment::speed_percent(&sim.game),
        GameSpeed::Standard.percent()
    );
    assert_eq!(sim.game.world.start_era, StartEra::Ancient);
    assert_eq!(sim.game.turn, 1);

    let city = sim.game.players.get(japan).unwrap().cities[1];
    let district = center(&sim.game, city);
    let previous = sim.game.cities.get(city).unwrap().plot;
    let old_tile = sim.game.board.get_mut(previous).unwrap();
    old_tile.city = None;
    old_tile.district = None;
    old_tile.owner = None;
    // Transpose the recorded (29, 0) edge neighborhood onto this smaller board.
    let plot = PlotId(13);
    let origin = PlotId(29);
    let inherited = [
        PlotId(12),
        plot,
        PlotId(14),
        PlotId(27),
        PlotId(28),
        origin,
        PlotId(45),
    ];
    let newly_claimed = PlotId(46);
    let target = sim.game.cities.get_mut(city).unwrap();
    target.population = 1;
    target.plot = plot;
    target.territory = inherited.into();
    sim.game.districts.get_mut(district).unwrap().plot = plot;
    for location in inherited {
        sim.game.board.get_mut(location).unwrap().owner = Some(japan);
    }
    let center = sim.game.board.get_mut(plot).unwrap();
    center.city = Some(city);
    center.district = Some(district);
    sim.game.systems.npc.villages.clear();

    // Reproduce the recorded frontier. Crabs rank first, then three Snow Hills
    // tie after that inherited Coast plot is annexed.
    sim.game.board.get_mut(PlotId(27)).unwrap().resource = Some("crabs".into());
    for coast in [11, 15, 26, 27, 30, 43].map(PlotId) {
        sim.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    }
    for location in [origin, plot, PlotId(44), PlotId(45), newly_claimed] {
        let tile = sim.game.board.get_mut(location).unwrap();
        tile.terrain = Terrain::Snow;
        tile.hills = true;
    }
    sim.game.board.get_mut(origin).unwrap().resource = Some("copper".into());
    let nena = ContinentId(0);
    let geography = &mut sim.game.systems.geography;
    geography.continent_names.insert(nena, "Nena".into());
    geography.continents.extend(
        [
            sim.game.cities.get(american_capital).unwrap().plot,
            sim.game.cities.get(japanese_capital).unwrap().plot,
            origin,
            plot,
        ]
        .map(|plot| (plot, nena)),
    );
    sim.game.systems.tactics.strongest_melee.insert(japan, 20);
    activate(&mut sim, america);
    sim.game.diplomacy.relation_mut(america, japan).at_war = false;
    sim.execute(
        america,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::DeclareWar {
            target: japan,
            casus_belli: diplomacy::CasusBelli::Surprise,
        })),
    )
    .unwrap();

    // The recording created the Warrior on the approach plot and reduced the
    // city's health after declaring war.
    let attacker = unit(&mut sim, america.0, "warrior", origin);
    sim.game.cities.get_mut(city).unwrap().hp = 1;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let city_state = |sim: &Simulator| {
        let state = sim.game.cities.get(city).unwrap();
        let center =
            fortifications::site(&sim.rules, &sim.game, FortifiedSiteId::City(city)).unwrap();
        (
            (state.owner, state.founder, state.owner_before_occupation),
            (state.population, state.loyalty_units()),
            (center.inner_hp, center.inner_max, center.capacity),
        )
    };
    let warrior_state = |sim: &Simulator| {
        let warrior = sim.game.units.get(attacker).unwrap();
        (
            warrior.plot,
            warrior.hp,
            warrior.movement,
            warrior.attacks_remaining,
        )
    };
    assert_eq!(
        city_state(&sim),
        (
            (japan, japan, None),
            (1, City::MAX_LOYALTY_UNITS),
            (1, 200, 0)
        )
    );
    assert!(!sim.game.cities.get(city).unwrap().occupied);
    assert_eq!(
        warrior_state(&sim),
        (origin, 100, MovementPoints::from_whole(2), 1)
    );
    assert_eq!(diplomacy::grievances(&sim.game, japan, america), 150);
    let baseline_events = sim.game.systems.diplomacy.grievances.len();

    // The recorded combat started at this synchronous gameplay seed.
    sim.game.rng.gameplay.state = 2_245_938_985;
    let before_capture_rng = sim.game.rng.clone();
    sim.execute(
        america,
        attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();

    let captured = (
        (america, japan, Some(japan)),
        (1, 50 * City::LOYALTY_SCALE),
        (100, 200, 0),
    );
    let advanced = (plot, 88, MovementPoints::ZERO, 0);
    assert_eq!(city_state(&sim), captured);
    assert_eq!(warrior_state(&sim), advanced);
    assert!(!sim.game.cities.get(city).unwrap().occupied);
    assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(america));
    assert_eq!(
        sim.game.cities.get(city).unwrap().territory,
        inherited.into_iter().chain([newly_claimed]).collect(),
    );
    for location in inherited.into_iter().chain([newly_claimed]) {
        assert_eq!(sim.game.board.get(location).unwrap().owner, Some(america));
    }
    assert_eq!(sim.game.rng.gameplay.state, 3_853_515_706);
    assert_eq!(sim.game.rng.map, before_capture_rng.map);
    assert_eq!(sim.game.rng.policy, before_capture_rng.policy);
    assert_eq!(
        sim.game.players.get(japan).unwrap().capital,
        Some(japanese_capital)
    );
    let pending = &sim.game.systems.pending_captures[&city];
    assert_eq!((pending.captor, pending.previous_owner), (america, japan));
    let view = sim.player_view().unwrap();
    assert!(view.obligations().contains(&Obligation::CapturedCity(city)));
    assert!(
        view.captured_city_dispositions(city)
            .any(|choice| choice == CaptureDisposition::Keep)
    );
    assert_eq!(diplomacy::grievances(&sim.game, japan, america), 150);
    assert_eq!(sim.game.systems.diplomacy.grievances.len(), baseline_events);
    let capture_rng = sim.game.rng.clone();

    keep(&mut sim, america, city);

    assert!(sim.game.cities.get(city).unwrap().occupied);
    assert!(!sim.game.systems.pending_captures.contains_key(&city));
    assert!(
        !sim.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::CapturedCity(city))
    );
    assert_eq!(city_state(&sim), captured);
    assert_eq!(warrior_state(&sim), advanced);
    assert_eq!(diplomacy::grievances(&sim.game, japan, america), 225);
    let events = &sim.game.systems.diplomacy.grievances[baseline_events..];
    assert_eq!(events.len(), 1);
    let event = &events[0];
    assert_eq!(
        (
            event.victim,
            event.offender,
            event.remaining,
            event.reason.as_str()
        ),
        (japan, america, 75, "city occupied"),
    );
    assert_eq!(sim.game.rng, capture_rng);
}

#[test]
fn stock_transfer_to_free_cities_annexes_eligible_first_ring_without_border_draws() {
    let (mut sim, donor, city, first, second) = fixture();
    let (recipient, previous, third_party) = (PlayerId(0), PlayerId(1), add_major(&mut sim));
    sim.game.players.get_mut(recipient).unwrap().kind = PlayerKind::FreeCities;
    sim.game.systems.npc.villages.clear();
    let center = sim.game.cities.get(city).unwrap().plot;
    let ring = sim.game.board.neighbors(center);
    let borrowed = ring[0];
    let blocked = ring[1];
    let outer = PlotId(69);
    assert_eq!(sim.game.board.distance(center, outer), Some(3));

    for (plot, owner) in [
        (borrowed, recipient),
        (blocked, third_party),
        (outer, previous),
    ] {
        sim.game.board.get_mut(plot).unwrap().owner = Some(owner);
    }
    sim.game
        .cities
        .get_mut(donor)
        .unwrap()
        .territory
        .insert(borrowed);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(outer);
    let rng = sim.game.rng.clone();

    engine::transfer_city(&sim.rules, &mut sim.game, city, recipient).unwrap();

    let city_state = sim.game.cities.get(city).unwrap();
    assert_eq!(
        city_state.territory,
        ring.into_iter()
            .filter(|&plot| plot != blocked)
            .chain([center, outer])
            .collect(),
    );
    assert!(
        !sim.game
            .cities
            .get(donor)
            .unwrap()
            .territory
            .contains(&borrowed)
    );
    assert_eq!(
        sim.game.board.get(blocked).unwrap().owner,
        Some(third_party)
    );
    for district in [first, second] {
        let district_plot = sim.game.districts.get(district).unwrap().plot;
        assert_eq!(
            sim.game.board.get(district_plot).unwrap().district,
            Some(district)
        );
    }
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn military_capture_sets_foreign_founded_city_loyalty_before_disposition() {
    let (mut sim, _, city, _, _) = fixture_without_domination();
    let actor = PlayerId(0);
    let founder = PlayerId(1);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .set_loyalty_units(23 * City::LOYALTY_SCALE + 111);
    diplomacy::add_grievances(&mut sim.game, founder, actor, 100, "war grievance");

    capture(&mut sim, actor, city);

    let captured = sim.game.cities.get(city).unwrap();
    assert!(!captured.occupied);
    assert_eq!(captured.loyalty_units(), 50 * City::LOYALTY_SCALE);
    assert_eq!(diplomacy::loyalty_yield_percent(&sim.game, city), -50);
    assert!(diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances < 0);
    assert!(sim.game.systems.pending_captures.contains_key(&city));

    sim.execute(
        actor,
        Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Liberate,
        }),
    )
    .unwrap();
    let liberated = sim.game.cities.get(city).unwrap();
    assert_eq!(liberated.owner, liberated.founder);
    assert!(!liberated.occupied);
    assert_eq!(liberated.loyalty_units(), City::MAX_LOYALTY_UNITS);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances,
        0
    );
}

#[test]
fn liberation_revives_the_founder_only_after_transfer_preparation_succeeds() {
    let (mut sim, home, first_city, _, _) = fixture_without_domination();
    let (actor, founder) = (PlayerId(0), PlayerId(1));
    let city = sim.game.players.get(founder).unwrap().cities[1];
    capture(&mut sim, actor, first_city);
    keep(&mut sim, actor, first_city);
    capture(&mut sim, actor, city);
    assert!(!sim.game.players.get(founder).unwrap().alive);
    assert_eq!(
        sim.game.players.get(actor).unwrap().cities,
        [home, first_city, city]
    );

    let before = sim.snapshot_json().unwrap();
    assert_eq!(
        engine::transfer_city(&sim.rules, &mut sim.game, city, founder),
        Err("recipient must be alive".into())
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);

    let district = center(&sim.game, city);
    let buildings = &mut sim.game.districts.get_mut(district).unwrap().buildings;
    buildings.install("tsikhe".into());
    buildings.install("renaissance_walls".into());
    let before = sim.snapshot_json().unwrap();
    let command = Command::System(SystemCommand::ResolveCapturedCity {
        city,
        disposition: CaptureDisposition::Liberate,
    });
    let error = Error::Invalid("captured building inventory rekey collision".into());
    assert_eq!(sim.validate(actor, &command), Err(error.clone()));
    assert_eq!(sim.execute(actor, command.clone()).unwrap_err(), error);
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert!(sim.game.systems.pending_captures.contains_key(&city));

    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .remove("renaissance_walls");
    let favor = sim.game.players.get(actor).unwrap().diplomatic_favor;
    sim.validate(actor, &command).unwrap();
    sim.execute(actor, command).unwrap();

    let revived = sim.game.players.get(founder).unwrap();
    assert!(revived.alive);
    assert_eq!(revived.cities, [city]);
    assert_eq!(revived.capital, Some(city));
    assert_eq!(
        sim.game.players.get(actor).unwrap().cities,
        [home, first_city]
    );
    let returned = sim.game.cities.get(city).unwrap();
    assert_eq!(returned.owner, founder);
    assert_eq!(returned.loyalty, 100);
    assert!(!returned.occupied);
    let tile = sim.game.board.get(returned.plot).unwrap();
    assert_eq!(tile.owner, Some(founder));
    assert_eq!(tile.city, Some(city));
    assert_eq!(tile.district, Some(district));
    assert!(
        sim.game
            .districts
            .get(district)
            .unwrap()
            .buildings
            .is_installed("renaissance_walls")
    );
    assert!(!sim.game.systems.pending_captures.contains_key(&city));
    let relation = sim.game.diplomacy.relation(actor, founder).unwrap();
    assert!(!relation.at_war);
    assert_eq!(relation.peace_until, sim.game.turn + 10);
    assert_eq!(
        sim.game.players.get(actor).unwrap().diplomatic_favor,
        favor + 100
    );
}

#[test]
fn keeping_a_stock_captured_city_does_not_restart_standing_orders() {
    let (mut sim, home, city, _, _) = fixture_without_domination();
    let actor = PlayerId(0);
    capture(&mut sim, actor, city);
    let start = sim.game.cities.get(home).unwrap().plot;
    let destination = sim.game.board.neighbors(start)[0];
    let marcher = unit(&mut sim, actor.0, "warrior", start);
    sim.game.units.get_mut(marcher).unwrap().standing_order = StandingOrder::MoveTo {
        destination,
        allow_attack: false,
    };

    keep(&mut sim, actor, city);

    let waiting = sim.game.units.get(marcher).unwrap();
    assert_eq!(waiting.plot, start);
    assert_eq!(
        waiting.standing_order,
        StandingOrder::MoveTo {
            destination,
            allow_attack: false,
        }
    );
}

#[test]
fn military_capture_respects_the_new_owners_statue_of_liberty() {
    let (mut sim, host, city, _, _) = fixture();
    let key = "statue_of_liberty";
    let site = PlotId(18);
    sim.game.world.wonders.insert(key.into(), host);
    sim.game.world.wonder_sites.insert(
        site,
        WonderSite {
            city: host,
            kind: key.into(),
            layout: WonderLayout::default(),
            status: ConstructionStatus::Complete,
            admitted_feature: None,
        },
    );
    sim.game
        .cities
        .get_mut(host)
        .unwrap()
        .territory
        .insert(site);
    let tile = sim.game.board.get_mut(site).unwrap();
    tile.owner = Some(PlayerId(0));
    tile.terrain = Terrain::Coast;
    tile.wonder = Some(key.into());
    sim.game.cities.get_mut(city).unwrap().loyalty = 81;
    diplomacy::add_grievances(
        &mut sim.game,
        PlayerId(1),
        PlayerId(0),
        430,
        "war grievance",
    );
    assert!(!diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).always_full);

    capture(&mut sim, PlayerId(0), city);

    assert_eq!(sim.game.cities.get(city).unwrap().loyalty, 100);
    let protected = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert!(protected.always_full);
    assert_eq!(protected.founder_grievances, 0);
}

#[test]
fn common_transfer_and_founder_recapture_preserve_existing_loyalty() {
    let (mut sim, _, city, _, _) = fixture();
    let founder = PlayerId(1);
    let loyalty = 73 * City::LOYALTY_SCALE + 123;
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .set_loyalty_units(loyalty);

    engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(0)).unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().loyalty_units(), loyalty);

    capture(&mut sim, founder, city);
    assert_eq!(sim.game.cities.get(city).unwrap().loyalty_units(), loyalty);
}

#[test]
fn founder_grievances_use_only_the_positive_directional_net_and_cap() {
    let (mut sim, _, city, _, _) = fixture();
    let (owner, founder) = (PlayerId(0), PlayerId(1));
    capture(&mut sim, owner, city);

    for (net, expected_units) in [
        (-49, 0),
        (0, 0),
        (1, -6),
        (150, -900),
        (426, -2556),
        (427, -2560),
        (900, -2560),
    ] {
        sim.game.systems.diplomacy.grievances = [(founder, owner, net + 50), (owner, founder, 50)]
            .into_iter()
            .map(|(victim, offender, remaining)| diplomacy::Grievance {
                victim,
                offender,
                turn: sim.game.turn,
                remaining,
                reason: "test balance".into(),
            })
            .collect();
        let breakdown = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city);
        assert_eq!(
            breakdown.founder_grievances_units(),
            expected_units,
            "net {net}"
        );
    }
}

#[test]
fn founder_grievances_follow_the_current_owner_even_without_a_capture() {
    let (mut sim, home, city, _, _) = fixture_without_domination();
    let (owner, founder) = (PlayerId(0), PlayerId(1));
    let intermediary = add_major(&mut sim);
    let home_plot = sim.game.cities.get(home).unwrap().plot;
    support::city(&mut sim.game, intermediary.0, PlotId(188));
    diplomacy::add_grievances(&mut sim.game, founder, intermediary, 430, "war grievance");
    diplomacy::add_grievances(&mut sim.game, founder, owner, 43, "war grievance");
    diplomacy::add_grievances(&mut sim.game, intermediary, owner, 430, "war grievance");
    engine::transfer_city(&sim.rules, &mut sim.game, city, intermediary).unwrap();
    assert!(sim.game.systems.diplomacy.conquests.is_empty());
    assert!(!sim.game.cities.get(city).unwrap().occupied);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units(),
        -2560
    );

    sim.game.diplomacy.relation_mut(owner, intermediary).at_war = true;
    let attacker = capture(&mut sim, owner, city);
    keep(&mut sim, owner, city);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units(),
        -258
    );

    sim.game.units.get_mut(attacker).unwrap().plot = home_plot;
    capture(&mut sim, intermediary, city);
    keep(&mut sim, intermediary, city);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units(),
        -2560
    );
    // The earlier captor's own balance applies after the peaceful transfer.
    engine::transfer_city(&sim.rules, &mut sim.game, city, owner).unwrap();
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units(),
        -258
    );
}

#[test]
fn founder_grievances_survive_cession_and_affect_owner_observation_and_upkeep() {
    let (mut sim, _, city, _, _) = fixture_without_domination();
    let (owner, founder) = (PlayerId(0), PlayerId(1));
    let garrison = capture(&mut sim, owner, city);
    keep(&mut sim, owner, city);
    diplomacy::add_grievances(&mut sim.game, founder, owner, 43, "war grievance");
    let joined_balance = diplomacy::grievances(&sim.game, founder, owner);
    let occupied = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert_eq!(occupied.occupation, 0);
    assert!(occupied.founder_grievances < 0);
    let location = sim.game.cities.get(city).unwrap().plot;
    sim.game.units.get_mut(garrison).unwrap().plot = sim.game.board.neighbors(location)[0];
    let ungarrisoned = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert_eq!(ungarrisoned.occupation, -5);
    assert_eq!(ungarrisoned.founder_grievances, occupied.founder_grievances);

    sim.game.turn = 10;
    diplomacy::on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        diplomacy::grievances(&sim.game, founder, owner),
        joined_balance
    );

    let peace = diplomacy::Terms {
        peace: true,
        ..Default::default()
    };
    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        owner,
        diplomacy::Command::Propose {
            target: founder,
            give: peace.clone(),
            receive: diplomacy::Terms {
                ceded_cities: vec![city],
                ..peace
            },
            duration: 10,
        },
    )
    .unwrap();
    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        founder,
        diplomacy::Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    assert!(!sim.game.cities.get(city).unwrap().occupied);
    let ceded_balance = diplomacy::grievances(&sim.game, founder, owner);
    assert!(ceded_balance > joined_balance);
    let ceded = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert_eq!(ceded.occupation, 0);
    assert!(ceded.founder_grievances < 0);
    let restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(
        diplomacy::loyalty_breakdown(&restored.rules, &restored.game, city),
        ceded
    );

    let outsider = add_major(&mut sim);
    diplomacy::add_grievances(&mut sim.game, outsider, founder, 87, "unrelated grievance");
    sim.game.active_player = owner;
    let observed = sim.player_view().unwrap();
    assert_eq!(observed.city_loyalty(city), Some(ceded));
    assert!(
        !observed
            .diplomatic_grievances()
            .any(|g| g.victim == outsider || g.offender == outsider)
    );
    sim.game.active_player = outsider;
    let outsider_view = sim.player_view().unwrap();
    assert!(outsider_view.city_loyalty(city).is_none());
    assert!(
        !outsider_view
            .diplomatic_grievances()
            .any(|g| g.victim == owner || g.offender == owner)
    );

    // Compare settlement with a control that has no founder/owner grievance.
    sim.game.turn += 1;
    sim.game.cities.get_mut(city).unwrap().set_loyalty(50);
    let mut control = sim.game.clone();
    control
        .systems
        .diplomacy
        .grievance_balances
        .remove(&Diplomacy::key(founder, owner));
    control
        .systems
        .diplomacy
        .grievances
        .retain(|g| g.victim != founder || g.offender != owner);
    diplomacy::on_round(&sim.rules, &mut control);
    diplomacy::on_round(&sim.rules, &mut sim.game);
    diplomacy::settle_city_loyalty(&sim.rules, &mut control, city);
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    let decayed_balance = diplomacy::grievances(&sim.game, founder, owner);
    assert_eq!(decayed_balance, ceded_balance - 9);
    let settled_penalty =
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units();
    assert!(settled_penalty < 0);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty_units(),
        control.cities.get(city).unwrap().loyalty_units() + settled_penalty
    );
}

#[test]
fn returning_a_city_refunds_only_living_observers_and_clamps_to_the_balance() {
    let (mut sim, home, city, _, _) = fixture_without_domination();
    let [captor, victim] = [0, 1].map(PlayerId);
    let observer = add_major(&mut sim);
    let dead_observer = add_major(&mut sim);
    sim.game.players.get_mut(captor).unwrap().capital = Some(home);
    for witness in [observer, dead_observer] {
        sim.game
            .players
            .get_mut(witness)
            .unwrap()
            .met
            .insert(captor);
        sim.game.diplomacy.relation_mut(witness, victim).alliance = true;
    }
    capture(&mut sim, captor, city);
    keep(&mut sim, captor, city);
    assert_eq!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .capture_grievance_penalties,
        Some([(victim, 75), (observer, 37), (dead_observer, 37)].into())
    );
    sim.game.players.get_mut(dead_observer).unwrap().alive = false;
    sim.game.cities.get_mut(city).unwrap().hp = 200;
    diplomacy::add_grievances(&mut sim.game, captor, victim, 65, "prior Grievances");
    assert_eq!(diplomacy::grievances(&sim.game, victim, captor), 10);
    sim.game.turn = 10;
    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        captor,
        diplomacy::Command::Propose {
            target: victim,
            give: diplomacy::Terms {
                cities: vec![city],
                peace: true,
                ..Default::default()
            },
            receive: diplomacy::Terms {
                peace: true,
                ..Default::default()
            },
            duration: 10,
        },
    )
    .unwrap();
    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        victim,
        diplomacy::Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    let state = sim.game.cities.get(city).unwrap();
    assert_eq!(state.owner, victim);
    assert!(!state.occupied);
    assert!(
        state
            .capture_grievance_penalties
            .as_ref()
            .unwrap()
            .is_empty()
    );
    let refunds: Vec<_> = sim
        .game
        .systems
        .diplomacy
        .grievances
        .iter()
        .filter(|event| event.reason == "city returned")
        .map(|event| (event.victim, event.offender, event.remaining))
        .collect();
    assert_eq!(refunds, [(victim, captor, -10), (observer, captor, -37)]);
    assert_eq!(diplomacy::grievances(&sim.game, victim, captor), 0);
    assert_eq!(diplomacy::grievances(&sim.game, captor, victim), 0);
    assert_eq!(diplomacy::grievances(&sim.game, dead_observer, captor), 37);
}

#[test]
fn defeated_founder_stops_penalizing_loyalty_before_grievances_decay() {
    let (mut sim, _, city, _, _) = fixture_without_domination();
    let (owner, founder) = (PlayerId(0), PlayerId(1));
    let last_city = sim
        .game
        .players
        .get(founder)
        .unwrap()
        .cities
        .iter()
        .copied()
        .find(|&id| id != city)
        .unwrap();
    capture(&mut sim, owner, city);
    keep(&mut sim, owner, city);
    let raw = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .capture_grievance_penalties
        .clone();
    assert!(sim.game.cities.get(city).unwrap().occupied);
    capture(&mut sim, owner, last_city);
    assert!(!sim.game.cities.get(city).unwrap().occupied);
    assert_eq!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .capture_grievance_penalties,
        raw
    );
    assert!(sim.game.systems.diplomacy.grievances.iter().any(|event| {
        event.reason == "city ceded" && event.victim == founder && event.offender == owner
    }));
    keep(&mut sim, owner, last_city);
    assert!(!sim.game.players.get(founder).unwrap().alive);
    assert!(!sim.game.diplomacy.relation(founder, owner).unwrap().at_war);

    sim.game.systems.diplomacy.grievances.clear();
    sim.game.systems.diplomacy.grievance_balances.clear();
    diplomacy::add_grievances(
        &mut sim.game,
        founder,
        owner,
        30,
        "remaining wartime grievance",
    );
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units(),
        0
    );
    diplomacy::on_round(&sim.rules, &mut sim.game);
    assert_eq!(diplomacy::grievances(&sim.game, founder, owner), 21);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units(),
        0
    );
    assert!(!sim.game.diplomacy.relation(founder, owner).unwrap().at_war);
}
