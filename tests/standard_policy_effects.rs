use c6_sim::model::DistrictKind;
use c6_sim::{
    Command, GameConfig, Simulator, congress, content::stock_ruleset, diplomacy, environment,
    ids::*, model::*, ordinary_content, setup::new_game, unit_economy, visibility,
};
use std::sync::Arc;

fn simulator() -> Simulator {
    let rules = Arc::new(stock_ruleset());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 1,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.world.era = Era::Future;
    let p = game.players.get_mut(PlayerId(0)).unwrap();
    p.government = "democracy".into();
    p.government_history = c6_sim::government::initial_history(&p.government);
    p.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&rules, &p.government);
    p.civics.extend(rules.civics.keys().cloned());
    p.civic_research.selected = None;
    Simulator { rules, game }
}

fn slot(sim: &mut Simulator, keys: &[&str]) {
    let actor = PlayerId(0);
    // Each effect fixture intentionally uses a complete small wildcard government.
    let government = sim.game.players.get(actor).unwrap().government.clone();
    let definition = Arc::make_mut(&mut sim.rules)
        .governments
        .get_mut(government.as_str())
        .unwrap();
    definition.military_slots = 0;
    definition.economic_slots = 0;
    definition.diplomatic_slots = 0;
    definition.wildcard_slots = keys.len() as u32;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.free_configuration = true;
    player.last_policy_change_turn = None;
    let loadout = ordinary_content::policy_loadout(&sim.rules, &sim.game, actor).unwrap();
    for key in keys {
        let card = loadout.cards.iter().find(|card| card.key == *key).unwrap();
        assert_eq!(card.unavailable_reason, None, "{key}");
    }
    if sim.game.players.get(actor).unwrap().policies
        == keys.iter().map(|key| (*key).into()).collect()
    {
        return;
    }
    sim.execute(
        actor,
        Command::SetPolicies {
            policies: keys.iter().map(|key| (*key).into()).collect(),
        },
    )
    .unwrap();
    assert_eq!(
        ordinary_content::policy_loadout(&sim.rules, &sim.game, actor)
            .unwrap()
            .current,
        keys.iter().map(|key| (*key).into()).collect()
    );
}

#[test]
fn gunboat_opens_city_state_borders_and_rogue_state_stops_influence() {
    let mut sim = simulator();
    let actor = PlayerId(0);
    let city_state = sim
        .game
        .players
        .iter()
        .find_map(|(id, p)| (p.kind == PlayerKind::CityState).then_some(id))
        .unwrap();
    let other_major = PlayerId(1);
    sim.game
        .players
        .get_mut(other_major)
        .unwrap()
        .civics
        .insert("early_empire".into());
    assert!(!diplomacy::has_open_borders(
        &sim.rules, &sim.game, city_state, actor
    ));
    slot(&mut sim, &["gunboat_diplomacy"]);
    assert!(diplomacy::has_open_borders(
        &sim.rules, &sim.game, city_state, actor
    ));
    assert!(!diplomacy::has_open_borders(
        &sim.rules,
        &sim.game,
        other_major,
        actor
    ));
    sim.game.diplomacy.relation_mut(city_state, actor).at_war = true;
    assert!(!diplomacy::has_open_borders(
        &sim.rules, &sim.game, city_state, actor
    ));
    diplomacy::advance_envoy_influence(&sim.rules, &mut sim.game);
    let influence = sim.game.systems.diplomacy.envoy_influence[&actor];
    assert_eq!(influence, 1100);
    sim.game
        .systems
        .environment
        .eras
        .entry(actor)
        .or_default()
        .age = environment::Age::Dark;
    slot(&mut sim, &["rogue_state", "gunboat_diplomacy"]);
    diplomacy::advance_envoy_influence(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.game.systems.diplomacy.envoy_influence[&actor],
        influence
    );
    let city = sim.game.cities.insert(City {
        owner: actor,
        ..City::default()
    });
    assert_eq!(
        ordinary_content::production_percent(
            &sim.rules,
            &sim.game,
            city,
            &Production::Project("manhattan_project".into())
        ),
        50
    );
}

#[test]
fn aerospace_contractors_supplies_power_and_aluminum_for_operational_spaceports() {
    let mut sim = simulator();
    let actor = PlayerId(0);
    let city = sim.game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: PlotId(5),
        population: 1,
        loyalty: 100,
        ..City::default()
    });
    let spaceport = sim.game.districts.insert(District {
        city,
        kind: DistrictKind::Spaceport,
        plot: PlotId(6),
        ..District::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(spaceport);
    sim.game.players.get_mut(actor).unwrap().cities.push(city);
    assert_eq!(environment::renewable_power(&sim.rules, &sim.game, city), 0);
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor).get("aluminum"),
        None
    );
    slot(&mut sim, &["future_victory_science"]);
    assert_eq!(environment::renewable_power(&sim.rules, &sim.game, city), 3);
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)["aluminum"],
        3
    );
    sim.game.districts.get_mut(spaceport).unwrap().pillaged = true;
    assert_eq!(environment::renewable_power(&sim.rules, &sim.game, city), 0);
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor).get("aluminum"),
        None
    );
}

#[test]
fn rabblerousing_refunds_only_matching_successful_diplomatic_victory_reductions() {
    let mut sim = simulator();
    let actor = PlayerId(0);
    let target = PlayerId(1);
    let other = PlayerId(2);
    slot(&mut sim, &["future_counter_diplomatic"]);
    for voter in [actor, other] {
        sim.game.players.get_mut(voter).unwrap().met.insert(target);
    }
    sim.game.players.get_mut(actor).unwrap().diplomatic_favor = 1000;
    sim.game
        .players
        .get_mut(target)
        .unwrap()
        .diplomatic_victory_points = 5;
    sim.game.phase = c6_sim::model::Phase::WorldCongress(c6_sim::congress::VotingSession::Regular);
    sim.game.systems.congress.session = Some(congress::Session {
        opened: sim.game.turn,
        participants: vec![actor, target, other],
        agenda: vec![congress::Agenda {
            resolution: congress::Resolution::DiplomaticVictory,
            ballots: Default::default(),
        }],
    });
    let vote = congress::Command::Vote {
        agenda: 0,
        side: congress::Side::B,
        target: congress::Target::Player(target),
        votes: 4,
    };
    congress::validate(&sim.rules, &sim.game, actor, &vote).unwrap();
    congress::apply(&sim.rules, &mut sim.game, actor, vote);
    assert_eq!(sim.game.players.get(actor).unwrap().diplomatic_favor, 940);
    for voter in [target, other] {
        congress::apply(
            &sim.rules,
            &mut sim.game,
            voter,
            congress::Command::Vote {
                agenda: 0,
                side: congress::Side::A,
                target: congress::Target::Player(target),
                votes: 1,
            },
        );
    }
    assert_eq!(sim.game.players.get(actor).unwrap().diplomatic_favor, 970);
    assert_eq!(
        sim.game
            .players
            .get(target)
            .unwrap()
            .diplomatic_victory_points,
        3
    );
}

#[test]
fn second_strike_discounts_both_device_types_during_arsenal_upkeep() {
    let mut sim = simulator();
    let actor = PlayerId(0);
    sim.game.systems.air.arsenals.insert(
        actor,
        c6_sim::air::Arsenal {
            manhattan: true,
            ivy: true,
            nuclear: 2,
            thermonuclear: 1,
        },
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(10000);
    c6_sim::air::on_player_turn(&sim.rules, &mut sim.game, actor);
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 5600);
    slot(&mut sim, &["second_strike_capability"]);
    c6_sim::air::on_player_turn(&sim.rules, &mut sim.game, actor);
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 3400);
}

#[test]
fn propaganda_legacy_martial_law_and_defense_of_the_motherland_apply_weariness() {
    let mut sim = simulator();
    let actor = PlayerId(0);
    let opponent = PlayerId(1);
    sim.game.world.era = Era::Modern;
    sim.game.diplomacy.relation_mut(actor, opponent).at_war = true;
    sim.game
        .systems
        .ordinary_content
        .legacy_cards
        .entry(actor)
        .or_default()
        .insert("gov_fascism".into());
    slot(&mut sim, &["propaganda", "gov_fascism"]);
    diplomacy::record_combat(&sim.rules, &mut sim.game, actor, opponent, true, false);
    assert_eq!(sim.game.systems.diplomacy.weariness[&actor], 48);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.free_configuration = true;
    player.last_government_adoption_turn = None;
    sim.execute(
        actor,
        Command::SetGovernment {
            government: "fascism".into(),
        },
    )
    .unwrap();
    slot(&mut sim, &["propaganda", "martial_law"]);
    diplomacy::record_combat(&sim.rules, &mut sim.game, actor, opponent, true, false);
    assert_eq!(sim.game.systems.diplomacy.weariness[&actor], 76);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.free_configuration = true;
    player.last_government_adoption_turn = None;
    sim.execute(
        actor,
        Command::SetGovernment {
            government: "communism".into(),
        },
    )
    .unwrap();
    slot(&mut sim, &["defense_of_motherland"]);
    diplomacy::record_combat(&sim.rules, &mut sim.game, actor, opponent, false, true);
    assert_eq!(sim.game.systems.diplomacy.weariness[&actor], 76);
    diplomacy::record_combat(&sim.rules, &mut sim.game, actor, opponent, true, false);
    assert_eq!(sim.game.systems.diplomacy.weariness[&actor], 156);
    let city = sim.game.cities.insert(City {
        owner: actor,
        production: Some(Production::Unit("supply_convoy".into())),
        ..City::default()
    });
    let rate = c6_sim::query::production_yield(&sim.rules, &sim.game, city, 100);
    slot(&mut sim, &[]);
    assert_eq!(
        rate - c6_sim::query::production_yield(&sim.rules, &sim.game, city, 100),
        100
    );
}

#[test]
fn automated_workforce_applies_project_output_amenities_and_loyalty() {
    let mut sim = simulator();
    let actor = PlayerId(0);
    let city = sim.game.cities.insert(City {
        owner: actor,
        population: 1,
        loyalty: 40,
        production: Some(Production::Project("industrial_zone_logistics".into())),
        ..City::default()
    });
    sim.game.players.get_mut(actor).unwrap().cities.push(city);
    sim.game
        .systems
        .environment
        .eras
        .entry(actor)
        .or_default()
        .age = environment::Age::Dark;
    let baseline = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).total();
    let amenities = c6_sim::query::amenities(&sim.rules, &sim.game, city);
    slot(&mut sim, &["automated_workforce"]);
    let loyalty = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert_eq!(loyalty.policy, -5);
    assert_eq!(loyalty.total(), baseline - 5);
    assert_eq!(
        c6_sim::query::amenities(&sim.rules, &sim.game, city),
        amenities - 1
    );
    assert_eq!(
        ordinary_content::production_percent(
            &sim.rules,
            &sim.game,
            city,
            &Production::Project("industrial_zone_logistics".into()),
        ),
        20
    );
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty,
        40 + loyalty.total()
    );
}

#[test]
fn twilight_valor_keeps_turn_recovery_inside_own_territory() {
    let mut sim = simulator();
    let actor = PlayerId(0);
    let other = PlayerId(1);
    sim.game.turn = 5;
    sim.game.world.era = Era::Medieval;
    sim.game
        .systems
        .environment
        .eras
        .entry(actor)
        .or_default()
        .age = environment::Age::Dark;
    let mut units = vec![];
    for (plot, owner) in [
        (PlotId(0), Some(actor)),
        (PlotId(1), Some(other)),
        (PlotId(2), None),
    ] {
        *sim.game.board.get_mut(plot).unwrap() = Plot {
            owner,
            ..Plot::default()
        };
        let id = sim.game.units.insert(Unit {
            owner: actor,
            kind: "warrior".into(),
            plot,
            hp: 40,
            activity: c6_sim::model::UnitActivity::Idle,
            fortified: true,
            ..Unit::default()
        });
        sim.game.players.get_mut(actor).unwrap().units.push(id);
        units.push(id);
    }
    slot(&mut sim, &["twilight_valor"]);
    let final_player = sim.game.players.iter().last().unwrap().0;
    sim.game.active_player = final_player;
    sim.execute(final_player, Command::EndTurn).unwrap();
    let hp: Vec<_> = units
        .into_iter()
        .map(|id| sim.game.units.get(id).unwrap().hp)
        .collect();
    // Ordinary owned land heals 15; this policy still blocks all foreign/neutral recovery.
    assert_eq!(hp, [55, 40, 40]);
}

#[test]
fn native_conquest_awards_gold_for_earlier_era_units_after_combat() {
    let mut sim = simulator();
    let actor = PlayerId(0);
    let opponent = PlayerId(1);
    let from = PlotId(0);
    let to = sim.game.board.neighbors(from)[0];
    for plot in [from, to] {
        *sim.game.board.get_mut(plot).unwrap() = Plot::default();
    }
    let attacker = sim.game.units.insert(Unit {
        owner: actor,
        kind: "infantry".into(),
        plot: from,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Unit::default()
    });
    let victim = sim.game.units.insert(Unit {
        owner: opponent,
        kind: "warrior".into(),
        plot: to,
        hp: 1,
        ..Unit::default()
    });
    for (owner, unit) in [(actor, attacker), (opponent, victim)] {
        sim.game.players.get_mut(owner).unwrap().units.push(unit);
    }
    sim.game.diplomacy.relation_mut(actor, opponent).at_war = true;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let mut baseline = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    slot(&mut baseline, &[]);
    slot(&mut sim, &["native_conquest"]);
    for simulation in [&mut sim, &mut baseline] {
        simulation
            .execute(
                actor,
                Command::Attack {
                    mode: c6_sim::engine::AttackMode::Melee,
                    attacker,
                    target: c6_sim::engine::AttackTarget::Unit(victim),
                },
            )
            .unwrap();
        assert!(!simulation.game.units.contains(victim));
    }
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents()
            - baseline.game.players.get(actor).unwrap().gold.cents(),
        1000
    );
}
