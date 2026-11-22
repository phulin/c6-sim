use c6_sim::{
    Command, Simulator,
    action_space::{Availability, from_observation},
    city_economy::{self as economy, Command as Purchase},
    ids::*,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
    visibility::observe_with_rules,
};
use std::sync::Arc;

fn fixture(speed: GameSpeed) -> (Simulator, PlayerId, CityId, PlotId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            game_speed: speed,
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
    let (mut sim, actor, city, plot) = fixture(GameSpeed::Marathon);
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
    for (speed, percent) in [
        (GameSpeed::Online, 50),
        (GameSpeed::Quick, 67),
        (GameSpeed::Standard, 100),
        (GameSpeed::Epic, 150),
        (GameSpeed::Marathon, 300),
    ] {
        let (mut sim, actor, city, plot) = fixture(speed);
        let state = sim
            .game
            .systems
            .city_economy
            .cities
            .entry(city)
            .or_default();
        state.purchased_tiles = 3;
        state.culture_tiles = 2;
        state.border_culture = 321;
        let center = sim.game.cities.get(city).unwrap().plot;
        let distance = sim.game.board.distance(center, plot).unwrap() as i32;
        let cost = (50 + 15 * (distance - 1) + 15) * percent;
        assert_eq!(
            economy::tile_purchase_cost(&sim.rules, &sim.game, city, plot),
            Some(cost)
        );

        sim.game.players.get_mut(actor).unwrap().gold = cost - 1;
        let obs = observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
        assert_eq!(
            obs.domains.tile_purchases.as_ref().unwrap()[&city][&plot].cost,
            None
        );
        assert!(!from_observation(&sim.rules, &obs).contains(&command(city, plot)));
        let before = sim.snapshot_json().unwrap();
        assert!(sim.execute(actor, command(city, plot)).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);

        sim.game.players.get_mut(actor).unwrap().gold = cost;
        let obs = observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
        assert_eq!(
            obs.domains.tile_purchases.as_ref().unwrap()[&city][&plot].cost,
            Some(cost)
        );
        assert_eq!(obs.city_economy.cities[&city].border_culture, 321);
        assert_eq!(
            from_observation(&sim.rules, &obs).availability(&command(city, plot)),
            Some(&Availability::Known)
        );
        let other = sim.game.players.ids().find(|id| *id != actor).unwrap();
        let foreign = observe_with_rules(&sim.rules, &sim.game, other).unwrap();
        assert!(!foreign.city_economy.cities.contains_key(&city));
        assert!(!foreign.domains.tile_purchases.unwrap().contains_key(&city));

        let rng = serde_json::to_string(&sim.game.rng).unwrap();
        let report = sim.execute(actor, command(city, plot)).unwrap();
        assert_eq!(report.events[0], "City economy decision applied");
        assert_eq!(sim.game.players.get(actor).unwrap().gold, 0);
        assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(actor));
        assert!(sim.game.cities.get(city).unwrap().territory.contains(&plot));
        let state = &sim.game.systems.city_economy.cities[&city];
        assert_eq!(state.purchased_tiles, 4);
        assert_eq!(state.culture_tiles, 2);
        assert_eq!(state.border_culture, 321);
        assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
    }
}

#[test]
fn permissions_are_bounded_to_known_local_lots_and_missing_facts_never_guess() {
    let (mut sim, actor, city, plot) = fixture(GameSpeed::Standard);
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
