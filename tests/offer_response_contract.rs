//! Recipient-owned offers are actionable independently of directional map discovery.
use c6_sim::model::UnitKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::membership::CivicId;
use c6_sim::{
    Command as EngineCommand, MovementPoints, Simulator,
    action_space::{ActionFamily, Availability},
    content::stock_ruleset,
    diplomacy::{self as d, Command, OfferOutcome, Terms},
    engine::Error,
    hex::Board,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, District, Game, Plot, Terrain, Unit},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 1,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    // Only the sender has discovered the recipient, exactly as in the replay failure.
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .met
        .insert(PlayerId(0));
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .gold
        .set_cents(10000);
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .met
        .remove(&PlayerId(1));
    propose(&rules, &mut game, PlayerId(1), PlayerId(0));
    (rules, game)
}
fn propose(rules: &Ruleset, game: &mut Game, from: PlayerId, to: PlayerId) {
    d::apply_checked(
        rules,
        game,
        from,
        Command::Propose {
            target: to,
            give: Terms {
                gold: 100,
                ..Default::default()
            },
            receive: Terms::default(),
            duration: 10,
        },
    )
    .unwrap();
}
fn responses(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<(Command, Availability)> {
    let mut game = game.clone();
    game.active_player = actor;
    let sim = Simulator {
        rules: Arc::new(rules.clone()),
        game,
    };
    let view = sim.player_view().unwrap();
    view.diplomatic_scopes()
        .filter_map(|scope| match scope {
            d::DecisionScope::Offer(offer) => Some(offer),
            _ => None,
        })
        .flat_map(|offer| view.diplomatic_offer_options(offer))
        .flat_map(|f| match f.choices {
            ActionFamily::Diplomacy(commands) => commands
                .into_iter()
                .filter(|c| matches!(c, Command::Respond { .. }))
                .map(|c| (c, f.availability.clone()))
                .collect(),
            _ => vec![],
        })
        .collect()
}

fn engine_response(offer: u32, accept: bool) -> EngineCommand {
    EngineCommand::System(SystemCommand::Diplomacy(Command::Respond { offer, accept }))
}

fn assert_rejected(sim: &mut Simulator, actor: PlayerId, command: EngineCommand, error: Error) {
    let snapshot = sim.snapshot_json().unwrap();
    let rng = sim.game.rng.clone();
    assert_eq!(sim.validate(actor, &command), Err(error.clone()));
    assert_eq!(sim.execute(actor, command).unwrap_err(), error);
    assert_eq!(sim.game.rng, rng);
    assert!(
        sim.snapshot_json().unwrap() == snapshot,
        "rejected response changed the snapshot"
    );
}

#[test]
fn asymmetric_contact_receipt_grants_both_responses_through_view_and_engine() {
    let (rules, game) = fixture();
    let rng = game.rng.clone();
    let recipient = Simulator {
        rules: Arc::new(rules.clone()),
        game: game.clone(),
    };
    let view = recipient.player_view().unwrap();
    assert_eq!(view.diplomatic_offer(0).unwrap().proposer, PlayerId(1));
    let choices = responses(&rules, &game, PlayerId(0));
    assert_eq!(choices.len(), 2);
    assert_eq!(game.rng, rng);
    assert!(choices.iter().any(|(c, a)| *c
        == Command::Respond {
            offer: 0,
            accept: false
        }
        && *a == Availability::Known));
    for (command, _) in choices {
        let mut sim = Simulator::new(Arc::new(rules.clone()), game.clone()).unwrap();
        let snapshot = sim.snapshot_json().unwrap();
        sim = Simulator::from_snapshot_json(Arc::new(rules.clone()), &snapshot).unwrap();
        sim.execute(
            PlayerId(0),
            EngineCommand::System(SystemCommand::Diplomacy(command.clone())),
        )
        .unwrap();
        let accept = matches!(command, Command::Respond { accept: true, .. });
        assert_eq!(
            sim.game.systems.diplomacy.offers[0].outcome,
            Some(if accept {
                OfferOutcome::Accepted
            } else {
                OfferOutcome::Declined
            })
        );
        assert_eq!(
            sim.game.players.get(PlayerId(1)).unwrap().gold.cents(),
            if accept { 9900 } else { 10000 }
        );
        assert!(responses(&rules, &sim.game, PlayerId(0)).is_empty());
        assert!(d::validate(&rules, &sim.game, PlayerId(0), &command).is_err());
        assert_eq!(sim.game.rng, rng);
        assert_rejected(
            &mut sim,
            PlayerId(0),
            engine_response(0, accept),
            Error::Invalid("offer is not pending for this player".into()),
        );
    }
}

#[test]
fn acceptance_rechecks_assets_without_leaking_foreign_inventory() {
    let (rules, mut game) = fixture();
    let before = serde_json::to_value(responses(&rules, &game, PlayerId(0))).unwrap();
    game.players.get_mut(PlayerId(1)).unwrap().gold.set_cents(0);
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .resources
        .insert(ResourceKind::Iron, 999);
    assert_eq!(
        before,
        serde_json::to_value(responses(&rules, &game, PlayerId(0))).unwrap()
    );
    let mut expected = game.clone();
    expected.systems.diplomacy.offers[0].resolved = true;
    expected.systems.diplomacy.offers[0].outcome = Some(OfferOutcome::Unavailable);
    let mut sim = Simulator::new(Arc::new(rules.clone()), game.clone()).unwrap();
    // Settle the initial contact's Writing boost before isolating the response.
    let unit = sim.game.players.get(PlayerId(0)).unwrap().units[0];
    sim.execute(PlayerId(0), EngineCommand::SkipUnit { unit })
        .unwrap();
    let mut expected_engine = sim.game.clone();
    expected_engine.systems.diplomacy.offers[0].resolved = true;
    expected_engine.systems.diplomacy.offers[0].outcome = Some(OfferOutcome::Unavailable);
    let expected_snapshot = Simulator::new(Arc::clone(&sim.rules), expected_engine)
        .unwrap()
        .snapshot_json()
        .unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let rng = sim.game.rng.clone();
    let command = engine_response(0, true);
    sim.validate(PlayerId(0), &command).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    let report = sim.execute(PlayerId(0), command).unwrap();
    assert_eq!(sim.game.rng, rng);
    assert!(report.events.iter().any(|m| m.contains("unavailable")));
    assert!(
        sim.snapshot_json().unwrap() == expected_snapshot,
        "unavailable consent changed the snapshot beyond recording the offer outcome"
    );
    let messages = d::apply_checked(
        &rules,
        &mut game,
        PlayerId(0),
        Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    assert!(messages.iter().any(|m| m.contains("unavailable")));
    assert_eq!(
        serde_json::to_value(game).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
}

fn city_deal_fixture() -> (Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.board = Board::new(
        8,
        5,
        true,
        Plot {
            terrain: Terrain::Mountain,
            ..Plot::default()
        },
    );
    game.units = Default::default();
    game.systems = Default::default();
    for (id, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
        player.civic_research = Default::default();
        player.civics.extend([
            CivicId::CodeOfLaws,
            CivicId::ForeignTrade,
            CivicId::EarlyEmpire,
        ]);
        player
            .policies
            .extend([PolicyKind::Discipline, PolicyKind::UrbanPlanning]);
        player.met.extend(
            [PlayerId(0), PlayerId(1), PlayerId(2)]
                .into_iter()
                .filter(|&p| p != id),
        );
    }
    (rules, game)
}

fn deal_city(game: &mut Game, owner: PlayerId, center: u32, other_plots: &[u32]) -> CityId {
    let plot = PlotId(center);
    let territory = std::iter::once(center)
        .chain(other_plots.iter().copied())
        .map(PlotId);
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        territory: territory.clone().collect(),
        population: 4,
        hp: 200,
        loyalty: 100,
        ..City::default()
    });
    let district = game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::CityCenter,
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    game.players.get_mut(owner).unwrap().cities.push(city);
    for id in territory {
        let tile = game.board.get_mut(id).unwrap();
        tile.owner = Some(owner);
        tile.terrain = Terrain::Grassland;
    }
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.district = Some(district);
    city
}

fn deal_unit(game: &mut Game, owner: PlayerId, plot: u32, kind: UnitKind) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        plot: PlotId(plot),
        kind,
        hp: 100,
        movement: MovementPoints::from_quarters(5),
        attacks_remaining: 1,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn prefer_first_city_fallback(game: &mut Game) -> PlotId {
    // Wheat gives this second-ring plot priority outside both returning cities' first rings.
    let plot = PlotId(3);
    let tile = game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.resource = Some(ResourceKind::Wheat);
    plot
}

fn accept_city_deal(
    rules: Ruleset,
    mut game: Game,
    give: Terms,
    receive: Terms,
    starter_draws: u32,
) -> (Game, Vec<String>) {
    let offer = game.systems.diplomacy.offers.len() as u32;
    d::apply_checked(
        &rules,
        &mut game,
        PlayerId(1),
        Command::Propose {
            target: PlayerId(0),
            give,
            receive,
            duration: 10,
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let mut rng = sim.game.rng.clone();
    for _ in 0..starter_draws {
        rng.gameplay.next_u64();
    }
    let report = sim
        .execute(PlayerId(0), engine_response(offer, true))
        .unwrap();
    assert_eq!(
        sim.game.systems.diplomacy.offers[offer as usize].outcome,
        Some(OfferOutcome::Accepted)
    );
    assert_eq!(sim.game.rng, rng);
    c6_sim::validation::validate_game(&sim.rules, &sim.game).unwrap();
    (sim.game, report.events)
}

#[test]
fn stock_city_deal_keeps_its_luxury_and_access_when_the_source_transfers() {
    let (rules, mut game) = city_deal_fixture();
    let (recipient, proposer) = (PlayerId(0), PlayerId(1));
    let transferred = deal_city(&mut game, proposer, 9, &[]);
    let returned = deal_city(&mut game, recipient, 17, &[]);
    let fallback = prefer_first_city_fallback(&mut game);
    game.board.get_mut(PlotId(17)).unwrap().resource = Some(ResourceKind::Diamonds);
    let garrison = deal_unit(&mut game, proposer, 9, UnitKind::Warrior);

    // Plot 17 forces the first city to claim the Wheat. Its borders block three adjacent
    // claims of the returning city at Plot 17.
    let (game, events) = accept_city_deal(
        rules,
        game,
        Terms {
            cities: vec![transferred],
            ..Terms::default()
        },
        Terms {
            cities: vec![returned],
            luxuries: [(ResourceKind::Diamonds, 1)].into(),
            open_borders: true,
            ..Terms::default()
        },
        4,
    );

    let city = game.cities.get(transferred).unwrap();
    assert_eq!(city.owner, recipient);
    assert!(city.territory.contains(&fallback));
    assert_eq!(game.cities.get(returned).unwrap().owner, proposer);
    assert_eq!(game.systems.diplomacy.treaties.len(), 2);
    assert_eq!(game.units.get(garrison).unwrap().plot, PlotId(9));
    assert!(
        !events
            .iter()
            .any(|event| event.contains("luxury source unavailable"))
    );
    assert!(
        !events
            .iter()
            .any(|event| event.contains("expelled after a city transfer"))
    );
}
