use c6_sim::model::UnitKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::GovernmentKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::PolicyKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use super::owner_activation::next_activation;
use c6_sim::{
    Command, GameConfig, Simulator,
    civilization::CivilizationSelection,
    engine::Currency,
    ids::{CityId, PlayerId},
    model::{PlayerKind, Production, VictoryConditions, VictoryKind},
    modifier::{Operation, UpgradeCostChannel, UpgradeCostModifier, UpgradeCostRecipient, Value},
    ordinary_content::PolicyEffect,
    production,
    rules::Ruleset,
    setup::{GameSpeed, new_game_with_roster},
    unit_economy::{self, UpgradeDiscount, UpgradeFacts},
    visibility::refresh_visibility,
};
use std::sync::Arc;

fn fixture() -> (Simulator, PlayerId, CityId) {
    fixture_with_city_states(0)
}

fn fixture_with_city_states(city_states: u32) -> (Simulator, PlayerId, CityId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 1,
            city_states,
            barbarians: false,
            victory_conditions: VictoryConditions::from_enabled(
                VictoryKind::ALL
                    .into_iter()
                    .filter(|&kind| kind != VictoryKind::Domination),
            ),
            ..Default::default()
        },
        &[CivilizationSelection {
            civilization: CivilizationKind::America,
            leader: rules.civilizations[CivilizationKind::America]
                .default_leader
                .unwrap(),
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
        .find(|id| sim.game.units.get(*id).unwrap().kind == UnitKind::Settler)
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
    player.technologies.insert(TechnologyId::IronWorking);
    let city = player.cities[0];
    (sim, actor, city)
}

fn set_funds(sim: &mut Simulator, actor: PlayerId, gold: i32, iron: i32) {
    let player = sim.game.players.get_mut(actor).unwrap();
    player.gold.set_cents(gold);
    player.resources.insert(ResourceKind::Iron, iron);
}

fn stock(sim: &Simulator, actor: PlayerId) -> i32 {
    sim.game.players.get(actor).unwrap().resources[ResourceKind::Iron]
}

fn observed_construction(sim: &Simulator, actor: PlayerId, command: &Command) -> bool {
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), actor);
    view.allows(command).unwrap()
}

#[test]
fn standard_speed_upgrade_examples_and_formations_use_base_production_difference() {
    let rules = Ruleset::stock();
    let warrior = &rules.units[UnitKind::Warrior];
    let swordsman = &rules.units[UnitKind::Swordsman];
    for (key, gold) in [
        (UnitKind::Swordsman, 11_000),
        (UnitKind::Hypaspist, 13_000),
        (UnitKind::Legion, 15_000),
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
    let cards = [PolicyKind::ProfessionalArmy, PolicyKind::Retinues].into();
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
            &rules.units[UnitKind::ManAtArms],
            UpgradeDiscount::default(),
            UpgradeFacts::default()
        )
        .resource
        .is_none()
    );
    assert!(swordsman.requirements.resource.is_none());
    assert!(rules.units[UnitKind::RoughRider].resource_cost.is_none());
}

#[test]
fn stock_field_upgrade_applies_raven_king_before_policy_cost_reduction() {
    for (acquisition, levied, policy, civic, expected) in [
        (20, false, None, None, 13),
        (20, true, None, None, 3),
        (
            20,
            false,
            Some(PolicyKind::Retinues),
            Some(CivicId::Mercenaries),
            7,
        ),
        (
            20,
            true,
            Some(PolicyKind::Retinues),
            Some(CivicId::Mercenaries),
            2,
        ),
        (
            20,
            true,
            Some(PolicyKind::ForceModernization),
            Some(CivicId::Urbanization),
            2,
        ),
        (
            1,
            true,
            Some(PolicyKind::Retinues),
            Some(CivicId::Mercenaries),
            0,
        ),
    ] {
        let (mut sim, actor, city) = fixture_with_city_states(1);
        let player = sim.game.players.get_mut(actor).unwrap();
        let unit = player
            .units
            .iter()
            .copied()
            .find(|id| sim.game.units.get(*id).unwrap().kind == UnitKind::Warrior)
            .unwrap();
        sim.game.units.get_mut(unit).unwrap().plot = sim.game.cities.get(city).unwrap().plot;
        sim.game.systems.environment.speed_percent = GameSpeed::Quick.percent();
        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut(UnitKind::Swordsman)
            .unwrap()
            .resource_cost
            .as_mut()
            .unwrap()
            .acquisition = acquisition;
        if levied {
            player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Hungary));
            player.leader = Some(LeaderKind::MatthiasCorvinus);
            let city_state = *sim
                .game
                .systems
                .diplomacy
                .city_states
                .keys()
                .next()
                .unwrap();
            player.envoys.insert(city_state, 3);
            sim.game
                .systems
                .diplomacy
                .levies
                .push(c6_sim::diplomacy::ArmyLevy {
                    city_state,
                    controller: actor,
                    units: vec![unit],
                    expires: sim.game.turn + 30,
                    paid: 10,
                    returned: false,
                    stock_turns_remaining: None,
                });
        }
        if let (Some(policy), Some(civic)) = (policy, civic) {
            sim.game
                .players
                .get_mut(actor)
                .unwrap()
                .civics
                .insert(civic);
            configuration_fixture::select(&mut sim, actor, &[policy]);
        }
        refresh_visibility(&sim.rules, &mut sim.game);
        if expected > 0 {
            set_funds(&mut sim, actor, 1_000_000, expected - 1);
            let before = sim.snapshot_json().unwrap();
            assert!(sim.player_view().unwrap().upgrade_option(unit).is_none());
            assert!(sim.execute(actor, Command::UpgradeUnit { unit }).is_err());
            assert_eq!(sim.snapshot_json().unwrap(), before);
        }
        set_funds(&mut sim, actor, 1_000_000, expected);
        let plan = sim.player_view().unwrap().upgrade_option(unit).unwrap_or_else(|| {
            panic!(
                "acquisition {acquisition}, levied {levied}, policy {policy:?}, expected {expected}: {:?}",
                sim.validate(actor, &Command::UpgradeUnit { unit }),
            )
        });
        assert_eq!(
            plan.quote.resource.map_or(0, |payment| payment.amount),
            expected
        );
        let replacement = upgrade_replacement::upgrade(&mut sim, actor, unit);
        assert_eq!(
            sim.game.units.get(replacement).unwrap().kind,
            UnitKind::Swordsman
        );
        assert_eq!(
            c6_sim::diplomacy::is_levied_unit(&sim.game, replacement),
            levied
        );
        assert_eq!(stock(&sim, actor), 0);
    }
}

#[test]
fn upgrade_card_definitions_require_bounded_fee_discount_percentages() {
    let (sim, _, _) = fixture();
    let mut rules = (*sim.rules).clone();
    let value = |percent| Value::UpgradeCostDiscount {
        channel: UpgradeCostChannel::Gold,
        percent,
    };
    let effect = |operation| {
        PolicyEffect::UpgradeCostModifier(UpgradeCostModifier {
            recipient: UpgradeCostRecipient::OwnedUnitUpgrade,
            operation,
        })
    };
    let stock = effect(Operation::AddPercent(value(50)));
    assert_eq!(
        rules.policies[PolicyKind::ProfessionalArmy]
            .effects
            .as_slice(),
        std::slice::from_ref(&stock),
    );
    assert_eq!(
        serde_json::from_value::<PolicyEffect>(serde_json::to_value(&stock).unwrap()).unwrap(),
        stock
    );

    for operation in [
        Operation::Add(value(50)),
        Operation::AddPercent(Value::Gold(50)),
        Operation::AddPercent(value(-1)),
        Operation::AddPercent(value(101)),
    ] {
        rules
            .policies
            .get_mut(PolicyKind::ProfessionalArmy)
            .unwrap()
            .effects[0] = effect(operation);
        assert_eq!(
            c6_sim::validation::validate_game(&rules, &sim.game),
            Err("invalid policy effect: professional_army".into()),
        );
    }
}

fn vacate_starting_warrior(sim: &mut Simulator, actor: PlayerId, city: CityId) {
    let home = sim.game.cities.get(city).unwrap();
    let reserve = home
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != home.plot
                && sim
                    .game
                    .board
                    .get(plot)
                    .is_some_and(c6_sim::query::is_passable_land)
        })
        .unwrap();
    for (_, unit) in sim.game.units.iter_mut() {
        if unit.owner == actor && unit.kind == UnitKind::Warrior && unit.plot == home.plot {
            unit.plot = reserve;
        }
    }
}

#[test]
fn purchasing_a_separate_copy_requires_its_own_stock_and_gold() {
    let (mut sim, actor, city) = fixture();
    vacate_starting_warrior(&mut sim, actor, city);
    let item = Production::Unit(UnitKind::Swordsman.into());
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

    set_funds(&mut sim, actor, 0, 40);
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, purchase.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    set_funds(&mut sim, actor, 100_000, 40);
    assert!(observed_construction(&sim, actor, &purchase));
    sim.execute(actor, purchase).unwrap();
    assert_eq!(stock(&sim, actor), 20);
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 64_000);
    let city = sim.game.cities.get(city).unwrap();
    assert_eq!(city.production.as_ref(), Some(&item));
    assert_eq!(
        sim.game.players.get(actor).unwrap().reserved_resources[ResourceKind::Iron],
        20
    );
}

fn ready_to_settle(sim: &mut Simulator, actor: PlayerId, city: CityId) {
    configuration_fixture::repair(sim, actor);
    let p = sim.game.players.get_mut(actor).unwrap();
    p.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    p.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    if sim.game.cities.get(city).unwrap().production.is_none() {
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: Production::Unit(UnitKind::Scout.into()),
            },
        )
        .unwrap();
    }
}

fn add_unit(
    sim: &mut Simulator,
    actor: PlayerId,
    kind: UnitKind,
    plot: c6_sim::ids::PlotId,
) -> c6_sim::ids::UnitId {
    let id = sim.game.units.insert(c6_sim::model::Unit {
        owner: actor,
        kind,
        plot,
        hp: 50,
        movement: c6_sim::MovementPoints::from_whole(sim.rules.units[kind].movement),
        attacks_remaining: 1,
        activity: c6_sim::model::UnitActivity::Idle,
        fortified: true,
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(id);
    id
}

fn add_district(
    sim: &mut Simulator,
    city: CityId,
    plot: c6_sim::ids::PlotId,
    kind: DistrictKind,
    building: BuildingKind,
) {
    let id = sim.game.districts.insert(c6_sim::model::District {
        city,
        plot,
        kind,
        buildings: [building.into()].into(),
        construction: production::ConstructionStatus::Complete,
        ..Default::default()
    });
    sim.game.cities.get_mut(city).unwrap().districts.push(id);
    sim.game.board.get_mut(plot).unwrap().district = Some(id);
}

#[test]
fn stock_gold_rounds_corps_upkeep_before_the_owner_adjustment() {
    use c6_sim::{environment::Age, model::Era};

    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    add_unit(&mut sim, actor, UnitKind::Builder, center);
    let warrior = sim.game.players.get(actor).unwrap().units[0];
    sim.game
        .systems
        .tactics
        .units
        .entry(warrior)
        .or_default()
        .formation = 2;
    let rules = Arc::make_mut(&mut sim.rules);
    rules.units.get_mut(UnitKind::Warrior).unwrap().maintenance = 300;
    rules
        .governments
        .get_mut(GovernmentKind::Chiefdom)
        .unwrap()
        .wildcard_slots = 1;
    let upkeep =
        |sim: &Simulator| unit_economy::total_gold_maintenance(&sim.rules, &sim.game, actor);
    assert_eq!(upkeep(&sim), 500);

    sim.game.world.era = Era::Industrial;
    sim.game
        .systems
        .environment
        .eras
        .entry(actor)
        .or_default()
        .age = Age::Dark;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert(PolicyKind::EliteForces);
    assert_eq!(upkeep(&sim), 700);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::StateWorkforce);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert(PolicyKind::Conscription);
    assert_eq!(upkeep(&sim), 600);
}

#[test]
fn strategic_income_connects_revealed_sites_and_can_exceed_capacity_until_end_turn() {
    use c6_sim::model::{Improvement, Terrain};
    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let sites: Vec<_> = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .filter(|plot| *plot != center)
        .take(3)
        .collect();
    let iron_tech = sim.rules.resources[ResourceKind::Iron]
        .reveal_technology
        .clone()
        .unwrap();
    let oil_tech = sim.rules.resources[ResourceKind::Oil]
        .reveal_technology
        .clone()
        .unwrap();
    let p = sim.game.players.get_mut(actor).unwrap();
    p.technologies.remove(&iron_tech);
    p.technologies.remove(&oil_tech);
    sim.game.board.get_mut(center).unwrap().resource = Some(ResourceKind::Iron);
    for (site, pillaged) in [(sites[0], false), (sites[1], true)] {
        let tile = sim.game.board.get_mut(site).unwrap();
        tile.terrain = Terrain::Coast;
        tile.resource = Some(ResourceKind::Oil);
        tile.improvement = Some(Improvement {
            kind: ImprovementKind::OffshoreOilRig,
            pillaged,
        });
    }
    let unowned = sim
        .game
        .board
        .ids()
        .find(|plot| {
            sim.game
                .board
                .get(*plot)
                .is_some_and(|tile| tile.owner.is_none())
        })
        .unwrap();
    let tile = sim.game.board.get_mut(unowned).unwrap();
    tile.terrain = Terrain::Coast;
    tile.resource = Some(ResourceKind::Oil);
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::OffshoreOilRig,
        pillaged: false,
    });
    let income = unit_economy::resource_income(&sim.rules, &sim.game, actor);
    assert!(!income.contains_key(&ResourceKind::Iron));
    assert!(!income.contains_key(&ResourceKind::Oil));

    let p = sim.game.players.get_mut(actor).unwrap();
    p.technologies.extend([iron_tech, oil_tech]);
    p.resources.insert(ResourceKind::Iron, 59);
    p.policies.insert(PolicyKind::EquestrianOrders);
    let civic = sim.rules.policies[PolicyKind::EquestrianOrders]
        .requirements
        .civic
        .clone()
        .unwrap();
    c6_sim::engine::grant_research(&sim.rules, &mut sim.game, actor, &civic.into(), true).unwrap();
    add_district(
        &mut sim,
        city,
        sites[2],
        DistrictKind::Encampment,
        BuildingKind::Barracks,
    );
    let income = unit_economy::resource_income(&sim.rules, &sim.game, actor);
    assert_eq!(income[&ResourceKind::Iron], 2);
    assert_eq!(income[&ResourceKind::Oil], 3);
    unit_economy::settle_resources(&sim.rules, &mut sim.game, actor);
    assert_eq!(stock(&sim, actor), 61);
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources[ResourceKind::Oil],
        3
    );
}

#[test]
fn fuel_is_paid_before_power_and_recovery_checks_closing_stock() {
    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let sites: Vec<_> = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .filter(|plot| *plot != center)
        .take(6)
        .collect();
    add_district(
        &mut sim,
        city,
        sites[0],
        DistrictKind::IndustrialZone,
        BuildingKind::OilPowerPlant,
    );
    add_district(
        &mut sim,
        city,
        sites[1],
        DistrictKind::Campus,
        BuildingKind::ResearchLab,
    );
    let first = add_unit(&mut sim, actor, UnitKind::Tank, sites[2]);
    let second = add_unit(&mut sim, actor, UnitKind::Tank, sites[3]);
    let third = add_unit(&mut sim, actor, UnitKind::Tank, sites[4]);
    let p = sim.game.players.get_mut(actor).unwrap();
    p.gold.set_cents(100_000);
    p.resources.insert(ResourceKind::Oil, 3);
    p.reserved_resources.insert(ResourceKind::Oil, 2);
    p.policies.insert(PolicyKind::Conscription);
    let civic = sim.rules.policies[PolicyKind::Conscription]
        .requirements
        .civic
        .clone()
        .unwrap();
    c6_sim::engine::grant_research(&sim.rules, &mut sim.game, actor, &civic.into(), true).unwrap();
    assert_eq!(
        unit_economy::total_gold_maintenance(&sim.rules, &sim.game, actor),
        1500
    );
    ready_to_settle(&mut sim, actor, city);
    next_activation(&mut sim, actor);

    let fact = &sim.game.systems.unit_economy.upkeep[&actor][&ResourceKind::Oil];
    assert_eq!((fact.demand, fact.paid), (3, 1));
    assert_eq!(fact.units, [first, second, third].into());
    let power = c6_sim::environment::effective_power(&sim.rules, &sim.game, city);
    assert!(power.demand > 0);
    assert_eq!(power.supplied, 0);
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources[ResourceKind::Oil],
        2
    );
    assert_eq!(sim.game.world.co2, 980);
    assert_eq!(
        c6_sim::environment::cumulative_carbon_footprint(&sim.game, actor),
        0
    );
    assert_eq!(sim.game.units.get(first).unwrap().hp, 65);
    for tank in [first, second, third] {
        assert_eq!(
            unit_economy::shortage_strength(&sim.rules, &sim.game, tank),
            -13
        );
    }

    let snapshot = sim.snapshot_json().unwrap();
    let wire: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let facts = &wire["game"]["systems"]["unit_economy"]["upkeep"][actor.0.to_string()];
    assert_eq!(facts["oil"]["demand"], 3);
    assert_eq!(facts["oil"]["paid"], 1);
    let unbound = serde_json::from_value(wire["game"].clone()).unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for game in [&unbound, &restored.game] {
        assert_eq!(
            unit_economy::shortage_strength(&sim.rules, game, first),
            -13
        );
        assert!(unit_economy::can_heal(&sim.rules, game, first));
        assert_eq!(
            game.players
                .get(actor)
                .unwrap()
                .available_resource(ResourceKind::Oil),
            0
        );
    }

    let fresh = add_unit(&mut sim, actor, UnitKind::Tank, sites[5]);
    assert_eq!(
        unit_economy::shortage_strength(&sim.rules, &sim.game, fresh),
        0
    );
    let p = sim.game.players.get_mut(actor).unwrap();
    p.reserved_resources.clear();
    p.resources.insert(ResourceKind::Oil, 4);
    p.technologies.insert(TechnologyId::AdvancedPowerCells);
    assert_eq!(
        unit_economy::shortage_strength(&sim.rules, &sim.game, first),
        -13
    );
    ready_to_settle(&mut sim, actor, city);
    next_activation(&mut sim, actor);
    assert_eq!(sim.game.world.co2, 980 + 4 * 490);
    assert_eq!(
        c6_sim::environment::cumulative_carbon_footprint(&sim.game, actor),
        1
    );
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources[ResourceKind::Oil],
        0
    );
    assert_eq!(
        unit_economy::shortage_strength(&sim.rules, &sim.game, first),
        0
    );
    assert_eq!(sim.game.units.get(first).unwrap().hp, 80);
    assert!(!unit_economy::can_heal(&sim.rules, &sim.game, first));
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(
        restored.game.systems.unit_economy.upkeep,
        sim.game.systems.unit_economy.upkeep
    );
}

#[test]
fn strategic_upkeep_reads_reservations_across_ruleset_edits() {
    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let tanks = [
        add_unit(&mut sim, actor, UnitKind::Tank, center),
        add_unit(&mut sim, actor, UnitKind::Tank, center),
    ];
    let mut foreign_rules = (*sim.rules).clone();
    foreign_rules.resources.remove(ResourceKind::Aluminum);
    let mut foreign_game = c6_sim::setup::new_game(
        &foreign_rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut reservations = std::mem::take(
        &mut foreign_game
            .players
            .get_mut(actor)
            .unwrap()
            .reserved_resources,
    );
    reservations.insert(ResourceKind::Oil, 3);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.resources.insert(ResourceKind::Oil, 4);
    player.reserved_resources = reservations;
    let mut unbound = serde_json::from_str(&serde_json::to_string(&sim.game).unwrap()).unwrap();

    for game in [&mut sim.game, &mut unbound] {
        unit_economy::settle_resources(&sim.rules, game, actor);
        let fact = &game.systems.unit_economy.upkeep[&actor][&ResourceKind::Oil];
        assert_eq!((fact.demand, fact.paid), (2, 1));
        assert_eq!(fact.units, tanks.into());
        let player = game.players.get(actor).unwrap();
        assert_eq!(player.resources[ResourceKind::Oil], 3);
        assert_eq!(player.reserved_resources[ResourceKind::Oil], 3);
        assert_eq!(
            unit_economy::shortage_strength(&sim.rules, game, tanks[0]),
            -10
        );
        assert!(unit_economy::can_heal(&sim.rules, game, tanks[0]));
    }
}

#[test]
fn shortage_quantizes_the_unpaid_fraction_before_scaling_combat_strength() {
    let (mut sim, actor, city) = fixture();
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(UnitKind::Tank)
        .unwrap()
        .resource_cost
        .as_mut()
        .unwrap()
        .upkeep = 20;
    let plot = sim.game.cities.get(city).unwrap().plot;
    let tank = add_unit(&mut sim, actor, UnitKind::Tank, plot);
    for (stock, penalty) in [(0, -20), (18, -1), (19, 0), (20, 0)] {
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .resources
            .insert(ResourceKind::Oil, stock);
        unit_economy::settle_resources(&sim.rules, &mut sim.game, actor);
        assert_eq!(
            unit_economy::shortage_strength(&sim.rules, &sim.game, tank),
            penalty,
            "stock {stock}"
        );
    }
}

#[test]
fn connected_oil_fuels_upkeep_without_allowing_recovery_at_zero_stock() {
    use c6_sim::model::{Improvement, Terrain};

    let (mut sim, actor, city) = fixture();
    // Refining predates this deposit, so the opening stock excludes a revelation credit.
    let reveal = sim.rules.resources[ResourceKind::Oil]
        .reveal_technology
        .clone()
        .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(reveal);
    let center = sim.game.cities.get(city).unwrap().plot;
    let sites: Vec<_> = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .filter(|&plot| plot != center)
        .take(4)
        .collect();
    for tile in &mut sim.game.board.plots {
        if tile.resource == Some(ResourceKind::Oil) {
            tile.resource = None;
        }
    }
    let tile = sim.game.board.get_mut(sites[0]).unwrap();
    tile.terrain = Terrain::Plains;
    tile.resource = Some(ResourceKind::Oil);
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::OilWell,
        pillaged: false,
    });
    let tanks: Vec<_> = sites
        .into_iter()
        .map(|site| add_unit(&mut sim, actor, UnitKind::Tank, site))
        .collect();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(100_000);
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)[&ResourceKind::Oil],
        3
    );

    for _ in 0..2 {
        ready_to_settle(&mut sim, actor, city);
        assert_eq!(
            sim.game
                .players
                .get(actor)
                .unwrap()
                .available_resource(ResourceKind::Oil),
            0
        );
        next_activation(&mut sim, actor);
        let fact = &sim.game.systems.unit_economy.upkeep[&actor][&ResourceKind::Oil];
        assert_eq!((fact.demand, fact.paid), (4, 3));
        assert_eq!(
            sim.game.players.get(actor).unwrap().resources[ResourceKind::Oil],
            0
        );
        for &id in &tanks {
            assert_eq!(
                unit_economy::shortage_strength(&sim.rules, &sim.game, id),
                -5
            );
            assert_eq!(sim.game.units.get(id).unwrap().hp, 50);
        }
    }
}

#[test]
fn hattusa_grants_once_in_owner_settlement_for_revealed_unconnected_deposits() {
    let (mut sim, actor, city) = fixture_with_city_states(1);
    let &state_id = sim
        .game
        .systems
        .diplomacy
        .city_states
        .keys()
        .next()
        .unwrap();
    sim.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&state_id)
        .unwrap()
        .identity = c6_sim::diplomacy::CityStateIdentity::Hattusa;
    let iron_tech = sim.rules.resources[ResourceKind::Iron]
        .reveal_technology
        .clone()
        .unwrap();
    let p = sim.game.players.get_mut(actor).unwrap();
    p.technologies.insert(iron_tech);
    p.envoys.insert(state_id, 3);
    let center = sim.game.cities.get(city).unwrap().plot;
    let site = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|plot| *plot != center)
        .unwrap();
    let tile = sim.game.board.get_mut(site).unwrap();
    tile.resource = Some(ResourceKind::Iron);
    tile.improvement = None;
    Arc::make_mut(&mut sim.rules)
        .resources
        .remove(ResourceKind::Cloves);
    sim.game
        .systems
        .culture
        .people_effects
        .resource_income
        .insert(
            actor,
            [
                (ResourceKind::Iron, 5),
                (ResourceKind::Cloves, 7),
                (ResourceKind::Uranium, -1),
            ]
            .into(),
        );
    let income = unit_economy::resource_income(&sim.rules, &sim.game, actor);
    assert_eq!(income[&ResourceKind::Iron], 7);
    assert!(!income.contains_key(&ResourceKind::Cloves));
    assert!(!income.contains_key(&ResourceKind::Uranium));

    let saved_grants = r#"{"cloves":7,"iron":5,"uranium":-1}"#;
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    assert_eq!(
        serde_json::to_string(&sim.game.systems.culture.people_effects.resource_income[&actor])
            .unwrap(),
        saved_grants,
    );
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor),
        income
    );
    ready_to_settle(&mut sim, actor, city);
    sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, state_id);
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .resources
            .contains_key(ResourceKind::Iron)
    );
    sim.execute(state_id, Command::EndTurn).unwrap();
    let free_cities = sim
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, actor);
    assert_eq!(stock(&sim, actor), 7);
}
