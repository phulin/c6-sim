use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::membership::CivicId;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;

use c6_sim::model::PolicyKind;
use c6_sim::{
    Command, Simulator,
    city_economy::{self as economy, Command as Purchase},
    ids::*,
    model::Treasury,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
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
    crate::founding::found_first_city(&mut sim, actor);
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let plot = sim
        .game
        .board
        .ids()
        .find(|p| economy::eligible_border_tile(&sim.game, city, *p, 3))
        .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(1_000_000);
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
fn stock_whole_gold_purchase_preserves_the_raw_treasury_remainder() {
    let (mut sim, actor, city, plot) = fixture(GameSpeed::Standard);
    let cost = economy::tile_purchase_cost(&sim.rules, &sim.game, city, plot).unwrap();
    assert_eq!(cost % 100, 0);
    let raw_cost = cost / 100 * 256;
    let buy = command(city, plot);
    sim.game.players.get_mut(actor).unwrap().gold = Treasury::from_stock_q8(raw_cost - 1);
    assert!(sim.validate(actor, &buy).is_err());
    assert!(
        !sim.player_view()
            .unwrap()
            .city_economy_options(city)
            .contains(&buy)
    );

    sim.game.players.get_mut(actor).unwrap().gold = Treasury::from_stock_q8(raw_cost + 3);
    sim.execute(actor, buy).unwrap();
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold,
        Treasury::from_stock_q8(3)
    );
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
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(cost);
    assert!(
        sim.player_view()
            .unwrap()
            .city_economy_options(city)
            .contains(&command(city, plot))
    );
    sim.execute(actor, command(city, plot)).unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 0);
    assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(actor));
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
    let view = sim.player_view().unwrap();
    assert_eq!(view.known_plot(plot).unwrap().owner, None);
    assert!(!view.is_visible(plot));
    let choices = view.city_economy_options(city);
    assert!(!choices.contains(&command(city, plot)));
    assert!(sim.execute(actor, command(city, plot)).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    sim.game.board.get_mut(plot).unwrap().owner = Some(actor);
    let view = sim.player_view().unwrap();
    assert_eq!(view.known_plot(plot).unwrap().owner, None);
    assert_eq!(view.city_economy_options(city), choices);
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
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Canada));
        player.leader = Some(LeaderKind::WilfridLaurier);
        player.civics.insert(CivicId::EarlyEmpire);
        player.policies.insert(PolicyKind::LandSurveyors);
        configuration_fixture::repair(&mut sim, actor);
        assert_quick_purchase(&mut sim, actor, city, plot, 100 - retained);
    }
}

#[test]
fn border_purchase_discount_checks_the_buying_city() {
    use c6_sim::modifier::recipient::{CityCondition, CityModifier, Modifier};

    let (mut sim, actor, city, plot) = fixture(GameSpeed::Quick);
    let policy = Arc::make_mut(&mut sim.rules)
        .policies
        .get_mut(PolicyKind::LandSurveyors)
        .unwrap();
    let discount = policy
        .modifiers
        .iter_mut()
        .find_map(|modifier| match modifier {
            Modifier::City(CityModifier::BorderTileGoldDiscountPercent(adjustment)) => {
                Some(adjustment)
            }
            _ => None,
        });
    discount.unwrap().conditions.push(CityCondition::City(
        c6_sim::ordinary_content::CityCondition::PopulationAtLeast(3),
    ));
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::EarlyEmpire);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert(PolicyKind::LandSurveyors);
    configuration_fixture::repair(&mut sim, actor);
    let mut control_rules = (*sim.rules).clone();
    control_rules
        .policies
        .get_mut(PolicyKind::LandSurveyors)
        .unwrap()
        .modifiers
        .clear();
    assert_eq!(
        economy::tile_purchase_cost(&sim.rules, &sim.game, city, plot),
        economy::tile_purchase_cost(&control_rules, &sim.game, city, plot)
    );
    sim.game.cities.get_mut(city).unwrap().population = 3;
    assert_quick_purchase(&mut sim, actor, city, plot, 20);
}
