use c6_sim::model::DistrictKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::membership::CivicId;
use c6_sim::{
    Command, GameConfig, Simulator, content::stock_ruleset, diplomacy, environment, ids::*,
    model::*, ordinary_content, setup::new_game, unit_economy, visibility,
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
    p.government = Some(GovernmentKind::Democracy);
    p.government_history = c6_sim::government::initial_history(p.government);
    p.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&rules, p.government);
    p.civics
        .extend(rules.civics.keys().filter_map(|key| key.civic()));
    p.civic_research.selected = None;
    Simulator { rules, game }
}

fn slot(sim: &mut Simulator, keys: &[PolicyKind]) {
    let actor = PlayerId(0);
    // Each effect fixture intentionally uses a complete small wildcard government.
    let government = sim.game.players.get(actor).unwrap().government.unwrap();
    let definition = Arc::make_mut(&mut sim.rules)
        .governments
        .get_mut(government)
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
    if sim.game.players.get(actor).unwrap().policies == keys.iter().copied().collect() {
        return;
    }
    sim.execute(
        actor,
        Command::SetPolicies {
            policies: keys.iter().copied().collect(),
        },
    )
    .unwrap();
    assert_eq!(
        ordinary_content::policy_loadout(&sim.rules, &sim.game, actor)
            .unwrap()
            .current,
        keys.iter().copied().collect()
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
        .insert(CivicId::EarlyEmpire);
    assert!(!diplomacy::has_open_borders(
        &sim.rules, &sim.game, city_state, actor
    ));
    slot(&mut sim, &[PolicyKind::GunboatDiplomacy]);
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
    slot(
        &mut sim,
        &[PolicyKind::RogueState, PolicyKind::GunboatDiplomacy],
    );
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
            &Production::Project(ProjectKind::ManhattanProject)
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
        unit_economy::resource_income(&sim.rules, &sim.game, actor).get(&ResourceKind::Aluminum),
        None
    );
    slot(&mut sim, &[PolicyKind::FutureVictoryScience]);
    assert_eq!(environment::renewable_power(&sim.rules, &sim.game, city), 3);
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)[&ResourceKind::Aluminum],
        3
    );
    sim.game.districts.get_mut(spaceport).unwrap().pillaged = true;
    assert_eq!(environment::renewable_power(&sim.rules, &sim.game, city), 0);
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor).get(&ResourceKind::Aluminum),
        None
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
        production: Some(Production::Project(ProjectKind::IndustrialZoneLogistics)),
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
    slot(&mut sim, &[PolicyKind::AutomatedWorkforce]);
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
            &Production::Project(ProjectKind::IndustrialZoneLogistics),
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
            kind: UnitKind::Warrior,
            plot,
            hp: 40,
            activity: c6_sim::model::UnitActivity::Idle,
            fortified: true,
            ..Unit::default()
        });
        sim.game.players.get_mut(actor).unwrap().units.push(id);
        units.push(id);
    }
    slot(&mut sim, &[PolicyKind::TwilightValor]);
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
        kind: UnitKind::Infantry,
        plot: from,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Unit::default()
    });
    let victim = sim.game.units.insert(Unit {
        owner: opponent,
        kind: UnitKind::Warrior,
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
    slot(&mut sim, &[PolicyKind::NativeConquest]);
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

#[test]
fn isolationism_blocks_settler_recruitment_and_founding_until_removed() {
    use c6_sim::{engine::Currency, production::QueueEdit, query};

    let mut sim = simulator();
    let actor = PlayerId(0);
    sim.game.world.era = Era::Classical;
    sim.game
        .systems
        .environment
        .eras
        .entry(actor)
        .or_default()
        .age = environment::Age::Dark;
    slot(&mut sim, &[]);
    super::founding::found_first_city(&mut sim, actor);
    let player = sim.game.players.get_mut(actor).unwrap();
    let city = player.cities[0];
    player.gold.set_cents(100_000);
    sim.game.cities.get_mut(city).unwrap().population = 3;

    let settler = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Settler,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Unit::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(settler);
    let found = Command::FoundCity {
        settler,
        name: "Second city".into(),
    };
    let plots: Vec<_> = sim.game.board.ids().collect();
    assert!(plots.into_iter().any(|plot| {
        sim.game.units.get_mut(settler).unwrap().plot = plot;
        sim.validate(actor, &found).is_ok()
    }));

    let item = Production::Unit(UnitKind::Settler.into());
    let select = Command::SetProduction {
        city,
        production: item.clone(),
    };
    let enqueue = Command::EditProductionQueue {
        city,
        edit: QueueEdit::Append { item: item.clone() },
    };
    let purchase = Command::Purchase {
        city,
        item: item.clone(),
        currency: Currency::Gold,
    };
    for command in [&select, &enqueue, &purchase] {
        sim.validate(actor, command).unwrap();
    }
    sim.execute(actor, select.clone()).unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .credit(Some(&item), cost)
        .unwrap();

    slot(&mut sim, &[PolicyKind::Isolationism]);
    assert!(query::can_produce(&sim.rules, &sim.game, city, &item).is_err());
    let mut idle = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    idle.game.cities.get_mut(city).unwrap().production = None;
    for command in [&select, &enqueue, &purchase] {
        let error = idle.validate(actor, command).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("current policy forbids recruiting Settlers"),
            "{command:?}: {error}"
        );
    }
    assert!(sim.validate(actor, &found).is_err());
    assert!(!c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
    assert!(sim.game.units.contains(settler));

    slot(&mut sim, &[]);
    let mut resumed = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    resumed.game.cities.get_mut(city).unwrap().production = None;
    for command in [&select, &enqueue, &purchase, &found] {
        resumed.validate(actor, command).unwrap();
    }
    assert!(c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
}
