#[path = "support/policy_configuration.rs"]
mod configuration_fixture;

use c6_sim::{
    Command, Simulator,
    action_space::{Availability, from_observation},
    city_economy::{self as economy, Command as Purchase},
    ids::*,
    modifier::{Operation, TilePurchaseCostModifier, TilePurchaseCostRecipient, Value},
    ordinary_content::{self as ordinary, PolicyEffect},
    production_rules::{ProductionRuleSource, adapter::unit_production_breakdown},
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

fn typed_discount(operation: Operation) -> PolicyEffect {
    PolicyEffect::TilePurchaseCostModifier(TilePurchaseCostModifier {
        recipient: TilePurchaseCostRecipient::OwnedCityBorderTilePurchase,
        operation,
    })
}

fn assert_quick_purchase(
    sim: &mut Simulator,
    actor: PlayerId,
    city: CityId,
    plot: PlotId,
    discount: i32,
) {
    let player = sim.game.players.get(actor).unwrap();
    let center = sim.game.cities.get(city).unwrap().plot;
    let distance = sim.game.board.distance(center, plot).unwrap() as i32;
    let tech_percent = (100 * player.technologies.len() / sim.rules.technologies.len()) as i32;
    let civic_percent = (100 * player.civics.len() / sim.rules.civics.len()) as i32;
    let progress_percent = tech_percent.max(civic_percent);
    let rounded_gold = 25 * distance * (100 + 4 * progress_percent) * 67 / 50_000 * 5;
    let cost = rounded_gold * (100 - discount);
    assert_eq!(
        economy::tile_purchase_cost(&sim.rules, &sim.game, city, plot),
        Some(cost)
    );
    sim.game.players.get_mut(actor).unwrap().gold = cost;
    let obs = observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
    assert_eq!(
        obs.domains.tile_purchases.as_ref().unwrap()[&city][&plot].cost,
        Some(cost)
    );
    assert!(from_observation(&sim.rules, &obs).contains(&command(city, plot)));
    sim.execute(actor, command(city, plot)).unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().gold, 0);
    assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(actor));
}

#[test]
fn tile_purchase_cards_discount_only_while_eligible() {
    let early = ["early_empire"];
    let late = ["early_empire", "scorched_earth"];
    for (civics, card, discount) in [
        (&[][..], "land_surveyors", 0),
        (&early[..], "land_surveyors", 20),
        (&late[..], "land_surveyors", 0),
        (&early[..], "expropriation", 0),
        (&late[..], "expropriation", 20),
    ] {
        let (mut sim, actor, city, plot) = fixture(GameSpeed::Quick);
        let player = sim.game.players.get_mut(actor).unwrap();
        player
            .civics
            .extend(civics.iter().map(|&civic| civic.into()));
        player.policies.insert(card.into());
        assert_eq!(
            ordinary::plot_purchase_discount(&sim.rules, &sim.game, actor),
            discount
        );
        assert!(
            sim.rules.policies[card]
                .effects
                .contains(&typed_discount(Operation::AddPercent(
                    Value::TilePurchaseGoldDiscount(20)
                )))
        );

        let expropriation = ProductionRuleSource::Policy("expropriation".into());
        let percent = |unit| {
            unit_production_breakdown(&sim.rules, &sim.game, city, unit, 100)
                .unwrap()
                .contributions
                .into_iter()
                .filter(|entry| entry.source == expropriation)
                .map(|entry| entry.percent)
                .sum::<i32>()
        };
        assert_eq!(
            percent("settler"),
            if card == "expropriation" && discount == 20 {
                50
            } else {
                0
            }
        );
        assert_eq!(percent("warrior"), 0);
        configuration_fixture::repair(&mut sim, actor);
        assert_quick_purchase(&mut sim, actor, city, plot, discount);
    }
}

#[test]
fn authored_legacy_and_typed_tile_purchase_discounts_share_the_quote() {
    let (sim, actor, city, plot) = fixture(GameSpeed::Quick);
    for (effects, discount) in [
        (vec![PolicyEffect::PlotPurchaseDiscount(20)], 20),
        (
            vec![
                typed_discount(Operation::AddPercent(Value::TilePurchaseGoldDiscount(30))),
                PolicyEffect::PlotPurchaseDiscount(5),
            ],
            35,
        ),
    ] {
        let mut rules = (*sim.rules).clone();
        rules.policies.get_mut("land_surveyors").unwrap().effects =
            serde_json::from_value(serde_json::to_value(effects).unwrap()).unwrap();
        let mut authored = Simulator::new(Arc::new(rules), sim.game.clone()).unwrap();
        let player = authored.game.players.get_mut(actor).unwrap();
        player.civics.insert("early_empire".into());
        player.policies.insert("land_surveyors".into());
        assert_eq!(
            ordinary::plot_purchase_discount_for_player(&authored.rules, player),
            discount
        );
        configuration_fixture::repair(&mut authored, actor);
        assert_quick_purchase(&mut authored, actor, city, plot, discount);
    }
}

#[test]
fn typed_tile_purchase_discounts_require_percentage_gold_cost_terms() {
    let (sim, _, _, _) = fixture(GameSpeed::Standard);
    let mut rules = (*sim.rules).clone();
    for operation in [
        Operation::Add(Value::TilePurchaseGoldDiscount(20)),
        Operation::AddPercent(Value::Gold(20)),
        Operation::AddPercent(Value::TilePurchaseGoldDiscount(-1)),
        Operation::AddPercent(Value::TilePurchaseGoldDiscount(101)),
    ] {
        rules.policies.get_mut("land_surveyors").unwrap().effects = vec![typed_discount(operation)];
        assert_eq!(
            c6_sim::validation::validate_game(&rules, &sim.game),
            Err("invalid policy effect: land_surveyors".into())
        );
    }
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
        let cost = 25 * distance * percent / 500 * 500;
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
fn quick_plot_purchase_floors_research_before_rounding_the_gold() {
    let (mut sim, actor, city, _) = fixture(GameSpeed::Quick);
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .board
        .ids()
        .find(|&p| {
            sim.game.board.distance(center, p) == Some(2)
                && economy::eligible_border_tile(&sim.game, city, p, 3)
        })
        .unwrap();
    let tile = sim.game.board.get(plot).unwrap().clone();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.known_plots.insert(plot, tile);
    player.technologies.insert("pottery".into());
    assert_eq!(
        economy::tile_purchase_cost(&sim.rules, &sim.game, city, plot),
        Some(3_000)
    );
    assert_quick_purchase(&mut sim, actor, city, plot, 0);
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

#[test]
fn last_best_west_halves_each_cold_terrain_quote_after_the_policy() {
    use c6_sim::model::Terrain;
    for (terrain, hills, retained) in [
        (Terrain::Snow, false, 40),
        (Terrain::Snow, true, 40),
        (Terrain::Tundra, false, 40),
        (Terrain::Tundra, true, 40),
        (Terrain::Grassland, false, 80),
    ] {
        let (mut sim, actor, city, plot) = fixture(GameSpeed::Quick);
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = terrain;
        tile.hills = hills;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.civilization = "canada".into();
        player.leader = "wilfrid_laurier".into();
        player.civics.insert("early_empire".into());
        player.policies.insert("land_surveyors".into());
        configuration_fixture::repair(&mut sim, actor);
        assert_quick_purchase(&mut sim, actor, city, plot, 100 - retained);
    }
}

#[test]
fn whole_tech_share_precedes_speed_and_five_gold_rounding() {
    let (mut sim, actor, city, _) = fixture(GameSpeed::Marathon);
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            sim.game.board.distance(center, plot) == Some(2)
                && economy::eligible_border_tile(&sim.game, city, plot, 3)
        })
        .unwrap();
    let mut rules = (*sim.rules).clone();
    let technology_keys: Vec<_> = rules.technologies.keys().take(13).cloned().collect();
    rules
        .technologies
        .retain(|key, _| technology_keys.contains(key));
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies = technology_keys.into_iter().take(1).collect();
    player.civics.clear();
    // 1/13 techs is 7% research. 150 × (1 + 4 × 0.07) rounds down to 190 Gold.
    assert_eq!(
        economy::tile_purchase_cost(&rules, &sim.game, city, plot),
        Some(19_000)
    );
}
