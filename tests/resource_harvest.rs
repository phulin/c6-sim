//! Resource harvest yields and the external-policy contract.
use c6_sim::action_space::resolves;
use c6_sim::city_economy::FoodBank;
use c6_sim::diplomacy::GovernorKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::PolicyKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::UnitKind;
use c6_sim::model::WonderKind;
use c6_sim::modifier::recipient::{
    CityModifier::ProductionOrderPercent, Modifier as RecipientModifier, OrderProductionRate,
    ProductionOrderModifier, ProductionOrderSelector,
};
use c6_sim::production_rules::UnitSelector;
use c6_sim::research::membership::TechnologyId;
use c6_sim::{
    MovementPoints, Simulator, city_economy,
    engine::{Command, Obligation},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Feature, Governor, Improvement, Production, Terrain, Unit},
    production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture(resource: ResourceKind) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    fixture_with_rules(resource, Ruleset::stock())
}

fn fixture_with_rules(
    resource: ResourceKind,
    rules: Ruleset,
) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    let rules = Arc::new(rules);
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    crate::founding::found_first_city(&mut sim, actor);
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .board
        .neighbors(center)
        .into_iter()
        .find(|p| {
            sim.game
                .board
                .get(*p)
                .is_some_and(|t| t.city.is_none() && t.district.is_none())
        })
        .unwrap();
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(plot);
    let river = sim.game.board.get(plot).unwrap().river;
    *sim.game.board.get_mut(plot).unwrap() = c6_sim::model::Plot {
        owner: Some(actor),
        terrain: Terrain::Grassland,
        river,
        resource: Some(resource),
        ..Default::default()
    };
    let builder = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Builder,
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 3,
        ..Default::default()
    });
    let p = sim.game.players.get_mut(actor).unwrap();
    p.units.push(builder);
    if let Some(harvest) = sim.rules.resources[resource].harvest.as_ref() {
        p.technologies.insert(harvest.technology.clone());
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, city, builder, plot)
}

fn command(builder: UnitId, city: CityId) -> Command {
    Command::HarvestResource {
        builder,
        city: Some(city),
    }
}

fn amount(sim: &Simulator, actor: PlayerId, resource: ResourceKind) -> i32 {
    let progress =
        city_economy::research_progress_percent(&sim.rules, sim.game.players.get(actor).unwrap());
    sim.rules.resources[resource]
        .harvest
        .as_ref()
        .unwrap()
        .base_yield
        * (100 + 9 * progress)
        / 10_000
        * 100
}

fn assert_rejected(sim: &mut Simulator, actor: PlayerId, command: Command) {
    let before = serde_json::to_string(&sim.game).unwrap();
    assert!(sim.validate(actor, &command).is_err());
    assert!(sim.execute(actor, command).is_err());
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);
}

#[test]
fn food_credits_bank_grows_once_keeps_overflow_and_preserves_feature_and_rng() {
    let (mut sim, actor, city, builder, plot) = fixture(ResourceKind::Rice);
    sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Marsh);
    let expected = amount(&sim, actor, ResourceKind::Rice);
    sim.game.cities.get_mut(city).unwrap().food = FoodBank::from_raw_q8(15 * 256 - 1);
    // Food grants bypass upkeep consumption and housing/amenity growth percentages.
    sim.game.cities.get_mut(city).unwrap().amenities_bonus = -10;
    assert_eq!(city_economy::growth_percent(&sim.rules, &sim.game, city), 0);
    let rng = serde_json::to_string(&sim.game.rng).unwrap();
    sim.execute(actor, command(builder, city)).unwrap();
    let c = sim.game.cities.get(city).unwrap();
    assert_eq!(c.population, 2);
    assert_eq!(
        c.food.raw_q8(),
        FoodBank::from_hundredths(expected).raw_q8() - 1
    );
    assert_eq!(
        sim.game.board.get(plot).unwrap().feature,
        Some(Feature::Marsh)
    );
    assert!(sim.game.board.get(plot).unwrap().resource.is_none());
    assert_eq!(sim.game.units.get(builder).unwrap().charges, 2);
    assert!(sim.game.units.get(builder).unwrap().movement.is_empty());
    assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
}

#[test]
fn rice_harvest_caps_only_above_the_next_growth_threshold() {
    let (mut sim, actor, city, builder, _) = fixture(ResourceKind::Rice);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .governors
        .push(Governor {
            city: Some(city),
            established_turn: sim.game.turn,
            ..Governor::new(GovernorKind::Magnus)
        });
    sim.game.cities.get_mut(city).unwrap().governor = Some(GovernorKind::Magnus);
    let harvest = amount(&sim, actor, ResourceKind::Rice) * 150 / 10_000 * 100;
    let stored = 1500 + 2400 - harvest;
    assert!((0..1500).contains(&stored));
    let base = sim.game;
    for (extra_q8, expected_food) in [(0, 24), (1, 23)] {
        let mut sim = Simulator::new(sim.rules.clone(), base.clone()).unwrap();
        sim.game.cities.get_mut(city).unwrap().food =
            FoodBank::from_raw_q8(FoodBank::from_hundredths(stored).raw_q8() + extra_q8);

        sim.execute(actor, command(builder, city)).unwrap();

        let c = sim.game.cities.get(city).unwrap();
        assert_eq!((c.population, c.food.raw_q8()), (2, expected_food * 256));
    }
}

#[test]
fn gold_goes_to_owner_and_magnus_requires_establishment_at_beneficiary() {
    let (base, actor, city, builder, _) = fixture(ResourceKind::Copper);
    let grant = amount(&base, actor, ResourceKind::Copper);
    for (established, multiplier) in [(false, 100), (true, 150)] {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        let turn = sim.game.turn;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .governors
            .push(Governor {
                city: Some(city),
                established_turn: turn + u32::from(!established),
                ..Governor::new(GovernorKind::Magnus)
            });
        let gold = sim.game.players.get(actor).unwrap().gold.cents();
        sim.execute(actor, command(builder, city)).unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents(),
            gold + grant * multiplier / 10_000 * 100
        );
        assert_eq!(
            sim.game.cities.get(city).unwrap().food,
            base.game.cities.get(city).unwrap().food
        );
    }
}

#[test]
fn sea_resources_use_celestial_navigation_and_yield_types() {
    for resource in [ResourceKind::Fish, ResourceKind::Crabs] {
        let (mut sim, actor, city, builder, plot) = fixture(resource);
        sim.game.cities.get_mut(city).unwrap().population = 5;
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        sim.game.units.get_mut(builder).unwrap().embarked = true;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .remove(&TechnologyId::CelestialNavigation);
        assert_rejected(&mut sim, actor, command(builder, city));
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert(TechnologyId::CelestialNavigation);
        let grant = amount(&sim, actor, resource);
        let food = sim.game.cities.get(city).unwrap().food;
        let gold = sim.game.players.get(actor).unwrap().gold.cents();
        sim.execute(actor, command(builder, city)).unwrap();
        if resource == ResourceKind::Crabs {
            assert_eq!(
                sim.game.players.get(actor).unwrap().gold.cents(),
                gold + grant
            );
        } else {
            assert_eq!(
                sim.game.cities.get(city).unwrap().food.raw_q8(),
                food.raw_q8() + FoodBank::from_hundredths(grant).raw_q8()
            );
        }
    }
}

#[test]
fn production_finishes_immediately_with_item_bonus_and_only_raw_overflow() {
    for remaining in [1001, 3000, 9000] {
        let (mut sim, actor, city, builder, plot) = fixture(ResourceKind::Stone);
        sim.game.units.get_mut(builder).unwrap().charges = 1;
        // A large neutral item and an installed custom +100% production policy.
        let mut rules = (*sim.rules).clone();
        rules.units.get_mut(UnitKind::Scout).unwrap().cost = 10000;
        rules.policies.insert(
            PolicyKind::UrbanPlanning,
            c6_sim::rules::PolicyDef {
                modifiers: vec![RecipientModifier::City(ProductionOrderPercent(
                    ProductionOrderModifier {
                        conditions: Vec::new(),
                        selector: ProductionOrderSelector::Units(UnitSelector::Key(
                            UnitKind::Scout,
                        )),
                        rate: OrderProductionRate(100),
                    },
                ))],
                ..Default::default()
            },
        );
        sim.rules = Arc::new(rules);
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .policies
            .insert(PolicyKind::UrbanPlanning);
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: Production::Unit(UnitKind::Scout.into()),
            },
        )
        .unwrap();
        production::add(&sim.rules, &mut sim.game, city, 10000 - remaining).unwrap();
        let base = amount(&sim, actor, ResourceKind::Stone);
        let modified = query::production_yield(&sim.rules, &sim.game, city, base);
        assert_eq!(modified, base * 2);
        sim.execute(actor, command(builder, city)).unwrap();
        assert!(sim.game.units.get(builder).is_none());
        assert!(
            !sim.game
                .players
                .get(actor)
                .unwrap()
                .units
                .contains(&builder)
        );
        assert!(sim.game.board.get(plot).unwrap().resource.is_none());
        let c = sim.game.cities.get(city).unwrap();
        if modified >= remaining {
            assert!(c.production.is_none());
            assert_eq!(c.production_bank.overflow, (base - remaining).max(0));
            assert!(
                sim.player_view()
                    .unwrap()
                    .obligations()
                    .contains(&Obligation::Production(city))
            );
            assert!(
                sim.game
                    .units
                    .iter()
                    .any(|(_, u)| u.owner == actor && u.kind == UnitKind::Scout)
            );
        } else {
            assert_eq!(
                production::progress(&sim.game, city),
                10000 - remaining + modified
            );
        }
    }
}

#[test]
fn production_without_order_credits_overflow_and_last_charge_cleans_lifecycle_state() {
    let (mut sim, actor, city, builder, _) = fixture(ResourceKind::Deer);
    sim.game.units.get_mut(builder).unwrap().charges = 1;
    let grant = amount(&sim, actor, ResourceKind::Deer);
    sim.game.systems.tactics.units.entry(builder).or_default();
    sim.execute(actor, command(builder, city)).unwrap();
    assert_eq!(
        sim.game.cities.get(city).unwrap().production_bank.overflow,
        grant
    );
    assert!(sim.game.units.get(builder).is_none());
    assert!(!sim.game.systems.tactics.units.contains_key(&builder));
}

#[test]
fn rejected_commands_are_atomic_for_prerequisites_ownership_charges_and_restrictions() {
    let (base, actor, city, builder, plot) = fixture(ResourceKind::Rice);
    for case in 0..14 {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        match case {
            0 => {
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .technologies
                    .remove(&TechnologyId::Pottery);
            }
            1 => {
                sim.game.units.get_mut(builder).unwrap().charges = 0;
            }
            2 => {
                sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::ZERO;
            }
            3 => {
                sim.game.units.get_mut(builder).unwrap().kind = UnitKind::Warrior;
            }
            4 => {
                sim.game.units.get_mut(builder).unwrap().owner = PlayerId(1);
            }
            5 => {
                sim.game.board.get_mut(plot).unwrap().owner = None;
            }
            6 => {
                sim.game.players.get_mut(actor).unwrap().cities.clear();
            }
            7 => {
                sim.game.board.get_mut(plot).unwrap().district = Some(c6_sim::ids::DistrictId(99));
            }
            8 => {
                sim.game.board.get_mut(plot).unwrap().wonder = Some(WonderKind::Pyramids);
            }
            9 => {
                sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                    kind: ImprovementKind::Farm,
                    pillaged: true,
                });
            }
            10 => {
                sim.game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Iron);
            }
            11 => {
                sim.game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Silver);
            }
            12 => {
                sim.game.systems.air.fallout.insert(plot, sim.game.turn + 2);
            }
            13 => {
                let p = sim.game.players.get_mut(actor).unwrap();
                p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Maori));
                p.leader = Some(LeaderKind::Kupe);
            }
            _ => unreachable!(),
        }
        assert_rejected(&mut sim, actor, command(builder, city));
    }
    let mut sim = base;
    assert_rejected(&mut sim, actor, command(builder, CityId(999)));
}

#[test]
fn stock_resource_harvest_without_a_city_removes_the_resource_without_gold() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let builder = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .unwrap()
        .settler;
    let unit = sim.game.units.get_mut(builder).unwrap();
    unit.kind = UnitKind::Builder;
    unit.charges = 1;
    let plot = unit.plot;
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.owner = Some(actor);
    tile.resource = Some(ResourceKind::Copper);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Mining);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let gold = sim.game.players.get(actor).unwrap().gold.cents();
    let cmd = Command::HarvestResource {
        builder,
        city: None,
    };
    assert!(
        sim.player_view()
            .unwrap()
            .worker_options(builder)
            .contains(&cmd)
    );
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&cmd)
    );
    sim.execute(actor, cmd).unwrap();
    assert!(sim.game.board.get(plot).unwrap().resource.is_none());
    assert!(!sim.game.units.contains(builder));
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), gold);
}

#[test]
fn progression_uses_the_more_advanced_installed_research_tree() {
    let (base, actor, city, builder, _) = fixture(ResourceKind::Copper);
    for completed in [0, 17, base.rules.civics.len()] {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        let p = sim.game.players.get_mut(actor).unwrap();
        p.civics = sim
            .rules
            .civics
            .keys()
            .take(completed)
            .filter_map(|key| key.civic())
            .collect();
        let progress = (p.technologies.len() * 100 / sim.rules.technologies.len())
            .max(completed * 100 / sim.rules.civics.len());
        let expected = 40 * (100 + 9 * progress as i32) / 100 * 100;
        let gold = p.gold.cents();
        let choices = sim.player_view().unwrap().action_space().unwrap();
        if let Some(policies) = choices.families.iter().find_map(|family| {
            if let c6_sim::action_space::ActionFamily::PolicyLoadout(options) = &family.choices {
                options.first_change()
            } else {
                None
            }
        }) {
            sim.execute(actor, Command::SetPolicies { policies })
                .unwrap();
        }
        sim.execute(actor, command(builder, city)).unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents(),
            gold + expected
        );
    }
}

#[test]
fn quick_and_epic_speed_floor_before_magnus() {
    let (base, actor, city, builder, _) = fixture(ResourceKind::Copper);
    // The 43 Gold Standard yield becomes 28 on Quick and 64 on Epic.
    for (speed, expected) in [(67, 4_200), (150, 9_600)] {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        sim.game.systems.environment.speed_percent = speed;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .governors
            .push(Governor {
                city: Some(city),
                established_turn: 0,
                ..Governor::new(GovernorKind::Magnus)
            });
        let gold = sim.game.players.get(actor).unwrap().gold.cents();
        sim.execute(actor, command(builder, city)).unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents(),
            gold + expected
        );
    }
}

fn remove_improvement(builder: UnitId) -> Command {
    Command::RemoveImprovement { builder }
}

fn next_activation(sim: &mut Simulator, actor: PlayerId) {
    let started = sim.game.turn;
    for _ in 0..40 {
        let current = sim.game.active_player;
        let view = sim.player_view().unwrap();
        let next = if sim.validate(current, &Command::EndTurn).is_ok() {
            Command::EndTurn
        } else {
            view.action_space()
                .unwrap()
                .representative_commands()
                .into_iter()
                .find(|command| {
                    view.obligations()
                        .iter()
                        .any(|need| resolves(need, command))
                })
                .unwrap()
        };
        sim.execute(current, next).unwrap();
        if sim.game.turn > started && sim.game.active_player == actor {
            return;
        }
    }
    panic!("did not reach the next activation");
}

#[test]
fn improved_resource_requires_two_explicit_actions_across_activations() {
    let (mut sim, actor, city, builder, plot) = fixture(ResourceKind::Copper);
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
        pillaged: false,
    });
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let harvest = command(builder, city);
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&harvest)
    );
    assert_rejected(&mut sim, actor, harvest.clone());
    let charges = sim.game.units.get(builder).unwrap().charges;
    sim.execute(actor, remove_improvement(builder)).unwrap();
    assert_eq!(sim.game.units.get(builder).unwrap().charges, charges);
    assert_rejected(&mut sim, actor, harvest.clone());
    next_activation(&mut sim, actor);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&harvest)
    );
    let grant = amount(&sim, actor, ResourceKind::Copper);
    let gold = sim.game.players.get(actor).unwrap().gold.cents();
    sim.execute(actor, harvest).unwrap();
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents(),
        gold + grant
    );
    assert_eq!(sim.game.units.get(builder).unwrap().charges, charges - 1);
    assert!(sim.game.board.get(plot).unwrap().resource.is_none());
}

#[path = "support/government.rs"]
mod government_fixture;
#[test]
fn stock_gold_harvest_bypasses_anarchy_income_suppression() {
    {
        let (mut sim, actor, city, builder, plot) = fixture(ResourceKind::Copper);
        government_fixture::enter(&sim.rules, &mut sim.game, actor);
        let gold = sim.game.players.get(actor).unwrap().gold.cents();
        let rng = sim.game.rng.clone();
        let charges = sim.game.units.get(builder).unwrap().charges;
        let expected = { amount(&sim, actor, ResourceKind::Copper) };
        sim.execute(actor, command(builder, city)).unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents(),
            gold + expected
        );
        assert!(sim.game.board.get(plot).unwrap().resource.is_none());
        assert_eq!(sim.game.units.get(builder).unwrap().charges, charges - 1);
        assert_eq!(sim.game.rng, rng);
    }
}
