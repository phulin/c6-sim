#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::{
    Simulator,
    capital::CapitalIdentity,
    diplomacy::{self, Command, DefectionKind},
    engine::{self, AttackMode, AttackTarget},
    espionage::{self, Mission, MissionState, Spy},
    ids::*,
    model::{Era, Game, PlayerKind, Production, Terrain},
    rng::Rng,
    systems::SystemCommand,
};

const CHALLENGER: PlayerId = PlayerId(0);
const OUTGOING: PlayerId = PlayerId(1);

fn pressured_city() -> (Simulator, CityId) {
    let (mut sim, _, target, _, _) = support::fixture();
    for (actor, other) in [(CHALLENGER, OUTGOING), (OUTGOING, CHALLENGER)] {
        sim.game.players.get_mut(actor).unwrap().met.insert(other);
    }
    let source = support::city(&mut sim.game, CHALLENGER.0, PlotId(40));
    sim.game.cities.get_mut(source).unwrap().population = 30;
    sim.game.cities.get_mut(target).unwrap().loyalty = 1;
    assert!(diplomacy::loyalty_change(&sim.rules, &sim.game, target) < 0);
    (sim, target)
}

fn defenders(game: &Game, city: CityId) -> Vec<(UnitId, &str, PlotId)> {
    let owner = game.cities.get(city).unwrap().owner;
    let player = game.players.get(owner).unwrap();
    assert_eq!(player.kind, PlayerKind::FreeCities);
    player
        .units
        .iter()
        .map(|&id| {
            let unit = game.units.get(id).unwrap();
            assert_eq!(unit.owner, owner);
            (id, unit.kind.as_str(), unit.plot)
        })
        .collect()
}

fn last_city(founded: bool) -> (Simulator, CityId, UnitId) {
    let (mut sim, city) = pressured_city();
    let spare = sim.game.players.get(OUTGOING).unwrap().cities[1];
    engine::transfer_city(&sim.rules, &mut sim.game, spare, CHALLENGER).unwrap();
    if founded {
        let state = sim.game.cities.get(city).unwrap();
        let player = sim.game.players.get_mut(OUTGOING).unwrap();
        player.capital = Some(city);
        player.capital_identity = Some(CapitalIdentity {
            first_founded_plot: state.plot,
            domination_city: city,
        });
    } else {
        // Both cities were acquired through transfer before the player founded one.
        for acquired in [city, spare] {
            sim.game.cities.get_mut(acquired).unwrap().founder = CHALLENGER;
        }
    }
    let settler = support::unit(&mut sim, OUTGOING.0, "settler", PlotId(100));
    sim.game.units.get_mut(settler).unwrap().movement = c6_sim::MovementPoints::ZERO;
    support::activate(&mut sim, CHALLENGER);
    (sim, city, settler)
}

#[test]
fn final_city_revolt_eliminates_a_founded_major_before_readiness() {
    for founded in [true, false] {
        let (mut sim, city, settler) = last_city(founded);
        assert!(diplomacy::loyalty_change(&sim.rules, &sim.game, city) < 0);
        let challenger = sim.game.players.get_mut(CHALLENGER).unwrap();
        challenger.research.selected = Some("pottery".into());
        challenger.civic_research.selected = Some("code_of_laws".into());
        for &city in &challenger.cities {
            sim.game.cities.get_mut(city).unwrap().production =
                Some(Production::Unit("warrior".into()));
        }
        let outcome = sim.execute(CHALLENGER, engine::Command::EndTurn).unwrap();
        let recipient = sim.game.cities.get(city).unwrap().owner;
        assert_eq!(
            sim.game.players.get(recipient).unwrap().kind,
            PlayerKind::FreeCities
        );
        let former = sim.game.players.get(OUTGOING).unwrap();
        assert!(former.cities.is_empty());
        assert!(former.capital.is_none());
        assert_eq!(former.capital_identity.is_some(), founded);
        assert_eq!(former.alive, !founded);
        if founded {
            assert_eq!(sim.game.active_player, recipient);
            assert_eq!(outcome.next_player, Some(recipient));
            assert!(former.units.is_empty());
            assert!(!sim.game.units.contains(settler));
        } else {
            assert_eq!(sim.game.active_player, OUTGOING);
            assert_eq!(outcome.next_player, Some(OUTGOING));
            assert_eq!(former.units, [settler]);
            assert!(sim.game.units.get(settler).unwrap().movement > c6_sim::MovementPoints::ZERO);
        }
    }
}

#[test]
fn accepting_court_of_love_on_the_final_city_removes_remaining_units() {
    let (mut sim, city, settler) = last_city(true);
    let challenger = sim.game.players.get_mut(CHALLENGER).unwrap();
    challenger.civilization = "france".into();
    challenger.leader = "eleanor".into();
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    assert_eq!(
        sim.game.systems.diplomacy.defections[&city].kind,
        DefectionKind::CourtOfLove
    );
    assert!(sim.game.players.get(OUTGOING).unwrap().alive);
    assert!(sim.game.units.contains(settler));

    sim.execute(
        CHALLENGER,
        engine::Command::System(SystemCommand::Diplomacy(Command::RespondDefection {
            city,
            accept: true,
        })),
    )
    .unwrap();

    assert_eq!(sim.game.cities.get(city).unwrap().owner, CHALLENGER);
    let former = sim.game.players.get(OUTGOING).unwrap();
    assert!(!former.alive);
    assert!(former.cities.is_empty());
    assert!(former.units.is_empty());
    assert!(!sim.game.units.contains(settler));
}

#[test]
fn revolt_deploys_two_generic_melee_units_from_the_previous_owners_technology() {
    let (mut sim, city) = pressured_city();
    let center = sim.game.cities.get(city).unwrap().plot;
    sim.game.cities.get_mut(city).unwrap().founder = CHALLENGER;
    sim.game
        .players
        .get_mut(CHALLENGER)
        .unwrap()
        .technologies
        .insert("satellites".into());
    let previous = sim.game.players.get_mut(OUTGOING).unwrap();
    previous.era = Era::Future;
    previous.technologies.insert("iron_working".into());
    previous.resources.clear();
    sim.game.world.era = Era::Future;

    let rng = sim.game.rng.clone();
    let turn = sim.game.turn;
    let mut replay: Game =
        serde_json::from_str(&serde_json::to_string(&sim.game).unwrap()).unwrap();
    diplomacy::settle_city_loyalty(&sim.rules, &mut replay, city);
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    let spawned = defenders(&sim.game, city);
    assert_eq!(
        spawned
            .iter()
            .map(|&(_, kind, plot)| (kind, plot))
            .collect::<Vec<_>>(),
        [("swordsman", center), ("swordsman", PlotId(38))]
    );
    assert_eq!(defenders(&replay, city), spawned);
    assert_eq!(sim.game.rng, rng);
    assert_eq!(sim.game.turn, turn);
    assert_eq!(sim.game.cities.get(city).unwrap().loyalty, 100);
    let ids: Vec<_> = spawned.iter().map(|&(id, ..)| id).collect();

    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    let spawned = defenders(&sim.game, city);
    assert_eq!(spawned.iter().map(|&(id, ..)| id).collect::<Vec<_>>(), ids);

    let free_cities = sim.game.cities.get(city).unwrap().owner;
    sim.game.cities.get_mut(city).unwrap().loyalty = 1;
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    let intent = sim.game.systems.diplomacy.defections[&city];
    assert_eq!(intent.kind, DefectionKind::FreeCity);
    let command = Command::RespondDefection { city, accept: true };
    diplomacy::validate(&sim.rules, &sim.game, intent.recipient, &command).unwrap();
    diplomacy::apply(&sim.rules, &mut sim.game, intent.recipient, command);
    assert_eq!(sim.game.cities.get(city).unwrap().owner, intent.recipient);
    assert_eq!(sim.game.players.get(free_cities).unwrap().units, ids);
    assert_eq!(sim.game.units.len(), ids.len());
}

#[test]
fn crowded_revolt_uses_only_legal_owned_land_and_allows_fewer_defenders() {
    for terrain in [Terrain::Grassland, Terrain::Mountain] {
        let (mut sim, city) = pressured_city();
        let center = sim.game.cities.get(city).unwrap().plot;
        let coastal = PlotId(38);
        let last = PlotId(55);
        let occupant = support::unit(&mut sim, OUTGOING.0, "warrior", center);
        sim.game.board.get_mut(coastal).unwrap().terrain = Terrain::Coast;
        sim.game.board.get_mut(last).unwrap().terrain = terrain;
        assert!(sim.game.board.neighbors(center).iter().any(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.terrain == Terrain::Grassland && tile.owner.is_none()
        }));
        diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);

        let spawned = defenders(&sim.game, city);
        assert_eq!(spawned.len(), usize::from(terrain == Terrain::Grassland));
        if let Some(&(_, kind, plot)) = spawned.first() {
            assert_eq!((kind, plot), ("warrior", last));
        }
        assert_eq!(sim.game.units.get(occupant).unwrap().plot, center);
    }
}

#[test]
fn court_of_love_spawns_only_when_the_offer_falls_back_to_rebellion() {
    for response in [Some(true), Some(false), None] {
        let (mut sim, city) = pressured_city();
        let challenger = sim.game.players.get_mut(CHALLENGER).unwrap();
        challenger.civilization = "france".into();
        challenger.leader = "eleanor".into();
        diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
        assert_eq!(
            sim.game.systems.diplomacy.defections[&city].kind,
            DefectionKind::CourtOfLove
        );
        assert!(sim.game.units.is_empty());
        if let Some(accept) = response {
            let command = Command::RespondDefection { city, accept };
            diplomacy::validate(&sim.rules, &sim.game, CHALLENGER, &command).unwrap();
            diplomacy::apply(&sim.rules, &mut sim.game, CHALLENGER, command);
        } else {
            sim.game.players.get_mut(CHALLENGER).unwrap().leader = "catherine_de_medici".into();
            diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
        }

        if response == Some(true) {
            assert_eq!(sim.game.cities.get(city).unwrap().owner, CHALLENGER);
            assert!(sim.game.units.is_empty());
        } else {
            assert_eq!(defenders(&sim.game, city).len(), 2);
        }
    }
}

#[test]
fn successful_foment_unrest_deploys_defenders_at_loyalty_settlement() {
    let (mut sim, city) = pressured_city();
    let center = sim.game.cities.get(city).unwrap().plot;
    let spy_id = support::unit(&mut sim, CHALLENGER.0, "spy", center);
    let mission = Mission::FomentUnrest;
    sim.game.systems.espionage.spies.insert(
        spy_id,
        Spy {
            owner: CHALLENGER,
            level: 3,
            promotions: espionage::PROMOTIONS.into_iter().take(3).collect(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Default::default(),
            intel: vec![],
            status: MissionState::Active {
                city,
                owner: OUTGOING,
                mission,
                district: None,
                due: sim.game.turn,
            },
        },
    );
    let seed = (0..1000)
        .find(|&seed| Rng::new(seed).below(216).unwrap() == 215)
        .unwrap();
    sim.game.rng.gameplay = Rng::new(seed);
    let mut expected_rng = sim.game.rng.clone();
    expected_rng.gameplay.below(216).unwrap();

    espionage::on_player_turn(&sim.rules, &mut sim.game, CHALLENGER);
    let target = sim.game.cities.get(city).unwrap();
    assert_eq!((target.owner, target.loyalty), (OUTGOING, 0));
    assert_eq!(sim.game.units.len(), 1);
    assert_eq!(sim.game.rng, expected_rng);

    sim.game.turn += 1;
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    let spawned = defenders(&sim.game, city);
    assert_eq!(spawned.len(), 2);
    assert_eq!(spawned[0].2, center);
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn military_capture_does_not_grant_revolt_defenders() {
    let (mut sim, _, city, _, _) = support::fixture();
    let target = sim.game.cities.get_mut(city).unwrap();
    target.loyalty = 0;
    target.hp = 1;
    let from = PlotId(40);
    let attacker = support::unit(&mut sim, CHALLENGER.0, "tank", from);
    sim.execute(
        CHALLENGER,
        support::attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().owner, CHALLENGER);
    assert_eq!(sim.game.units.len(), 1);
}
