use c6_sim::{
    action_space::TermsBudget,
    diplomacy::{self, OfferOutcome, Terms},
    engine::{Command, Simulator, transfer_city},
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{PlayerKind, Production, Terrain, VictoryConditions, VictoryKind},
    rules::{ProjectDef, Ruleset},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;

const OWNER: PlayerId = PlayerId(0);
const PARTNER: PlayerId = PlayerId(1);
const BARRIER: &str = "flood_barrier";

fn fixture(owner: PlayerId) -> (Simulator, CityId, DistrictId, [PlotId; 3]) {
    let mut rules = Ruleset::stock();
    rules.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
    rules.projects.insert(
        "fixture_project".into(),
        ProjectDef {
            cost: 1_000_000,
            ..Default::default()
        },
    );
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    if owner == PARTNER {
        prepare_turn(&mut sim, OWNER, None);
        sim.execute(OWNER, Command::EndTurn).unwrap();
    }
    let found_city = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(owner, found_city).unwrap();
    let city = sim.game.players.get(owner).unwrap().cities[0];
    let state = sim.game.cities.get(city).unwrap();
    let center = state.districts[0];
    let mut lowland_plots = state
        .territory
        .iter()
        .copied()
        .filter(|&plot| plot != state.plot);
    let plots = std::array::from_fn(|_| lowland_plots.next().unwrap());
    for hazard in sim.game.systems.environment.hazards.values_mut() {
        hazard.lowland = None;
    }
    for (actor, other) in [(OWNER, PARTNER), (PARTNER, OWNER)] {
        sim.game.players.get_mut(actor).unwrap().met.insert(other);
    }
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .gold
        .set_cents(3000);
    sim.game.turn = 2;
    sim.game
        .districts
        .get_mut(center)
        .unwrap()
        .buildings
        .install(BARRIER.into());
    prepare_turn(&mut sim, owner, Some(city));
    (sim, city, center, plots)
}

fn prepare_turn(sim: &mut Simulator, actor: PlayerId, city: Option<CityId>) {
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
    if let Some(city) = city {
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: Production::Project("fixture_project".into()),
            },
        )
        .unwrap();
    }
}

fn end_free_cities_turn(sim: &mut Simulator) {
    let free_cities = sim
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    sim.execute(free_cities, Command::EndTurn).unwrap();
}

fn budget(sim: &Simulator, actor: PlayerId) -> TermsBudget {
    let mut actor_sim = fork(sim);
    actor_sim.game.active_player = actor;
    actor_sim.player_view().unwrap().diplomatic_terms_budget()
}

fn fork(sim: &Simulator) -> Simulator {
    Simulator {
        game: sim.game.clone(),
        rules: Arc::clone(&sim.rules),
    }
}

fn gold(sim: &Simulator, actor: PlayerId) -> i32 {
    sim.game.players.get(actor).unwrap().gold.cents()
}

#[test]
fn treasury_and_budget_quote_live_lowlands_and_operating_status() {
    let (mut sim, _, center, [first, second, submerged]) = fixture(OWNER);
    let baseline = |sim: &Simulator| {
        let mut baseline = fork(sim);
        baseline
            .game
            .districts
            .get_mut(center)
            .unwrap()
            .buildings
            .remove(BARRIER);
        baseline
    };
    let check = |sim: &Simulator, expected| {
        let mut absent = baseline(sim);
        let mut barrier = fork(sim);
        assert_eq!(
            budget(&absent, OWNER).net_income - budget(&barrier, OWNER).net_income,
            i64::from(expected),
        );
        for state in [&mut absent, &mut barrier] {
            let before = gold(state, OWNER);
            state.execute(OWNER, Command::EndTurn).unwrap();
            assert_eq!(gold(state, OWNER), before);
            prepare_turn(state, PARTNER, None);
            state.execute(PARTNER, Command::EndTurn).unwrap();
            end_free_cities_turn(state);
            assert_eq!(state.game.active_player, OWNER);
        }
        assert_eq!(gold(&absent, OWNER) - gold(&barrier, OWNER), expected);
    };

    check(&sim, 0);
    sim.game
        .systems
        .environment
        .hazards
        .entry(first)
        .or_default()
        .lowland = Some(1);
    check(&sim, 100);
    let environment = &mut sim.game.systems.environment;
    environment.climate_phase = 3;
    environment.hazards.entry(second).or_default().lowland = Some(2);
    let hazard = environment.hazards.entry(submerged).or_default();
    hazard.lowland = Some(1);
    hazard.submerged = true;
    sim.game.board.get_mut(submerged).unwrap().terrain = Terrain::Coast;
    check(&sim, 500);

    let district = sim.game.districts.get_mut(center).unwrap();
    district.buildings.set_pillaged(BARRIER, true);
    check(&sim, 0);
    let district = sim.game.districts.get_mut(center).unwrap();
    district.buildings.set_pillaged(BARRIER, false);
    district.pillaged = true;
    check(&sim, 0);
}

#[test]
fn transferred_barrier_charges_the_current_owner() {
    let (mut sim, city, center, [lowland, ..]) = fixture(OWNER);
    sim.game.world.victory_conditions = VictoryConditions::from_enabled(
        VictoryKind::ALL
            .into_iter()
            .filter(|&kind| kind != VictoryKind::Domination),
    );
    let environment = &mut sim.game.systems.environment;
    environment.climate_phase = 4;
    environment.hazards.entry(lowland).or_default().lowland = Some(3);
    transfer_city(&sim.rules, &mut sim.game, city, PARTNER).unwrap();
    assert!(
        sim.game
            .districts
            .get(center)
            .unwrap()
            .building_operational(BARRIER)
    );
    let mut pillaged = fork(&sim);
    pillaged
        .game
        .districts
        .get_mut(center)
        .unwrap()
        .buildings
        .set_pillaged(BARRIER, true);

    assert_eq!(budget(&sim, OWNER), budget(&pillaged, OWNER));
    assert_eq!(
        budget(&pillaged, PARTNER).net_income - budget(&sim, PARTNER).net_income,
        300,
    );
    for state in [&mut sim, &mut pillaged] {
        state.execute(OWNER, Command::EndTurn).unwrap();
        prepare_turn(state, PARTNER, Some(city));
        state.execute(PARTNER, Command::EndTurn).unwrap();
        end_free_cities_turn(state);
    }
    assert_eq!(gold(&sim, OWNER), gold(&pillaged, OWNER));
    assert_eq!(gold(&pillaged, PARTNER) - gold(&sim, PARTNER), 300);
}

#[test]
fn offer_budget_uses_net_income_and_requotes_at_consent() {
    check_offer_budget(OWNER, PARTNER);
    check_offer_budget(PARTNER, OWNER);
}

fn check_offer_budget(owner: PlayerId, partner: PlayerId) {
    let (mut sim, _, _, [first, second, _]) = fixture(owner);
    let environment = &mut sim.game.systems.environment;
    environment.climate_phase = 1;
    for plot in [first, second] {
        environment.hazards.entry(plot).or_default().lowland = Some(3);
    }
    let treasury = gold(&sim, owner);
    let quote = budget(&sim, owner);
    let installment = quote.gold_per_turn_limit.unwrap();
    let remainder = i32::try_from(quote.net_income).unwrap() - installment;
    assert!(installment > 0);
    let offer = |gold, gold_per_turn| {
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::Propose {
            target: partner,
            give: Terms {
                gold,
                gold_per_turn,
                ..Default::default()
            },
            receive: Terms::default(),
            duration: 10,
        }))
    };
    let above_limit = offer(treasury, installment + 100);
    let at_limit = offer(treasury, installment);
    let with_cash_left = offer(
        treasury - diplomacy::GOLD_PER_TURN_DURATION as i32,
        installment + 100,
    );
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), owner);
    let actions = view.action_space().unwrap();
    for (command, offered) in [
        (&above_limit, false),
        (&at_limit, true),
        (&with_cash_left, false),
    ] {
        assert_eq!(view.allows(command).unwrap(), offered);
        assert_eq!(actions.contains(command), offered);
    }
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(owner, above_limit).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert!(sim.validate(owner, &with_cash_left).is_err());
    sim.execute(owner, at_limit).unwrap();
    sim.execute(owner, Command::EndTurn).unwrap();
    if owner == PARTNER {
        end_free_cities_turn(&mut sim);
    }
    assert_eq!(sim.game.active_player, partner);
    assert_eq!(gold(&sim, owner), treasury);
    if partner == PARTNER {
        prepare_turn(&mut sim, partner, None);
    }

    let mut higher_sea = fork(&sim);
    higher_sea.game.systems.environment.climate_phase = 2;
    let respond = Command::System(SystemCommand::Diplomacy(diplomacy::Command::Respond {
        offer: 0,
        accept: true,
    }));
    let before_consent = gold(&sim, partner);
    for (state, outcome, paying_gold, received_gold) in [
        (&mut higher_sea, OfferOutcome::Unavailable, treasury, 0),
        (&mut sim, OfferOutcome::Accepted, 0, treasury),
    ] {
        state.execute(partner, respond.clone()).unwrap();
        assert_eq!(
            state.game.systems.diplomacy.offers[0].outcome,
            Some(outcome)
        );
        assert_eq!(gold(state, owner), paying_gold);
        assert_eq!(gold(state, partner), before_consent + received_gold);
    }
    assert!(higher_sea.game.systems.diplomacy.treaties.is_empty());
    let consent_round = sim.game.turn;
    assert_eq!(
        sim.game.systems.diplomacy.gold_installments[&0].until(),
        consent_round + 30
    );
    let partner_gold = gold(&sim, partner);
    sim.execute(partner, Command::EndTurn).unwrap();
    if partner == PARTNER {
        end_free_cities_turn(&mut sim);
    }
    assert_eq!(sim.game.active_player, owner);
    assert_eq!(gold(&sim, owner), remainder);
    assert_eq!(gold(&sim, partner), partner_gold);
    sim.execute(owner, Command::EndTurn).unwrap();
    if owner == PARTNER {
        end_free_cities_turn(&mut sim);
    }
    assert_eq!(sim.game.active_player, partner);
    assert_eq!(sim.game.turn, consent_round + 1);
    assert_eq!(gold(&sim, owner), remainder);
    assert_eq!(gold(&sim, partner), partner_gold + installment);
}
