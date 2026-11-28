use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;

use super::city_state_opening::found_city_state_capital;
use c6_sim::diplomacy::GovernorKind;
use c6_sim::model::GovernmentKind;
use c6_sim::model::PolicyKind;
use c6_sim::{
    Command, Simulator,
    city_economy::{self as economy, BorderCulture, Command as EconomyCommand},
    content::stock_ruleset,
    diplomacy::{self as diplomacy, Command as DiplomaticCommand, Quest},
    engine,
    ids::{CityId, PlayerId, PlotId},
    model::{Era, Governor},
    research::{self, ResearchKind},
    setup::{GameConfig, new_game},
    systems::{CaptureDisposition, PendingCapture, SystemCommand},
    visibility,
};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const CS: PlayerId = PlayerId(2);

fn fixture() -> (Simulator, CityId) {
    let rules = stock_ruleset();
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let city = found_city_state_capital(&mut sim, CS);
    for actor in [A, B] {
        sim.game.active_player = actor;
        configuration_fixture::repair(&mut sim, actor);
    }
    for (actor, player) in sim.game.players.iter_mut() {
        player
            .met
            .extend([A, B, CS].into_iter().filter(|&id| id != actor));
        player.envoys.clear();
    }
    (sim, city)
}

fn send(sim: &mut Simulator, actor: PlayerId) {
    sim.game.active_player = actor;
    sim.game.players.get_mut(actor).unwrap().unassigned_envoys = 1;
    sim.execute(
        actor,
        Command::System(SystemCommand::Diplomacy(DiplomaticCommand::SendEnvoy {
            city_state: CS,
        })),
    )
    .unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().unassigned_envoys, 0);
}

fn size(sim: &Simulator, city: CityId) -> usize {
    sim.game.cities.get(city).unwrap().territory.len()
}

fn nominate(sim: &Simulator, city: CityId) -> PlotId {
    let mut game = sim.game.clone();
    economy::advance_borders(&sim.rules, &mut game, city, 0);
    economy::next_border_tile(&sim.rules, &game, city).unwrap()
}

#[test]
fn contact_award_leaves_borders_and_second_envoy_draws_one_tile() {
    let (mut sim, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let viewer = sim.game.players.get(A).unwrap().units[0];
    sim.game.units.get_mut(viewer).unwrap().plot = center;
    sim.game.players.get_mut(A).unwrap().met.remove(&CS);
    sim.game.systems.diplomacy.first_meet_envoys.clear();

    let opening_size = size(&sim, city);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.systems.diplomacy.first_meet_envoys[&CS], A);
    assert_eq!(diplomacy::effective_envoys(&sim.game, A, CS), 1);
    assert_eq!(size(&sim, city), opening_size);

    let mut expected_rng = sim.game.rng.clone();
    let next = nominate(&sim, city);
    assert_eq!(sim.game.rng, expected_rng);
    expected_rng.gameplay.next_u64();
    send(&mut sim, A);
    assert_eq!(diplomacy::effective_envoys(&sim.game, A, CS), 2);
    assert_eq!(diplomacy::suzerain(&sim.game, CS), None);
    assert_eq!(size(&sim, city), opening_size + 1);
    assert_eq!(sim.game.board.get(next).unwrap().owner, Some(CS));
    assert!(sim.game.cities.get(city).unwrap().territory.contains(&next));
    assert_eq!(economy::next_border_tile(&sim.rules, &sim.game, city), None);
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn trailing_and_tied_envoys_leave_borders_until_a_dispatch_takes_the_lead() {
    let (mut sim, city) = fixture();
    let opening_size = size(&sim, city);
    diplomacy::grant_envoys(&sim.rules, &mut sim.game, A, CS, 2);
    assert_eq!(size(&sim, city), opening_size);

    send(&mut sim, B);
    send(&mut sim, B);
    assert_eq!(diplomacy::effective_envoys(&sim.game, B, CS), 2);
    assert_eq!(size(&sim, city), opening_size);

    send(&mut sim, B);
    assert_eq!(diplomacy::suzerain(&sim.game, CS), Some(B));
    assert_eq!(size(&sim, city), opening_size + 1);
    send(&mut sim, B);
    assert_eq!(size(&sim, city), opening_size + 2);
}

#[test]
fn diplomatic_league_bonus_counts_for_influence_then_the_next_dispatch_claims_one_tile() {
    let (mut sim, city) = fixture();
    let player = sim.game.players.get_mut(A).unwrap();
    player.government = Some(GovernmentKind::ClassicalRepublic);
    player.civics.insert(CivicId::PoliticalPhilosophy);
    sim.game.active_player = A;
    configuration_fixture::select(&mut sim, A, &[PolicyKind::DiplomaticLeague]);

    let opening_size = size(&sim, city);
    send(&mut sim, A);
    assert_eq!(diplomacy::effective_envoys(&sim.game, A, CS), 2);
    assert_eq!(size(&sim, city), opening_size);
    send(&mut sim, A);
    assert_eq!(diplomacy::effective_envoys(&sim.game, A, CS), 3);
    assert_eq!(size(&sim, city), opening_size + 1);
}

#[test]
fn established_amani_affects_the_lead_for_actual_placements() {
    let (mut sim, city) = fixture();
    diplomacy::grant_envoys(&sim.rules, &mut sim.game, A, CS, 2);
    sim.game
        .players
        .get_mut(B)
        .unwrap()
        .governors
        .push(Governor {
            city: Some(city),
            established_turn: sim.game.turn + 1,
            ..Governor::new(GovernorKind::Amani)
        });
    let opening_size = size(&sim, city);
    sim.game.turn += 1;
    assert_eq!(diplomacy::effective_envoys(&sim.game, B, CS), 2);
    assert_eq!(size(&sim, city), opening_size);
    send(&mut sim, B);
    assert_eq!(diplomacy::suzerain(&sim.game, CS), Some(B));
    assert_eq!(size(&sim, city), opening_size + 1);
}

#[test]
fn a_completed_quest_uses_the_dispatch_growth_rule() {
    let (mut sim, city) = fixture();
    diplomacy::grant_envoys(&sim.rules, &mut sim.game, A, CS, 1);
    sim.game.active_player = CS;
    sim.execute(
        CS,
        Command::System(SystemCommand::Diplomacy(DiplomaticCommand::IssueQuest {
            target: A,
            quest: Quest::BoostTechnology(TechnologyId::Pottery),
        })),
    )
    .unwrap();
    let opening_size = size(&sim, city);
    assert!(
        research::grant_boost(
            &sim.rules,
            &mut sim.game,
            A,
            &ResearchKey::Technology(TechnologyId::Pottery),
            ResearchKind::Technology,
        )
        .unwrap()
    );
    assert_eq!(diplomacy::effective_envoys(&sim.game, A, CS), 2);
    assert_eq!(size(&sim, city), opening_size + 1);
}

#[test]
fn liberation_claims_one_tile_per_base_envoy_in_the_world_era() {
    let (mut sim, city) = fixture();
    sim.game.world.era = Era::Renaissance;
    engine::transfer_city(&sim.rules, &mut sim.game, city, A).unwrap();
    sim.game.systems.pending_captures.insert(
        city,
        PendingCapture {
            captor: A,
            previous_owner: CS,
        },
    );
    let opening_size = size(&sim, city);
    sim.game.active_player = A;
    sim.execute(
        A,
        Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Liberate,
        }),
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().owner, CS);
    assert_eq!(diplomacy::effective_envoys(&sim.game, A, CS), 6);
    assert_eq!(size(&sim, city), opening_size + 6);
}

#[test]
fn city_state_decisions_exclude_tile_purchase_and_culture_leaves_borders() {
    let (mut sim, city) = fixture();
    let plot = nominate(&sim, city);
    assert!(economy::eligible_border_tile(&sim.game, city, plot, 3));
    sim.game.active_player = CS;
    sim.game.players.get_mut(CS).unwrap().gold.set_cents(1_000);
    assert_eq!(
        economy::tile_purchase_cost(&sim.rules, &sim.game, city, plot),
        None
    );
    let view = sim.player_view().unwrap();
    assert!(view.known_plot(plot).is_some());
    let buy = Command::System(SystemCommand::CityEconomy(EconomyCommand::BuyTile {
        city,
        plot,
    }));
    assert!(!view.allows(&buy).unwrap());
    assert!(sim.execute(CS, buy).is_err());

    let opening_size = size(&sim, city);
    let state = sim
        .game
        .systems
        .city_economy
        .cities
        .entry(city)
        .or_default();
    let bank = BorderCulture::from_hundredths(900);
    state.border_culture = bank;
    state.culture_tiles = 4;
    let mut expected_rng = sim.game.rng.clone();
    expected_rng.gameplay.next_u64();
    assert!(economy::advance_borders(&sim.rules, &mut sim.game, city, 100_000).is_empty());
    let state = &sim.game.systems.city_economy.cities[&city];
    assert_eq!((state.border_culture, state.culture_tiles), (bank, 4));
    assert_eq!(
        economy::next_border_tile(&sim.rules, &sim.game, city),
        Some(plot)
    );
    assert_eq!(size(&sim, city), opening_size);
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn claims_stop_when_surrounded_and_leave_the_culture_and_purchase_counters_intact() {
    let (mut sim, city) = fixture();
    let available = nominate(&sim, city);
    let opening_size = size(&sim, city);
    for plot in sim.game.board.ids().collect::<Vec<_>>() {
        let tile = sim.game.board.get_mut(plot).unwrap();
        if plot != available && tile.owner.is_none() {
            tile.owner = Some(B);
        }
    }
    let state = sim
        .game
        .systems
        .city_economy
        .cities
        .entry(city)
        .or_default();
    let bank = BorderCulture::from_hundredths(50);
    state.border_culture = bank;
    state.culture_tiles = 2;
    state.purchased_tiles = 3;
    diplomacy::grant_envoys(&sim.rules, &mut sim.game, A, CS, 1);
    send(&mut sim, A);
    send(&mut sim, A);
    assert_eq!(diplomacy::effective_envoys(&sim.game, A, CS), 3);
    assert_eq!(size(&sim, city), opening_size + 1);
    assert_eq!(economy::next_border_tile(&sim.rules, &sim.game, city), None);
    let state = &sim.game.systems.city_economy.cities[&city];
    assert_eq!(
        (
            state.border_culture,
            state.culture_tiles,
            state.purchased_tiles
        ),
        (bank, 2, 3)
    );
}
