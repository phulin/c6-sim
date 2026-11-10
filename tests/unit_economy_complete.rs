use c6_sim::{
    Command, GameConfig, Simulator,
    civilization::CivilizationSelection,
    engine::{Currency, complete_city_production},
    ids::{CityId, PlayerId},
    model::Production,
    production,
    rules::Ruleset,
    setup::new_game_with_roster,
    unit_economy::{self, UpgradeDiscount, UpgradeFacts},
    visibility::{observe_with_rules, refresh_visibility},
};
use std::sync::Arc;

fn fixture() -> (Simulator, PlayerId, CityId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
        &[CivilizationSelection {
            civilization: "america".into(),
            leader: rules.civilizations["america"].default_leader.clone(),
        }],
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let settler = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == "settler")
        .unwrap();
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Capital".into(),
        },
    )
    .unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert("iron_working".into());
    let city = player.cities[0];
    (sim, actor, city)
}

fn set_funds(sim: &mut Simulator, actor: PlayerId, gold: i32, iron: i32) {
    let player = sim.game.players.get_mut(actor).unwrap();
    player.gold = gold;
    player.resources.insert("iron".into(), iron);
}

fn stock(sim: &Simulator, actor: PlayerId) -> i32 {
    sim.game.players.get(actor).unwrap().resources["iron"]
}

fn observed_construction(sim: &Simulator, actor: PlayerId, command: &Command) -> bool {
    let view = observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
    c6_sim::query::construction::observed_production_options(&sim.rules, &view)
        .iter()
        .any(|family| family.choices.contains(command))
}

#[test]
fn standard_speed_upgrade_examples_and_formations_use_base_production_difference() {
    let rules = Ruleset::stock();
    let warrior = &rules.units["warrior"];
    let swordsman = &rules.units["swordsman"];
    for (key, gold) in [
        ("swordsman", 11_000),
        ("hypaspist", 13_000),
        ("legion", 15_000),
    ] {
        let quote = unit_economy::upgrade_quote(
            warrior,
            &rules.units[key],
            UpgradeDiscount::default(),
            UpgradeFacts::default(),
        );
        assert_eq!(quote.gold, gold, "{key}");
    }
    for size in [2, 3] {
        let quote = unit_economy::upgrade_quote(
            warrior,
            swordsman,
            UpgradeDiscount::default(),
            UpgradeFacts {
                formation_size: size,
                ..Default::default()
            },
        );
        assert_eq!(quote.gold, 11_000 * i32::from(size));
        assert_eq!(quote.resource.unwrap().amount, 20 * i32::from(size));
    }
    let cards = ["professional_army".to_owned(), "retinues".to_owned()].into();
    let quote = unit_economy::upgrade_quote(
        warrior,
        swordsman,
        unit_economy::policy_upgrade_discount(&rules, &cards),
        UpgradeFacts::default(),
    );
    assert_eq!(quote.gold, 5_500);
    assert_eq!(quote.resource.unwrap().amount, 10);
    assert!(
        unit_economy::upgrade_quote(
            swordsman,
            &rules.units["man_at_arms"],
            UpgradeDiscount::default(),
            UpgradeFacts::default()
        )
        .resource
        .is_none()
    );
    assert!(swordsman.requirements.resource.is_none());
    assert!(rules.units["rough_rider"].resource_cost.is_none());
}

#[test]
fn rejected_upgrade_preserves_both_balances_and_owned_choices_use_the_same_quote() {
    let (mut sim, actor, city) = fixture();
    let id = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == "warrior")
        .unwrap();
    sim.game.units.get_mut(id).unwrap().plot = sim.game.cities.get(city).unwrap().plot;
    refresh_visibility(&sim.rules, &mut sim.game);
    let command = Command::UpgradeUnit { unit: id };

    for (gold, iron) in [(11_000, 0), (11_000, 19), (10_999, 20)] {
        set_funds(&mut sim, actor, gold, iron);
        let before = sim.snapshot_json().unwrap();
        let view = observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
        assert!(!unit_economy::observed_upgrades(&sim.rules, &view).contains(&command));
        assert!(sim.execute(actor, command.clone()).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }
    set_funds(&mut sim, actor, 11_000, 20);
    let view = observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
    assert!(unit_economy::observed_upgrades(&sim.rules, &view).contains(&command));
    sim.execute(actor, command).unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().gold, 0);
    assert_eq!(stock(&sim, actor), 0);
    assert_eq!(sim.game.units.get(id).unwrap().kind, "swordsman");
}

#[test]
fn training_payment_survives_switch_snapshot_and_completion_at_zero_stock() {
    let (mut sim, actor, city) = fixture();
    let item = Production::Unit("swordsman".into());
    let train = Command::SetProduction {
        city,
        production: item.clone(),
    };
    set_funds(&mut sim, actor, 0, 19);
    let before = sim.snapshot_json().unwrap();
    assert!(!observed_construction(&sim, actor, &train));
    assert!(sim.execute(actor, train.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    set_funds(&mut sim, actor, 0, 20);
    assert!(observed_construction(&sim, actor, &train));
    sim.execute(actor, train.clone()).unwrap();
    assert_eq!(stock(&sim, actor), 0);
    production::add(&sim.rules, &mut sim.game, city, 900).unwrap();
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();

    assert!(observed_construction(&sim, actor, &train));
    sim.execute(actor, train.clone()).unwrap();
    let entry = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .production_bank
        .investment(&item)
        .unwrap();
    assert_eq!(entry.invested, 900);
    assert_eq!(entry.upfront_resources["iron"], 20);
    production::add(&sim.rules, &mut sim.game, city, 8_100).unwrap();
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
    assert_eq!(stock(&sim, actor), 0);
    assert!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .investment(&item)
            .is_none()
    );
    assert!(sim.execute(actor, train).is_err());
}

#[test]
fn purchasing_a_separate_copy_requires_its_own_stock_and_gold() {
    let (mut sim, actor, city) = fixture();
    let item = Production::Unit("swordsman".into());
    set_funds(&mut sim, actor, 100_000, 20);
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    let purchase = Command::Purchase {
        city,
        item: item.clone(),
        currency: Currency::Gold,
    };
    let before = sim.snapshot_json().unwrap();
    assert!(!observed_construction(&sim, actor, &purchase));
    assert!(sim.execute(actor, purchase.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    set_funds(&mut sim, actor, 0, 20);
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, purchase.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    set_funds(&mut sim, actor, 100_000, 20);
    assert!(observed_construction(&sim, actor, &purchase));
    sim.execute(actor, purchase).unwrap();
    assert_eq!(stock(&sim, actor), 0);
    assert_eq!(sim.game.players.get(actor).unwrap().gold, 64_000);
    let city = sim.game.cities.get(city).unwrap();
    assert_eq!(city.production.as_ref(), Some(&item));
    assert_eq!(
        city.production_bank
            .investment(&item)
            .unwrap()
            .upfront_resources["iron"],
        20
    );
}
