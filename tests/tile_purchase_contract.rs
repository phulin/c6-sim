use c6_sim::{
    Command, Simulator,
    action_space::{Availability, from_observation},
    city_economy::{self as economy, Command as Purchase},
    ids::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility::observe_with_rules,
};
use std::sync::Arc;

fn fixture() -> (Simulator, PlayerId, CityId, PlotId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, found).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let plot = sim
        .game
        .board
        .ids()
        .find(|p| economy::eligible_border_tile(&sim.game, city, *p, 3))
        .unwrap();
    sim.game.players.get_mut(actor).unwrap().gold = 1_000_000;
    let tile = sim.game.board.get(plot).unwrap().clone();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(plot, tile);
    (sim, actor, city, plot)
}
fn command(city: CityId, plot: PlotId) -> Command {
    Command::System(SystemCommand::CityEconomy(Purchase::BuyTile { city, plot }))
}

#[test]
fn stale_unseen_claim_blocks_purchase_without_refreshing_knowledge_or_revealing_owner() {
    let (mut sim, actor, city, plot) = fixture();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&plot);
    sim.game.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    let before = sim.snapshot_json().unwrap();
    let obs = observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
    assert_eq!(obs.known_tiles[&plot].owner, None);
    assert!(!obs.visible.contains(&plot));
    assert_eq!(
        obs.domains.tile_purchases.as_ref().unwrap()[&city][&plot].cost,
        None
    );
    assert!(!from_observation(&sim.rules, &obs).contains(&command(city, plot)));
    assert!(sim.execute(actor, command(city, plot)).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    // Changing a hidden claimant must not disclose its identity through permissions.
    sim.game.board.get_mut(plot).unwrap().owner = Some(actor);
    let other = observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
    assert_eq!(obs.domains.tile_purchases, other.domains.tile_purchases);
}

#[test]
fn purchase_permissions_use_current_kernel_price_and_preserve_counters_and_rng() {
    let (mut sim, actor, city, plot) = fixture();
    let cost = economy::tile_purchase_cost(&sim.rules, &sim.game, city, plot).unwrap();
    sim.game.players.get_mut(actor).unwrap().gold = cost - 1;
    let obs = observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
    assert_eq!(
        obs.domains.tile_purchases.as_ref().unwrap()[&city][&plot].cost,
        None
    );
    assert!(!from_observation(&sim.rules, &obs).contains(&command(city, plot)));
    sim.game.players.get_mut(actor).unwrap().gold = cost;
    let obs = observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
    let space = from_observation(&sim.rules, &obs);
    assert_eq!(
        obs.domains.tile_purchases.as_ref().unwrap()[&city][&plot].cost,
        Some(cost)
    );
    assert_eq!(
        space.availability(&command(city, plot)),
        Some(&Availability::Known)
    );
    let rng = serde_json::to_string(&sim.game.rng).unwrap();
    let culture = sim
        .game
        .systems
        .city_economy
        .cities
        .get(&city)
        .map_or(0, |s| s.culture_tiles);
    economy::validate(
        &sim.rules,
        &sim.game,
        actor,
        &Purchase::BuyTile { city, plot },
    )
    .unwrap();
    economy::apply(
        &sim.rules,
        &mut sim.game,
        actor,
        Purchase::BuyTile { city, plot },
    );
    assert_eq!(sim.game.players.get(actor).unwrap().gold, 0);
    assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(actor));
    assert!(sim.game.cities.get(city).unwrap().territory.contains(&plot));
    assert_eq!(
        sim.game.systems.city_economy.cities[&city].purchased_tiles,
        1
    );
    assert_eq!(
        sim.game.systems.city_economy.cities[&city].culture_tiles,
        culture
    );
    assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
}

#[test]
fn permissions_are_bounded_to_known_local_lots_and_missing_facts_never_guess() {
    let (mut sim, actor, city, plot) = fixture();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .remove(&plot);
    let obs = observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
    assert!(!obs.domains.tile_purchases.as_ref().unwrap()[&city].contains_key(&plot));
    let c = sim.game.cities.get(city).unwrap();
    for lots in obs.domains.tile_purchases.as_ref().unwrap().values() {
        for p in lots.keys() {
            assert!(obs.known_tiles.contains_key(p));
            assert!(sim.game.board.distance(c.plot, *p).unwrap() <= 3);
            assert!(
                sim.game
                    .board
                    .neighbors(*p)
                    .iter()
                    .any(|n| c.territory.contains(n))
            );
        }
    }
    let mut missing = obs;
    missing.domains.tile_purchases = None;
    let space = from_observation(&sim.rules, &missing);
    assert!(!space.contains(&command(city, plot)));
    assert!(
        space
            .unavailable_domains
            .iter()
            .any(|d| d.domain == c6_sim::action_space::ActionDomain::CityEconomy)
    );
}
