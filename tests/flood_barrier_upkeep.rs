use c6_sim::{
    action_space::{Knowledge, TermsBudget, from_observation},
    diplomacy::{self, OfferOutcome, Terms},
    engine::{Command, Simulator, transfer_city},
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{Production, Terrain},
    rules::{ProjectDef, Ruleset},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility::observe_with_rules,
};
use std::sync::Arc;

const OWNER: PlayerId = PlayerId(0);
const PARTNER: PlayerId = PlayerId(1);
const BARRIER: &str = "flood_barrier";

fn fixture() -> (Simulator, CityId, DistrictId, [PlotId; 3]) {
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
    let found_city = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|command| matches!(command, Command::FoundCity { .. }))
        .unwrap();
    sim.execute(OWNER, found_city).unwrap();
    let city = sim.game.players.get(OWNER).unwrap().cities[0];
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
    sim.game.players.get_mut(OWNER).unwrap().gold = 3000;
    sim.game.turn = 2;
    sim.game
        .districts
        .get_mut(center)
        .unwrap()
        .buildings
        .install(BARRIER.into());
    prepare_turn(&mut sim, OWNER, Some(city));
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

fn budget(sim: &Simulator, actor: PlayerId) -> TermsBudget {
    let Knowledge::Known(budget) = diplomacy::observe_with_rules(&sim.rules, &sim.game, actor)
        .eligibility
        .budget
    else {
        panic!("expected the owner's installment budget");
    };
    budget
}

fn fork(sim: &Simulator) -> Simulator {
    Simulator {
        game: sim.game.clone(),
        rules: Arc::clone(&sim.rules),
    }
}

fn gold(sim: &Simulator, actor: PlayerId) -> i32 {
    sim.game.players.get(actor).unwrap().gold
}

#[test]
fn treasury_and_budget_quote_live_lowlands_and_operating_status() {
    let (mut sim, _, center, [first, second, submerged]) = fixture();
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
        barrier.execute(OWNER, Command::EndTurn).unwrap();
        absent.execute(OWNER, Command::EndTurn).unwrap();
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
    let (mut sim, city, center, [lowland, ..]) = fixture();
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
    }
    assert_eq!(gold(&sim, OWNER), gold(&pillaged, OWNER));
    assert_eq!(gold(&pillaged, PARTNER) - gold(&sim, PARTNER), 300);
}

#[test]
fn offer_budget_shares_immediate_gold_and_requotes_at_consent() {
    let (mut sim, _, _, [first, second, _]) = fixture();
    let environment = &mut sim.game.systems.environment;
    environment.climate_phase = 1;
    for plot in [first, second] {
        environment.hazards.entry(plot).or_default().lowland = Some(3);
    }
    let treasury = gold(&sim, OWNER);
    let installment = i32::try_from(budget(&sim, OWNER).net_income).unwrap();
    assert!(installment > 0);
    let offer = |gold, gold_per_turn| {
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::Propose {
            target: PARTNER,
            give: Terms {
                gold,
                gold_per_turn,
                ..Default::default()
            },
            receive: Terms::default(),
            duration: 10,
        }))
    };
    let above_limit = offer(treasury, installment + 1);
    let at_limit = offer(treasury, installment);
    let with_cash_left = offer(treasury - 10, installment + 1);
    let view = observe_with_rules(&sim.rules, &sim.game, OWNER).unwrap();
    let actions = from_observation(&sim.rules, &view);
    assert!(!actions.contains(&above_limit));
    assert!(actions.contains(&at_limit));
    assert!(actions.contains(&with_cash_left));
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(OWNER, above_limit).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert!(sim.validate(OWNER, &with_cash_left).is_ok());
    sim.execute(OWNER, at_limit).unwrap();

    let mut higher_sea = fork(&sim);
    higher_sea.game.systems.environment.climate_phase = 2;
    let respond = diplomacy::Command::Respond {
        offer: 0,
        accept: true,
    };
    for (state, outcome, remaining_gold) in [
        (&mut higher_sea, OfferOutcome::Unavailable, treasury),
        (&mut sim, OfferOutcome::Accepted, 0),
    ] {
        diplomacy::apply_checked(&state.rules, &mut state.game, PARTNER, respond.clone()).unwrap();
        assert_eq!(
            state.game.systems.diplomacy.offers[0].outcome,
            Some(outcome)
        );
        assert_eq!(gold(state, OWNER), remaining_gold);
    }
    assert!(higher_sea.game.systems.diplomacy.treaties.is_empty());
    sim.execute(OWNER, Command::EndTurn).unwrap();
    assert_eq!(gold(&sim, OWNER), installment);
    prepare_turn(&mut sim, PARTNER, None);
    let partner_gold = gold(&sim, PARTNER);
    sim.execute(PARTNER, Command::EndTurn).unwrap();
    assert_eq!(gold(&sim, OWNER), 0);
    assert_eq!(gold(&sim, PARTNER), partner_gold + installment);
}
