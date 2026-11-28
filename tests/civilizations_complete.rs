//! Public-description synthetic mechanics; this is not native Civ VI parity.
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Simulator,
    civilization::{self, complete as civ},
    engine::{GameEvent, ProductionSource},
    hex::Board,
    ids::*,
    model::*,
    rules::*,
    setup::{self, GameConfig},
};
fn fixture(civilization: &str, leader: &str) -> (Ruleset, Game, PlayerId, CityId) {
    let rules = Ruleset::stock();
    let actor = PlayerId(0);
    let mut game = setup::new_game_with_roster(
        &rules,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
        &[civilization::CivilizationSelection {
            civilization: civilization.into(),
            leader: leader.into(),
        }],
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    game.board = Board::new(12, 12, false, Plot::default());
    let units: Vec<_> = game.units.ids().collect();
    for id in units {
        game.units.remove(id);
    }
    game.players.get_mut(actor).unwrap().units.clear();
    let plot = PlotId(65);
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        population: 4,
        hp: 200,
        loyalty: 100,
        ..Default::default()
    });
    let center = game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::CityCenter,
        ..Default::default()
    });
    let territory = game
        .board
        .neighbors(plot)
        .into_iter()
        .chain([plot])
        .collect();
    game.cities.get_mut(city).unwrap().territory = territory;
    game.cities.get_mut(city).unwrap().districts.push(center);
    for id in game.cities.get(city).unwrap().territory.clone() {
        game.board.get_mut(id).unwrap().owner = Some(actor);
    }
    let p = game.players.get_mut(actor).unwrap();
    p.cities.push(city);
    p.capital = Some(city);
    let t = game.board.get_mut(plot).unwrap();
    t.city = Some(city);
    t.district = Some(center);
    (rules, game, actor, city)
}
fn add_district(game: &mut Game, city: CityId, kind: DistrictKind) -> DistrictId {
    let plot = game.board.neighbors(game.cities.get(city).unwrap().plot)[0];
    let id = game.districts.insert(District {
        city,
        plot,
        kind: kind,
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    game.board.get_mut(plot).unwrap().district = Some(id);
    id
}
#[test]
fn babylon_off_selection_eureka_discovers_and_first_district_reward_is_once_per_family() {
    let (r, mut g, a, c) = fixture("babylon", "hammurabi");
    civ::grant_boost(&r, &mut g, a, "writing", false);
    assert!(g.players.get(a).unwrap().technologies.contains("writing"));
    assert_eq!(g.flow.pending_events.len(), 1);
    let state = g.rng.clone();
    civ::grant_boost(&r, &mut g, a, "writing", false);
    assert_eq!(g.rng, state);
    assert_eq!(g.flow.pending_events.len(), 1);
    let d = add_district(&mut g, c, DistrictKind::Campus);
    let event = GameEvent::ProductionCompleted {
        actor: a,
        city: c,
        item: Production::District {
            kind: DistrictKind::Campus,
            plot: g.districts.get(d).unwrap().plot,
            layout: Default::default(),
        },
        source: ProductionSource::Production,
        plaza_legacy_resolved: false,
    };
    civ::on_event(&r, &mut g, event.clone());
    assert!(
        g.districts
            .get(d)
            .unwrap()
            .buildings
            .is_installed("library")
    );
    g.districts.get_mut(d).unwrap().buildings = Default::default();
    civ::on_event(&r, &mut g, event);
    assert!(g.districts.get(d).unwrap().buildings.is_empty());
}
#[test]
fn scythian_training_double_excludes_purchases_and_ramses_uses_actual_build_cost() {
    let (r, mut g, a, c) = fixture("scythia", "tomyris");
    let item = Production::Unit("horseman".into());
    civ::on_event(
        &r,
        &mut g,
        GameEvent::ProductionCompleted {
            actor: a,
            city: c,
            item: item.clone(),
            source: ProductionSource::Purchase,
            plaza_legacy_resolved: false,
        },
    );
    assert!(g.players.get(a).unwrap().units.is_empty());
    civ::on_event(
        &r,
        &mut g,
        GameEvent::ProductionCompleted {
            actor: a,
            city: c,
            item,
            source: ProductionSource::Production,
            plaza_legacy_resolved: false,
        },
    );
    assert_eq!(g.players.get(a).unwrap().units.len(), 1);
    g.players.get_mut(a).unwrap().civilization = "egypt".into();
    g.players.get_mut(a).unwrap().leader = "ramses_ii".into();
    let old = g
        .players
        .get(a)
        .unwrap()
        .civic_research
        .invested("code_of_laws");
    civ::on_event(
        &r,
        &mut g,
        GameEvent::ProductionCompleted {
            actor: a,
            city: c,
            item: Production::Building("monument".into()),
            source: ProductionSource::Production,
            plaza_legacy_resolved: false,
        },
    );
    assert_eq!(
        g.players
            .get(a)
            .unwrap()
            .civic_research
            .invested("code_of_laws")
            - old,
        r.buildings["monument"].cost * 15 / 100
    );
}
#[test]
fn aztec_district_rush_spends_one_builder_charge_and_twenty_percent_of_original_cost() {
    let (r, mut g, a, c) = fixture("aztec", "montezuma");
    let plot = g.cities.get(c).unwrap().plot;
    let unit = civ::spawn(&r, &mut g, a, "builder", plot).unwrap();
    g.players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert("writing".into());
    let target = g
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| c6_sim::query::can_place_district(&r, &g, c, *p, DistrictKind::Campus).is_ok())
        .unwrap();
    let item = Production::District {
        kind: DistrictKind::Campus,
        plot: target,
        layout: Default::default(),
    };
    let cost = c6_sim::query::production_cost_in_city(&r, &g, c, &item).unwrap();
    c6_sim::production::select(&r, &mut g, c, item).unwrap();
    let cmd = civ::Command::RushDistrict { unit, city: c };
    civ::validate(&r, &g, a, &cmd).unwrap();
    civ::apply(&r, &mut g, a, cmd);
    assert_eq!(c6_sim::production::progress(&g, c), cost / 5);
    assert_eq!(
        g.units.get(unit).unwrap().charges,
        r.units["builder"].charges - 1
    );
    assert_eq!(
        g.units.get(unit).unwrap().movement,
        c6_sim::MovementPoints::from_whole(0)
    );
}
#[test]
fn unifier_conversion_transfers_adjacent_units_in_order_and_consumes_melee_unit() {
    use c6_sim::{Command, action_space::Availability, engine::Error, systems::SystemCommand};

    let (mut r, mut g, a, c) = fixture("china", "qin_unifier");
    let plot = g.cities.get(c).unwrap().plot;
    let barbarian = g.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        ..Default::default()
    });
    let unit = civ::spawn(&r, &mut g, a, "warrior", plot).unwrap();
    let distant = civ::spawn(&r, &mut g, barbarian, "warrior", PlotId(0)).unwrap();
    configuration_fixture::repair_state(&mut r, &mut g, a);
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let cmd = civ::Command::ConvertBarbarians { unit };
    let order = Command::System(SystemCommand::Civilization(cmd.clone()));
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.player_view()
            .unwrap()
            .civilization_unit_options(unit)
            .is_empty()
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let Err(Error::Invalid(error)) = sim.execute(a, order.clone()) else {
        panic!("conversion requires an adjacent Barbarian unit");
    };
    assert_eq!(error, "no adjacent Barbarian units");
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert_eq!(
        civ::apply(&sim.rules, &mut sim.game, a, cmd.clone()),
        [error]
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);

    let neighbors = sim.game.board.neighbors(plot);
    let targets = [neighbors[1], neighbors[0]]
        .map(|site| civ::spawn(&sim.rules, &mut sim.game, barbarian, "warrior", site).unwrap());
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let before = sim.snapshot_json().unwrap();
    let view = sim.player_view().unwrap();
    assert!(
        targets
            .iter()
            .all(|id| view.is_visible(sim.game.units.get(*id).unwrap().plot))
    );
    let choices = view.civilization_unit_options(unit);
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].availability, Availability::Known);
    assert!(choices[0].choices.contains(&order));
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.validate(a, &order).unwrap();
    let rng = sim.game.rng.clone();
    let mut direct = sim.game.clone();
    let direct_events = civ::apply(&sim.rules, &mut direct, a, cmd);
    let report = sim.execute(a, order).unwrap();
    assert_eq!(direct_events, ["civilization decision applied"]);
    assert!(report.events.starts_with(&direct_events));
    for g in [&sim.game, &direct] {
        assert_eq!(g.rng, rng);
        assert!(g.units.get(unit).is_none());
        assert_eq!(g.players.get(a).unwrap().units, targets);
        assert_eq!(g.players.get(barbarian).unwrap().units, [distant]);
        assert_eq!(g.units.get(distant).unwrap().owner, barbarian);
        for target in targets {
            assert_eq!(g.units.get(target).unwrap().owner, a);
        }
    }
}
#[test]
fn menelik_conversion_is_post_yield_and_does_not_recurse_or_consume_rng() {
    let (r, mut g, a, c) = fixture("ethiopia", "menelik_ii");
    g.board
        .get_mut(g.cities.get(c).unwrap().plot)
        .unwrap()
        .hills = true;
    let rng = g.rng.clone();
    let base = c6_sim::yields::Yields {
        faith: 1234,
        ..Default::default()
    };
    let result = civ::final_city_yields(&r, &g, c, base);
    assert_eq!(result.science, 185);
    assert_eq!(result.culture, 185);
    assert_eq!(g.rng, rng);
    g.players.get_mut(a).unwrap().leader = "kupe".into();
    assert_eq!(civ::final_city_yields(&r, &g, c, base), base);
}
#[test]
fn canada_war_rules_and_explicit_early_casus_do_not_leak_to_other_leaders() {
    let (_, mut g, a, _) = fixture("canada", "wilfrid_laurier");
    let b = g.players.insert(Player {
        civilization: "rome".into(),
        leader: "trajan".into(),
        alive: true,
        ..Default::default()
    });
    assert!(civ::war_allowed(&g, a, b, c6_sim::diplomacy::CasusBelli::Surprise).is_err());
    assert!(civ::war_allowed(&g, b, a, c6_sim::diplomacy::CasusBelli::Surprise).is_err());
    assert!(civ::war_allowed(&g, a, b, c6_sim::diplomacy::CasusBelli::Formal).is_ok());
    g.players.get_mut(a).unwrap().leader = "robert_the_bruce".into();
    assert_eq!(
        civ::early_casus(&g, a, c6_sim::diplomacy::CasusBelli::Liberation),
        Some("defensive_tactics")
    );
    assert_eq!(
        civ::early_casus(&g, a, c6_sim::diplomacy::CasusBelli::TerritorialExpansion),
        None
    );
}

#[test]
fn all_ten_comandante_retirements_apply_their_public_effect_and_remove_the_general() {
    for identity in civ::Comandante::ALL {
        let (r, mut g, a, c) = fixture("gran_colombia", "simon_bolivar");
        let plot = g.cities.get(c).unwrap().plot;
        let general = civ::spawn(&r, &mut g, a, "comandante_general", plot).unwrap();
        g.systems.civilization.generals.insert(
            general,
            civ::General {
                identity,
                era: Era::Classical,
            },
        );
        let target = civ::spawn(&r, &mut g, a, "warrior", plot).unwrap();
        let horse = civ::spawn(&r, &mut g, a, "horseman", plot).unwrap();
        let llanero = civ::spawn(&r, &mut g, a, "llanero", plot).unwrap();
        g.units.get_mut(llanero).unwrap().hp = 1;
        let enemy = g.players.insert(Player {
            kind: PlayerKind::Barbarian,
            alive: true,
            ..Default::default()
        });
        let enemy_unit = civ::spawn(&r, &mut g, enemy, "warrior", plot).unwrap();
        g.units.get_mut(target).unwrap().movement = c6_sim::MovementPoints::from_whole(0);
        g.units.get_mut(target).unwrap().attacks_remaining = 0;
        let chosen = identity.needs_target().then_some(target);
        let command = civ::Command::RetireGeneral {
            unit: general,
            target: chosen,
        };
        civ::validate(&r, &g, a, &command).unwrap();
        let before_gold = g.players.get(a).unwrap().gold.cents();
        civ::apply(&r, &mut g, a, command);
        assert!(g.units.get(general).is_none(), "{identity:?}");
        assert!(!g.systems.civilization.generals.contains_key(&general));
        assert_eq!(g.units.get(llanero).unwrap().hp, 100);
        use civ::Comandante::*;
        match identity {
            AntonioPaez => assert_eq!(g.systems.civilization.units[&horse].permanent_strength, 4),
            SantiagoMarino => {
                assert_eq!(g.systems.civilization.units[&target].permanent_strength, 4)
            }
            MarianoMontilla => {
                assert_eq!(g.systems.civilization.units[&target].district_strength, 4)
            }
            AntonioJoseDeSucre => assert!(
                g.systems
                    .civilization
                    .units
                    .iter()
                    .any(|(id, s)| *id != target
                        && s.resource_exempt
                        && c6_sim::tactics::free_promotion_count(&g, *id) > 0)
            ),
            GregorMacGregor => {
                assert_eq!(c6_sim::tactics::free_promotion_count(&g, target), 1);
                assert_eq!(
                    g.players.get(a).unwrap().gold.cents() - before_gold,
                    r.units["warrior"].gold_cost / 2
                );
            }
            AntonioNarino => {
                assert_eq!(civ::trade_capacity_bonus(&r, &g, a), 1);
                assert!(
                    g.units
                        .iter()
                        .any(|(_, u)| u.owner == a && u.kind == "trader")
                );
            }
            FranciscoPaulaSantander => assert_eq!(g.players.get(a).unwrap().governor_titles, 1),
            ManuelPiar => assert_eq!(g.systems.civilization.units[&target].permanent_strength, 7),
            JoseFelixRibas => assert_eq!(g.units.get(enemy_unit).unwrap().hp, 70),
            RafaelUrdaneta => {
                assert!(!g.units.get(target).unwrap().movement.is_empty());
                assert_eq!(g.units.get(target).unwrap().attacks_remaining, 1);
            }
        }
    }
}
#[test]
fn comandante_pool_is_unique_serialized_and_exhaustion_does_not_draw_rng() {
    let (r, mut g, a, _) = fixture("gran_colombia", "simon_bolivar");
    for _ in 0..10 {
        civ::grant_general(&r, &mut g, a, Era::Classical);
    }
    assert_eq!(g.systems.civilization.generals_earned.len(), 10);
    assert_eq!(g.systems.civilization.generals.len(), 10);
    let mut loaded: Game = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
    let rng = g.rng.clone();
    civ::grant_general(&r, &mut g, a, Era::Medieval);
    civ::grant_general(&r, &mut loaded, a, Era::Medieval);
    assert_eq!(g.rng, rng);
    assert_eq!(
        serde_json::to_value(g.systems.civilization).unwrap(),
        serde_json::to_value(loaded.systems.civilization).unwrap()
    );
}

#[test]
fn civilization_choices_use_only_observed_owner_and_terrain_facts() {
    use c6_sim::action_space::{ActionFamily, Availability};
    let (mut r, mut g, a, c) = fixture("aztec", "montezuma");
    let center = g.cities.get(c).unwrap().plot;
    let plot = g.board.neighbors(center)[0];
    let builder = civ::spawn(&r, &mut g, a, "builder", plot).unwrap();
    g.players
        .get_mut(a)
        .unwrap()
        .civics
        .insert("conservation".into());
    g.players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert("writing".into());
    let site = g
        .board
        .neighbors(center)
        .into_iter()
        .find(|p| {
            *p != plot
                && c6_sim::query::can_place_district(&r, &g, c, *p, DistrictKind::Campus).is_ok()
        })
        .unwrap();
    c6_sim::production::select(
        &r,
        &mut g,
        c,
        Production::District {
            kind: DistrictKind::Campus,
            plot: site,
            layout: Default::default(),
        },
    )
    .unwrap();
    configuration_fixture::repair_state(&mut r, &mut g, a);
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let rng = sim.game.rng.clone();
    let view = sim.player_view().unwrap();
    let choices = view.civilization_unit_options(builder);
    assert_eq!(sim.game.rng, rng);
    let commands: Vec<_> = choices
        .iter()
        .flat_map(|family| {
            assert!(matches!(family.availability, Availability::Known));
            let ActionFamily::Civilization(commands) = &family.choices else {
                panic!()
            };
            commands.iter()
        })
        .collect();
    assert!(commands.contains(&&civ::Command::RushDistrict {
        unit: builder,
        city: c
    }));
    assert!(commands.contains(&&civ::Command::PlantWoods { unit: builder }));
    for command in commands {
        civ::validate(&sim.rules, &sim.game, a, command).unwrap();
    }
    let hidden = PlotId(0);
    assert!(!view.is_visible(hidden));
    sim.game.board.get_mut(hidden).unwrap().terrain = Terrain::Ocean;
    let barbarian = sim.game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        ..Default::default()
    });
    civ::spawn(&sim.rules, &mut sim.game, barbarian, "warrior", hidden);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let changed = sim.player_view().unwrap();
    assert!(!changed.is_visible(hidden));
    assert_eq!(
        serde_json::to_value(choices).unwrap(),
        serde_json::to_value(changed.civilization_unit_options(builder)).unwrap()
    );
}

#[test]
fn qhapaq_nan_remembered_mountain_keeps_placement_conditional() {
    use c6_sim::action_space::{ActionFamily, Availability};

    let (mut rules, mut game, actor, _) = fixture("inca", "pachacuti");
    let from = PlotId(0);
    let mountain = game.board.neighbors(from)[0];
    let builder = civ::spawn(&rules, &mut game, actor, "builder", from).unwrap();
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("foreign_trade".into());
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    let tile = game.board.get_mut(mountain).unwrap();
    tile.terrain = Terrain::Mountain;
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    assert!(game.players.get(actor).unwrap().visible.contains(&mountain));
    rules.units.get_mut("builder").unwrap().sight = 0;
    game.board.get_mut(mountain).unwrap().improvement = None;
    c6_sim::visibility::refresh_visibility(&rules, &mut game);

    let sim = Simulator {
        rules: rules.into(),
        game,
    };
    let view = sim.player_view().unwrap();
    assert!(!view.is_visible(mountain));
    let remembered = view.known_plot(mountain).unwrap();
    assert_eq!(remembered.terrain, Terrain::Mountain);
    assert_eq!(remembered.improvement.as_ref().unwrap().kind, "mine");
    assert!(
        view.civilization_unit_options(builder)
            .iter()
            .any(|family| {
                matches!(family.availability, Availability::Conditional { .. })
                    && matches!(&family.choices, ActionFamily::Civilization(commands)
                    if commands.contains(&civ::Command::CreateInfrastructure {
                        unit: builder, kind: "qhapaq_nan".into(), plot: mountain,
                    }))
            })
    );
}

#[test]
fn comandante_retirement_offers_only_eligible_targets() {
    use c6_sim::action_space::ActionFamily;
    let (r, mut g, a, c) = fixture("gran_colombia", "simon_bolivar");
    let plot = g.cities.get(c).unwrap().plot;
    let commander = civ::spawn(&r, &mut g, a, "comandante_general", plot).unwrap();
    g.systems.civilization.generals.insert(
        commander,
        civ::General {
            identity: civ::Comandante::ManuelPiar,
            era: Era::Classical,
        },
    );
    let warrior = civ::spawn(&r, &mut g, a, "warrior", plot).unwrap();
    let builder = civ::spawn(&r, &mut g, a, "builder", plot).unwrap();
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let view = sim.player_view().unwrap();
    assert!(view.owned_unit(commander).is_some());
    let choices = view.civilization_unit_options(commander);
    let commands: Vec<_> = choices
        .iter()
        .flat_map(|family| {
            let ActionFamily::Civilization(commands) = &family.choices else {
                panic!()
            };
            commands.iter()
        })
        .collect();
    assert!(commands.contains(&&civ::Command::RetireGeneral {
        unit: commander,
        target: Some(warrior),
    }));
    assert!(!commands.contains(&&civ::Command::RetireGeneral {
        unit: commander,
        target: Some(builder),
    }));
    assert!(!commands.contains(&&civ::Command::RetireGeneral {
        unit: commander,
        target: None,
    }));
    for command in commands {
        civ::validate(&sim.rules, &sim.game, a, command).unwrap();
    }
}

#[test]
fn civilization_starting_research_is_available_before_any_city_is_founded() {
    let rules = Ruleset::stock();
    let roster: Vec<_> = [("maori", "kupe"), ("phoenicia", "dido"), ("rome", "trajan")]
        .into_iter()
        .map(
            |(civilization, leader)| civilization::CivilizationSelection {
                civilization: civilization.into(),
                leader: leader.into(),
            },
        )
        .collect();
    let game = setup::new_game_with_roster(
        &rules,
        GameConfig {
            width: 20,
            height: 12,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
        &roster,
    )
    .unwrap();
    assert!(game.cities.is_empty());
    let maori = game.players.get(PlayerId(0)).unwrap();
    assert!(maori.technologies.contains("sailing"));
    assert!(maori.technologies.contains("shipbuilding"));
    assert!(!maori.boosted_techs.contains("writing"));
    let phoenician = game.players.get(PlayerId(1)).unwrap();
    assert!(phoenician.boosted_techs.contains("writing"));
    assert!(!phoenician.technologies.contains("writing"));
    assert_eq!(phoenician.research.invested("writing"), 1900);
    let roman = game.players.get(PlayerId(2)).unwrap();
    assert!(!roman.technologies.contains("sailing"));
    assert!(!roman.boosted_techs.contains("writing"));
}

#[test]
fn palgum_city_placement_requires_a_river_in_addition_to_its_research() {
    let (r, mut g, a, c) = fixture("babylon", "hammurabi");
    g.players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert("irrigation".into());
    let item = Production::Building("palgum".into());
    assert!(c6_sim::query::can_produce(&r, &g, c, &item).is_err());
    let center = g.cities.get(c).unwrap().plot;
    g.board.get_mut(center).unwrap().river = true;
    c6_sim::query::can_produce(&r, &g, c, &item).unwrap();
    assert!(
        c6_sim::query::can_produce(&r, &g, c, &Production::Building("water_mill".into())).is_err()
    );
}

#[test]
fn queens_bibliotheque_obeys_real_government_tiers_prerequisites_and_exclusion() {
    let (r, mut g, a, c) = fixture("sweden", "kristina");
    let plaza = add_district(&mut g, c, DistrictKind::GovernmentPlaza);
    let item = Production::Building("queens_bibliotheque".into());
    g.players.get_mut(a).unwrap().government = "monarchy".into();
    g.players.get_mut(a).unwrap().government_history =
        c6_sim::government::initial_history(&g.players.get_mut(a).unwrap().government);
    g.players
        .get_mut(a)
        .unwrap()
        .last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&r, &g.players.get_mut(a).unwrap().government);
    assert!(c6_sim::query::can_produce(&r, &g, c, &item).is_err());
    g.districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .install("ancestral_hall".into());
    g.players.get_mut(a).unwrap().government = "classical_republic".into();
    g.players.get_mut(a).unwrap().government_history =
        c6_sim::government::initial_history(&g.players.get_mut(a).unwrap().government);
    g.players
        .get_mut(a)
        .unwrap()
        .last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&r, &g.players.get_mut(a).unwrap().government);
    assert!(c6_sim::query::can_produce(&r, &g, c, &item).is_err());
    g.players.get_mut(a).unwrap().government = "monarchy".into();
    g.players.get_mut(a).unwrap().government_history =
        c6_sim::government::initial_history(&g.players.get_mut(a).unwrap().government);
    g.players
        .get_mut(a)
        .unwrap()
        .last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&r, &g.players.get_mut(a).unwrap().government);
    c6_sim::query::can_produce(&r, &g, c, &item).unwrap();
    g.districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .install("intelligence_agency".into());
    assert!(c6_sim::query::can_produce(&r, &g, c, &item).is_err());
    g.districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .remove("intelligence_agency");
    g.players.get_mut(a).unwrap().civilization = "france".into();
    g.players.get_mut(a).unwrap().leader = "catherine_de_medici".into();
    assert!(c6_sim::query::can_produce(&r, &g, c, &item).is_err());
}
