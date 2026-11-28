//! Ownership normalization is an approximate public-prose profile, not native parity.
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    civilization::{ContentKind, UniqueContent},
    culture::{self, Slot, Work, WorkKind, WorkLocation},
    diplomacy,
    engine::{self, AttackMode, AttackTarget, Command, Simulator},
    hex::Board,
    ids::*,
    model::*,
    production::{ConstructionStatus, ProductionInvestment},
    rules::Ruleset,
    setup::{self, GameConfig},
    systems::{CaptureDisposition, SystemCommand},
    tactics::RepairTarget,
};
use std::sync::Arc;
const OLD: PlayerId = PlayerId(0);
const NEW: PlayerId = PlayerId(1);
fn fixture(old: &str, new: &str, kind: DistrictKind) -> (Ruleset, Game, CityId, DistrictId) {
    let r = Ruleset::stock();
    let mut g = setup::new_game(
        &r,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.board = Board::new(
        12,
        12,
        false,
        Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        },
    );
    g.turn = 10;
    g.units = Default::default();
    g.systems.geography = Default::default();
    for (id, p) in g.players.iter_mut() {
        if p.kind == PlayerKind::Major {
            p.civilization = if id == OLD { old } else { new }.into();
            p.leader = (&r.civilizations[p.civilization.as_str()].default_leader).into();
            p.met.insert(if id == OLD { NEW } else { OLD });
        }
        p.units.clear();
        p.known_cliff_edges.clear();
        p.visible.extend((0..144).map(PlotId));
        p.discovered.extend((0..144).map(PlotId));
    }
    let city = add_city(&mut g, OLD, PlotId(65));
    // Keep a distinct original capital; this city can be traded/liberated.
    let capital = add_city(&mut g, OLD, PlotId(0));
    g.players.get_mut(OLD).unwrap().capital = Some(capital);
    let other = add_city(&mut g, NEW, PlotId(143));
    g.players.get_mut(NEW).unwrap().capital = Some(other);
    let d = g.districts.insert(District {
        city,
        kind,
        plot: PlotId(66),
        construction_cost: 237,
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(d);
    c6_sim::fortifications::initialize_district(&r, &mut g, d);
    g.cities.get_mut(city).unwrap().territory.insert(PlotId(66));
    let tile = g.board.get_mut(PlotId(66)).unwrap();
    tile.district = Some(d);
    tile.owner = Some(OLD);
    (r, g, city, d)
}
fn free_cities(game: &Game) -> PlayerId {
    game.players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0
}
fn authored_fixture(
    old: &str,
    new: &str,
    kind: DistrictKind,
) -> (Ruleset, Game, CityId, DistrictId) {
    let (mut rules, mut game, city, district) = fixture(old, new, kind);
    rules.id = "authored-captured-infrastructure".into();
    game.ruleset_id = rules.id.clone();
    (rules, game, city, district)
}
fn add_city(g: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let city = g.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 4,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    let d = g.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(d);
    g.players.get_mut(owner).unwrap().cities.push(city);
    let tile = g.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.district = Some(d);
    tile.owner = Some(owner);
    city
}
fn work(g: &mut Game, city: CityId, building: &str, index: u8, kind: WorkKind) {
    g.systems.culture.works.push(Work {
        name: format!("work {index}"),
        creator: "homer".into(),
        kind,
        era: Era::Ancient,
        origin: OLD,
        location: Slot {
            city,
            building: building.into(),
            index,
        }
        .into(),
    });
}
fn bank(g: &mut Game, city: CityId, item: Production, invested: i32) {
    g.cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .investments
        .push(ProductionInvestment {
            item,
            invested: invested.into(),
            started_turn: 3,
            completion_overflow: None,
            upfront_resources: Default::default(),
            pending_unit_carbon_payer: None,
        });
}
#[test]
fn surviving_sites_preserve_identity_damage_quotes_every_commitment_and_rng() {
    let (r, mut g, city, d) = authored_fixture("mongolia", "rome", DistrictKind::Encampment);
    g.players
        .get_mut(NEW)
        .unwrap()
        .technologies
        .insert("horseback_riding".into());
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("ordu".into());
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged("ordu", true);
    g.districts.get_mut(d).unwrap().pillaged = true;
    g.districts.get_mut(d).unwrap().construction = ConstructionStatus::Complete;
    bank(&mut g, city, Production::Building("ordu".into()), 61);
    bank(
        &mut g,
        city,
        Production::Repair(RepairTarget::Building {
            district: d,
            building: "ordu".into(),
        }),
        41,
    );
    bank(
        &mut g,
        city,
        Production::Repair(RepairTarget::District(d)),
        31,
    );
    bank(&mut g, city, Production::Unit("swordsman".into()), 21);
    let payment = c6_sim::unit_economy::acquisition_cost(&r.units["swordsman"], 100).unwrap();
    let paid: std::collections::BTreeMap<_, _> = [(payment.resource, payment.amount)].into();
    g.cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .investments
        .last_mut()
        .unwrap()
        .upfront_resources = paid.clone();
    g.cities.get_mut(city).unwrap().production = Some(Production::Unit("swordsman".into()));
    g.cities.get_mut(city).unwrap().production_bank.overflow = 43.into();
    let rng = serde_json::to_value(&g).unwrap()["rng"].clone();
    engine::transfer_city(&r, &mut g, city, NEW).unwrap();
    let site = g.districts.get(d).unwrap();
    assert_eq!(site.construction_cost, 237);
    assert_eq!(site.construction, ConstructionStatus::Complete);
    assert!(site.pillaged);
    assert!(site.buildings.is_pillaged("stable"));
    assert!(!site.buildings.is_installed("ordu"));
    assert_eq!(g.board.get(PlotId(66)).unwrap().district, Some(d));
    let c = g.cities.get(city).unwrap();
    assert!(c.production.is_none());
    assert_eq!(c.production_bank.overflow, 43);
    assert_eq!(
        c.production_bank
            .investments
            .iter()
            .map(|e| e.invested)
            .collect::<Vec<_>>(),
        [61, 41, 31, 21]
    );
    assert_eq!(
        c.production_bank.investments[0].item,
        Production::Building("stable".into())
    );
    assert_eq!(
        c.production_bank.investments[1].item,
        Production::Repair(RepairTarget::Building {
            district: d,
            building: "stable".into()
        })
    );
    for entry in &c.production_bank.investments {
        assert_eq!(entry.started_turn, 3);
        if matches!(entry.item, Production::Unit(_)) {
            assert_eq!(entry.upfront_resources, paid);
        } else {
            assert!(entry.upfront_resources.is_empty());
        }
    }
    assert_eq!(serde_json::to_value(&g).unwrap()["rng"], rng);
    let district_repair = RepairTarget::District(d);
    let building_repair = RepairTarget::Building {
        district: d,
        building: "stable".into(),
    };
    assert_eq!(
        c6_sim::tactics::repair_cost(&r, &g, city, &district_repair),
        Some(60)
    );
    assert!(c6_sim::tactics::validate_repair(&r, &g, city, &building_repair).is_err());
    c6_sim::production::select(&r, &mut g, city, Production::Repair(district_repair)).unwrap();
    c6_sim::production::add(&r, &mut g, city, 100_000).unwrap();
    assert!(engine::complete_city_production(
        &r,
        &mut g,
        city,
        &mut vec![]
    ));
    assert!(c6_sim::tactics::repair_candidates(&g, city).contains(&building_repair));
    c6_sim::production::select(&r, &mut g, city, Production::Repair(building_repair)).unwrap();
    c6_sim::production::add(&r, &mut g, city, 100_000).unwrap();
    assert!(engine::complete_city_production(
        &r,
        &mut g,
        city,
        &mut vec![]
    ));
    assert!(
        g.districts
            .get(d)
            .unwrap()
            .buildings
            .is_unpillaged("stable")
    );
    assert!(!g.districts.get(d).unwrap().buildings.is_installed("ordu"));
}
#[test]
fn foreign_unique_to_different_unique_removes_site_and_its_work_not_unrelated_orders() {
    let (r, mut g, city, d) = authored_fixture("vietnam", "zulu", DistrictKind::Thanh);
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("barracks".into());
    bank(&mut g, city, Production::Building("barracks".into()), 51);
    bank(
        &mut g,
        city,
        Production::Repair(RepairTarget::District(d)),
        41,
    );
    bank(&mut g, city, Production::Unit("warrior".into()), 31);
    g.systems.environment.reactor_age.insert(d, 4);
    engine::transfer_city(&r, &mut g, city, NEW).unwrap();
    assert!(!g.districts.contains(d));
    assert_eq!(g.board.get(PlotId(66)).unwrap().district, None);
    assert!(!g.cities.get(city).unwrap().districts.contains(&d));
    assert!(!g.systems.environment.reactor_age.contains_key(&d));
    let bank = &g.cities.get(city).unwrap().production_bank;
    assert_eq!(bank.investments.len(), 1);
    assert_eq!(bank.investments[0].item, Production::Unit("warrior".into()));
}
#[test]
fn generic_to_locked_recipient_replacement_retains_placed_cost_and_work() {
    let (r, mut g, city, d) = authored_fixture("rome", "england", DistrictKind::Harbor);
    g.districts.get_mut(d).unwrap().construction = ConstructionStatus::Placed;
    bank(
        &mut g,
        city,
        Production::District {
            kind: DistrictKind::Harbor,
            plot: PlotId(66),
            layout: Default::default(),
        },
        97,
    );
    g.players.get_mut(NEW).unwrap().technologies.clear();
    engine::transfer_city(&r, &mut g, city, NEW).unwrap();
    let site = g.districts.get(d).unwrap();
    assert_eq!(site.kind, DistrictKind::RoyalNavyDockyard);
    assert_eq!(site.construction_cost, 237);
    assert_eq!(site.construction, ConstructionStatus::Placed);
    assert!(
        matches!(&g.cities.get(city).unwrap().production_bank.investments[0].item,Production::District {kind,..} if *kind==DistrictKind::RoyalNavyDockyard)
    );
}
#[test]
fn compatible_work_rekeys_and_lost_capacity_is_private_zero_income_movable_reserve() {
    let (r, mut g, city, d) = fixture("rome", "maori", DistrictKind::TheaterSquare);
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("amphitheater".into());
    work(&mut g, city, "amphitheater", 0, WorkKind::Writing);
    engine::transfer_city(&r, &mut g, city, NEW).unwrap();
    assert_eq!(
        g.systems.culture.works[0].location,
        WorkLocation::Reserve { owner: NEW }
    );
    assert_eq!(g.systems.culture.works[0].origin, OLD);
    assert_eq!(g.systems.culture.works[0].name, "work 0");
    assert_eq!(culture::city_yields(&r, &g, city).culture, 0);
    assert_eq!(culture::tourism_sources(&r, &g, NEW).secular, 0);
    let query_rng = g.rng.clone();
    let mut sim = Simulator {
        rules: Arc::new(r.clone()),
        game: g,
    };
    sim.game.active_player = OLD;
    assert_eq!(sim.player_view().unwrap().culture_work_ids().next(), None);
    sim.game.active_player = NEW;
    assert_eq!(
        sim.player_view()
            .unwrap()
            .culture_work_ids()
            .collect::<Vec<_>>(),
        [0]
    );
    let mut g = sim.game;
    assert!(culture::validate_state(&g).is_empty());
    assert_eq!(g.rng, query_rng);
    // The public snapshot boundary validates physical slots and reserve ownership.
    let mut snapshot_rules = r.clone();
    configuration_fixture::repair_state(&mut snapshot_rules, &mut g, OLD);
    configuration_fixture::repair_state(&mut snapshot_rules, &mut g, NEW);
    let simulator = Simulator::new(Arc::new(snapshot_rules), g).unwrap();
    let snapshot = simulator.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(simulator.rules.clone(), &snapshot).unwrap();
    assert_eq!(
        restored.game.systems.culture.works[0].location,
        WorkLocation::Reserve { owner: NEW }
    );
    let r = (*simulator.rules).clone();
    let mut g = simulator.game;
    let mut resumed = restored.game;
    // Reserve ownership is independent of its former city and survives another transfer.
    engine::transfer_city(&r, &mut g, city, OLD).unwrap();
    engine::transfer_city(&r, &mut resumed, city, OLD).unwrap();
    assert_eq!(
        g.systems.culture.works[0].location,
        WorkLocation::Reserve { owner: NEW }
    );
    let capital = g.players.get(NEW).unwrap().capital.unwrap();
    let command = culture::Command::MoveWork {
        work: 0,
        to: Slot {
            city: capital,
            building: "palace".into(),
            index: 0,
        },
    };
    culture::validate(&r, &g, NEW, &command).unwrap();
    culture::apply(&r, &mut g, NEW, command.clone());
    culture::validate(&r, &resumed, NEW, &command).unwrap();
    culture::apply(&r, &mut resumed, NEW, command);
    assert_eq!(
        serde_json::to_value(&g).unwrap(),
        serde_json::to_value(&resumed).unwrap()
    );
    assert_eq!(g.systems.culture.works[0].location.city(), Some(capital));
    assert_eq!(culture::city_yields(&r, &g, capital).culture, 200);
}
#[test]
fn compatible_relic_and_music_slots_rekey_even_when_pillaged() {
    for (district, old, new, recipient, kind) in [
        (
            DistrictKind::HolySite,
            "stave_church",
            "temple",
            "rome",
            WorkKind::Relic,
        ),
        (
            DistrictKind::TheaterSquare,
            "broadcast_center",
            "film_studio",
            "america",
            WorkKind::Music,
        ),
    ] {
        let (r, mut g, city, d) = fixture("norway", recipient, district);
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .install(old.into());
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .set_pillaged(old, true);
        work(&mut g, city, old, 0, kind);
        engine::transfer_city(&r, &mut g, city, NEW).unwrap();
        assert_eq!(
            g.systems.culture.works[0].location,
            Slot {
                city,
                building: new.into(),
                index: 0
            }
        );
        assert!(g.districts.get(d).unwrap().buildings.is_pillaged(new));
        assert!(culture::validate_state(&g).is_empty());
    }
}

#[test]
fn great_work_slot_errors_match_across_transfer_end_turn_and_import() {
    let (mut rules, mut game, city, first) = fixture("norway", "rome", DistrictKind::HolySite);
    let second = game.districts.insert(District {
        city,
        kind: DistrictKind::HolySite,
        plot: PlotId(67),
        ..Default::default()
    });
    let state = game.cities.get_mut(city).unwrap();
    state.districts.push(second);
    state.territory.insert(PlotId(67));
    let plot = game.board.get_mut(PlotId(67)).unwrap();
    plot.district = Some(second);
    plot.owner = Some(OLD);
    for (district, key) in [(first, "stave_church"), (second, "temple")] {
        game.districts
            .get_mut(district)
            .unwrap()
            .buildings
            .install(key.into());
    }
    configuration_fixture::repair_state(&mut rules, &mut game, OLD);
    configuration_fixture::repair_state(&mut rules, &mut game, NEW);
    // Round-closing EndTurn checks every prospective rebellion transfer.
    let free = free_cities(&game);
    game.active_player = free;
    work(&mut game, city, "stave_church", 0, WorkKind::Relic);

    let rules = Arc::new(rules);
    for (index, expected) in [
        (0, "captured Great Work rekey collision"),
        (1, "invalid captured Great Work slot"),
    ] {
        let mut simulator = Simulator {
            rules: rules.clone(),
            game: game.clone(),
        };
        work(&mut simulator.game, city, "temple", index, WorkKind::Relic);
        let before = simulator.snapshot_json().unwrap();
        assert_eq!(
            engine::transfer_city(&rules, &mut simulator.game, city, NEW).unwrap_err(),
            expected
        );
        assert_eq!(
            simulator.execute(free, Command::EndTurn).unwrap_err(),
            engine::Error::Invalid(format!("unsupported automatic city transfer: {expected}"))
        );
        assert_eq!(simulator.snapshot_json().unwrap(), before);
        let import = Simulator::from_snapshot_json(rules.clone(), &before);
        let error = import.err().expect("invalid imported transfer");
        assert!(format!("{error:?}").contains(expected), "{error:?}");
    }
}

#[test]
fn authored_linked_canal_reservation_requires_unchanged_side_kind() {
    use c6_sim::canals::{CanalDistrictPlan, CanalPlan};

    let (mut rules, mut game, city, district) =
        authored_fixture("england", "rome", DistrictKind::Canal);
    rules.districts.insert(
        DistrictKind::Ikanda,
        rules.districts[DistrictKind::Canal].clone(),
    );
    rules.unique_content.insert(
        "ikanda".into(),
        UniqueContent {
            constructible: true,
            kind: ContentKind::District,
            civilization: Some("england".into()),
            leader: None,
            replaces: Some(DistrictKind::Canal.as_str().into()),
        },
    );
    game.systems.district_pricing = Default::default();
    c6_sim::district_pricing::initialize(&rules, &mut game);
    configuration_fixture::repair_state(&mut rules, &mut game, OLD);
    configuration_fixture::repair_state(&mut rules, &mut game, NEW);
    // Round-closing EndTurn checks every prospective rebellion transfer.
    let free = free_cities(&game);
    game.active_player = free;
    let side = game.districts.get(district).unwrap().plot;
    let board = &game.board;
    let plot = board.id_at(board.hex(side).unwrap().neighbor(0)).unwrap();
    let coast = board.id_at(board.hex(plot).unwrap().neighbor(0)).unwrap();
    game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    game.board.get_mut(plot).unwrap().owner = Some(OLD);
    let city_state = game.cities.get_mut(city).unwrap();
    city_state.territory.insert(plot);
    let ports = [city_state.plot, plot];

    let rules = Arc::new(rules);
    for key in [DistrictKind::Canal, DistrictKind::Ikanda] {
        let mut game = game.clone();
        let site = game.districts.get_mut(district).unwrap();
        site.kind = key.into();
        site.construction = ConstructionStatus::Placed;
        site.layout = DistrictLayout::NavalPassage { ports };
        let plan = CanalPlan {
            axis: 0,
            sides: [coast, side],
            districts: vec![CanalDistrictPlan {
                plot: side,
                kind: key.into(),
                ports,
            }],
        };
        assert!(plan.valid_shape(game.board.geometry(), plot));
        let layout = WonderLayout::Canal(plan);
        game.world.wonder_sites.insert(
            plot,
            WonderSite {
                city,
                kind: "panama_canal".into(),
                layout: layout.clone(),
                status: ConstructionStatus::Placed,
                admitted_feature: None,
            },
        );
        let item = Production::Wonder {
            kind: "panama_canal".into(),
            plot,
            layout,
        };
        bank(&mut game, city, item.clone(), 43);
        let mut simulator = Simulator {
            rules: rules.clone(),
            game,
        };
        let snapshot = simulator.snapshot_json().unwrap();
        let import = Simulator::from_snapshot_json(rules.clone(), &snapshot);
        if key == DistrictKind::Canal {
            let mut restored = import.unwrap();
            engine::transfer_city(&rules, &mut restored.game, city, NEW).unwrap();
            let restored_city = restored.game.cities.get(city).unwrap();
            assert_eq!(restored_city.owner, NEW);
            assert_eq!(
                restored_city
                    .production_bank
                    .investment(&item)
                    .unwrap()
                    .invested,
                43
            );
        } else {
            let expected = "unsupported captured normalization of linked reserved districts";
            let error = import.err().expect("invalid imported transfer");
            assert!(format!("{error:?}").contains(expected), "{error:?}");
            assert_eq!(
                engine::transfer_city(&rules, &mut simulator.game, city, NEW).unwrap_err(),
                expected
            );
            assert_eq!(
                simulator.execute(free, Command::EndTurn).unwrap_err(),
                engine::Error::Invalid(format!("unsupported automatic city transfer: {expected}"))
            );
            assert_eq!(simulator.snapshot_json().unwrap(), snapshot);
        }
    }
}

#[test]
fn invalid_graph_inventory_and_investment_collisions_reject_without_any_mutation() {
    for scenario in 0..4 {
        let (mut r, mut g, city, d) =
            authored_fixture("mongolia", "rome", DistrictKind::Encampment);
        match scenario {
            0 => {
                r.unique_content.get_mut("ordu").unwrap().replaces = Some("ordu".into());
            }
            1 => {
                g.districts
                    .get_mut(d)
                    .unwrap()
                    .buildings
                    .install("ordu".into());
                g.districts
                    .get_mut(d)
                    .unwrap()
                    .buildings
                    .install("stable".into());
            }
            2 => {
                bank(&mut g, city, Production::Building("ordu".into()), 21);
                bank(&mut g, city, Production::Building("stable".into()), 47);
            }
            _ => {
                r.buildings
                    .insert("other_stable".into(), r.buildings["stable"].clone());
                r.unique_content.insert(
                    "other_stable".into(),
                    UniqueContent {
                        constructible: true,
                        kind: ContentKind::Building,
                        civilization: Some("rome".into()),
                        leader: None,
                        replaces: Some("stable".into()),
                    },
                );
                r.unique_content.insert(
                    "stable".into(),
                    UniqueContent {
                        constructible: true,
                        kind: ContentKind::Building,
                        civilization: Some("rome".into()),
                        leader: None,
                        replaces: None,
                    },
                );
                r.buildings
                    .insert("third_stable".into(), r.buildings["stable"].clone());
                let declaration = r.unique_content["other_stable"].clone();
                r.unique_content.insert("third_stable".into(), declaration);
                g.districts
                    .get_mut(d)
                    .unwrap()
                    .buildings
                    .install("ordu".into());
            }
        }
        let before = serde_json::to_value(&g).unwrap();
        assert!(
            engine::transfer_city(&r, &mut g, city, NEW).is_err(),
            "scenario {scenario}"
        );
        assert_eq!(serde_json::to_value(&g).unwrap(), before);
    }
}
#[test]
fn actual_combat_keep_and_liberation_normalize_each_owner_without_completion_rewards() {
    for disposition in [CaptureDisposition::Keep, CaptureDisposition::Liberate] {
        let (mut r, mut g, city, d) = authored_fixture("greece", "rome", DistrictKind::Acropolis);
        crate::disable_domination(&mut g);
        g.active_player = NEW;
        let state = g.cities.get_mut(city).unwrap();
        state.hp = 1;
        state.liberator = Some(NEW);
        g.districts.get_mut(d).unwrap().construction = ConstructionStatus::Placed;
        let district_order = |kind: DistrictKind| Production::District {
            kind,
            plot: PlotId(66),
            layout: Default::default(),
        };
        bank(&mut g, city, district_order(DistrictKind::Acropolis), 97);
        g.cities.get_mut(city).unwrap().production = Some(district_order(DistrictKind::Acropolis));
        let from = g
            .board
            .neighbors(PlotId(65))
            .into_iter()
            .find(|p| *p != PlotId(66))
            .unwrap();
        let attacker = g.units.insert(Unit {
            owner: NEW,
            kind: "warrior".into(),
            plot: from,
            hp: 100,
            movement: c6_sim::MovementPoints::from_whole(4),
            attacks_remaining: 1,
            ..Default::default()
        });
        g.players.get_mut(NEW).unwrap().units.push(attacker);
        g.diplomacy.relation_mut(OLD, NEW).at_war = true;
        configuration_fixture::repair_state(&mut r, &mut g, NEW);
        let mut sim = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        let envoys = sim.game.players.get(NEW).unwrap().unassigned_envoys;
        let mut rng = sim.game.rng.clone();
        rng.gameplay.below(12).unwrap();
        rng.gameplay.below(12).unwrap();
        rng.gameplay.below(12).unwrap();
        sim.execute(
            NEW,
            Command::Attack {
                attacker,
                target: AttackTarget::City(city),
                mode: AttackMode::Melee,
            },
        )
        .unwrap();
        assert_eq!(sim.game.rng, rng);
        assert_eq!(
            sim.game.districts.get(d).unwrap().kind,
            DistrictKind::TheaterSquare
        );
        let captured = sim.game.cities.get(city).unwrap();
        assert!(captured.production.is_none());
        assert_eq!(captured.liberator, None);
        let bank = &captured.production_bank;
        assert_eq!(
            bank.invested(&district_order(DistrictKind::TheaterSquare)),
            97
        );
        assert_eq!(sim.game.players.get(NEW).unwrap().unassigned_envoys, envoys);
        sim.execute(
            NEW,
            Command::System(SystemCommand::ResolveCapturedCity { city, disposition }),
        )
        .unwrap();
        let expected = if disposition == CaptureDisposition::Keep {
            DistrictKind::TheaterSquare
        } else {
            DistrictKind::Acropolis
        };
        let site = sim.game.districts.get(d).unwrap();
        assert_eq!(site.kind, expected);
        assert_eq!(site.construction, ConstructionStatus::Placed);
        assert_eq!(site.construction_cost, 237);
        let city = sim.game.cities.get(city).unwrap();
        assert_eq!(
            city.liberator,
            (disposition == CaptureDisposition::Liberate).then_some(NEW)
        );
        let retained = &city.production_bank.investments;
        assert_eq!(retained.len(), 1);
        assert_eq!(retained[0].item, district_order(expected));
        assert_eq!(retained[0].invested, 97);
        assert_eq!(retained[0].started_turn, 3);
    }
}
#[test]
fn treaty_and_loyalty_use_the_same_normalization() {
    let (r, mut g, city, d) = fixture("greece", "rome", DistrictKind::Acropolis);
    diplomacy::apply_checked(
        &r,
        &mut g,
        OLD,
        diplomacy::Command::Propose {
            target: NEW,
            give: diplomacy::Terms {
                cities: vec![city],
                ..Default::default()
            },
            receive: Default::default(),
            duration: 30,
        },
    )
    .unwrap();
    diplomacy::apply_checked(
        &r,
        &mut g,
        NEW,
        diplomacy::Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    assert_eq!(
        g.districts.get(d).unwrap().kind,
        DistrictKind::TheaterSquare
    );
    let pressure_city = add_city(&mut g, OLD, PlotId(64));
    g.cities.get_mut(pressure_city).unwrap().population = 100;
    g.cities.get_mut(city).unwrap().population = 1;
    g.cities.get_mut(city).unwrap().loyalty = 0;
    assert!(diplomacy::loyalty_change(&r, &g, city) < 0);
    diplomacy::settle_city_loyalty(&r, &mut g, city);
    let free = g.cities.get(city).unwrap().owner;
    assert_eq!(g.players.get(free).unwrap().kind, PlayerKind::FreeCities);
    assert_eq!(
        g.districts.get(d).unwrap().kind,
        DistrictKind::TheaterSquare
    );
}

#[test]
fn court_accession_checks_recipient_infrastructure_before_transfer() {
    let (mut rules, mut game, city, district) =
        fixture("rome", "france", DistrictKind::TheaterSquare);
    crate::disable_domination(&mut game);
    game.active_player = NEW;
    game.players.get_mut(NEW).unwrap().leader = "eleanor".into();
    configuration_fixture::repair_state(&mut rules, &mut game, NEW);
    for key in [DistrictKind::Aerodrome, DistrictKind::Canal] {
        rules
            .districts
            .insert(key, rules.districts[DistrictKind::TheaterSquare].clone());
        rules.unique_content.insert(
            key.as_str().into(),
            UniqueContent {
                constructible: true,
                kind: ContentKind::District,
                civilization: Some("france".into()),
                leader: Some("eleanor".into()),
                replaces: Some(DistrictKind::TheaterSquare.as_str().into()),
            },
        );
    }
    let nearby = add_city(&mut game, NEW, PlotId(64));
    game.cities.get_mut(nearby).unwrap().population = 100;
    game.cities.get_mut(city).unwrap().loyalty = 0;
    assert!(diplomacy::loyalty_change(&rules, &game, city) < 0);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let before = sim.snapshot_json().unwrap();
    let events = diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    assert!(events.iter().any(|event| {
        event.contains("ambiguous recipient infrastructure family: theater_square")
    }));
    assert_eq!(sim.snapshot_json().unwrap(), before);

    let rules = Arc::make_mut(&mut sim.rules);
    rules.unique_content.remove(DistrictKind::Canal.as_str());
    rules.districts.remove(DistrictKind::Canal);
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    assert_eq!(sim.game.cities.get(city).unwrap().owner, NEW);
    assert_eq!(sim.game.cities.get(city).unwrap().loyalty, 100);
    assert_eq!(
        sim.game.systems.diplomacy.defections[&city].previous_owner,
        OLD
    );
    sim.execute(
        NEW,
        Command::System(SystemCommand::Diplomacy(
            diplomacy::Command::RespondDefection { city, accept: true },
        )),
    )
    .unwrap();
    assert!(!sim.game.systems.diplomacy.defections.contains_key(&city));
    let view = sim.player_view().unwrap();
    let observed = view.owned_district(district).unwrap();
    assert_eq!(observed.kind, DistrictKind::Aerodrome);
    assert_eq!(observed.construction_cost, 237);
}

#[test]
fn custom_unique_removal_uses_existing_work_tombstones_and_cleanup() {
    let (mut r, mut g, city, district) = fixture("greece", "rome", DistrictKind::Acropolis);
    r.districts.insert(
        DistrictKind::Aerodrome,
        r.districts[DistrictKind::TheaterSquare].clone(),
    );
    r.unique_content.insert(
        DistrictKind::Aerodrome.as_str().into(),
        UniqueContent {
            constructible: true,
            kind: ContentKind::District,
            civilization: Some("rome".into()),
            leader: None,
            replaces: Some(DistrictKind::TheaterSquare.as_str().into()),
        },
    );
    g.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("amphitheater".into());
    work(&mut g, city, "amphitheater", 0, WorkKind::Writing);
    g.systems
        .city_economy
        .cities
        .entry(city)
        .or_default()
        .specialists
        .insert(district, 1);
    g.systems
        .culture
        .people_effects
        .districts
        .insert(district, [(culture::DistrictBonusKind::AirSlots, 2)].into());
    engine::transfer_city(&r, &mut g, city, NEW).unwrap();
    assert!(!g.districts.contains(district));
    assert!(g.systems.culture.destroyed_works.contains(&0));
    assert!(
        !g.systems
            .culture
            .people_effects
            .districts
            .contains_key(&district)
    );
    assert!(
        !g.systems.city_economy.cities[&city]
            .specialists
            .contains_key(&district)
    );
    g.active_player = NEW;
    let sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    assert_eq!(sim.player_view().unwrap().culture_work_ids().next(), None);
}
#[test]
fn major_combat_preflights_custom_transfer_before_damage_or_rng() {
    for (unit, mode, city_hp, barbarian, original_capital) in [
        ("warrior", AttackMode::Melee, 1, false, false),
        ("warrior", AttackMode::Melee, 200, false, false),
        ("archer", AttackMode::Ranged, 2, false, false),
        ("catapult", AttackMode::Bombard, 2, false, false),
        ("warrior", AttackMode::Melee, 1, true, false),
        ("warrior", AttackMode::Melee, 1, true, true),
    ] {
        let (mut rules, mut game, city, district) =
            fixture("mongolia", "rome", DistrictKind::Encampment);
        game.active_player = NEW;
        game.cities.get_mut(city).unwrap().hp = city_hp;
        if original_capital {
            game.players.get_mut(OLD).unwrap().capital_identity =
                Some(c6_sim::capital::CapitalIdentity {
                    first_founded_plot: PlotId(65),
                    domination_city: city,
                });
        }
        if barbarian {
            game.players.get_mut(NEW).unwrap().kind = PlayerKind::Barbarian;
        }
        let buildings = &mut game.districts.get_mut(district).unwrap().buildings;
        buildings.install("ordu".into());
        buildings.install("stable".into());
        let plot = game
            .board
            .neighbors(PlotId(65))
            .into_iter()
            .find(|p| *p != PlotId(66))
            .unwrap();
        let attacker = game.units.insert(Unit {
            owner: NEW,
            kind: unit.into(),
            plot,
            hp: 100,
            movement: c6_sim::MovementPoints::from_whole(2),
            attacks_remaining: 1,
            ..Default::default()
        });
        game.players.get_mut(NEW).unwrap().units.push(attacker);
        game.diplomacy.relation_mut(OLD, NEW).at_war = true;
        configuration_fixture::repair_state(&mut rules, &mut game, NEW);
        let mut simulator = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let command = Command::Attack {
            attacker,
            target: AttackTarget::City(city),
            mode,
        };
        if barbarian {
            assert_eq!(simulator.validate(NEW, &command), Ok(()));
            simulator.execute(NEW, command).unwrap();
            assert_eq!(simulator.game.cities.contains(city), original_capital);
            if original_capital {
                assert_eq!(simulator.game.cities.get(city).unwrap().hp, 1);
            }
            continue;
        }
        let before = simulator.snapshot_json().unwrap();
        let expected = engine::Error::Invalid("captured building inventory rekey collision".into());
        assert_eq!(
            simulator.validate(NEW, &command),
            Err(expected.clone()),
            "{unit} at {city_hp} HP"
        );
        assert_eq!(simulator.execute(NEW, command).unwrap_err(), expected);
        assert_eq!(simulator.snapshot_json().unwrap(), before);
    }
}
#[test]
fn inherited_placed_site_requires_legal_reselection_and_completes_once_with_recipient_rules() {
    let (mut rules, mut game, city, district) =
        authored_fixture("rome", "england", DistrictKind::Harbor);
    game.active_player = NEW;
    configuration_fixture::repair_state(&mut rules, &mut game, NEW);
    game.board.get_mut(PlotId(66)).unwrap().terrain = Terrain::Coast;
    game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
    bank(
        &mut game,
        city,
        Production::District {
            kind: DistrictKind::Harbor,
            plot: PlotId(66),
            layout: Default::default(),
        },
        97,
    );
    game.players.get_mut(NEW).unwrap().technologies.clear();
    let old_units = game.players.get(NEW).unwrap().units.len();
    engine::transfer_city(&rules, &mut game, city, NEW).unwrap();
    assert_eq!(game.players.get(NEW).unwrap().units.len(), old_units);
    let target = Production::District {
        kind: DistrictKind::RoyalNavyDockyard,
        plot: PlotId(66),
        layout: Default::default(),
    };
    assert!(c6_sim::production::select(&rules, &mut game, city, target.clone()).is_err());
    game.players
        .get_mut(NEW)
        .unwrap()
        .technologies
        .extend(["sailing".into(), "celestial_navigation".into()]);
    c6_sim::production::select(&rules, &mut game, city, target.clone()).unwrap();
    assert_eq!(
        game.cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&target),
        97
    );
    c6_sim::production::add(&rules, &mut game, city, 10000).unwrap();
    let mut trace = vec![];
    assert!(engine::complete_city_production(
        &rules, &mut game, city, &mut trace
    ));
    assert!(!engine::complete_city_production(
        &rules, &mut game, city, &mut trace
    ));
    let site = game.districts.get(district).unwrap();
    assert_eq!(site.kind, DistrictKind::RoyalNavyDockyard);
    assert_eq!(site.construction, ConstructionStatus::Complete);
    assert_eq!(site.construction_cost, 237);
    assert_eq!(
        game.flow
            .pending_events
            .iter()
            .filter(|event| matches!(event,
        engine::GameEvent::ProductionCompleted { item: Production::District { kind, .. }, .. }
        if *kind == DistrictKind::RoyalNavyDockyard))
            .count(),
        1
    );
    let mut simulator = Simulator {
        rules: Arc::new(rules),
        game,
    };
    simulator
        .execute(
            NEW,
            Command::SetProduction {
                city,
                production: Production::Unit("warrior".into()),
            },
        )
        .unwrap();
    assert_eq!(
        simulator.game.players.get(NEW).unwrap().units.len(),
        old_units + 1
    );
}
#[test]
fn nested_owned_aliases_select_the_leaf_without_destroying_the_ancestor_site() {
    let (mut rules, mut game, city, district) =
        authored_fixture("england", "england", DistrictKind::RoyalNavyDockyard);
    for (key, parent) in [
        (DistrictKind::Aerodrome, DistrictKind::RoyalNavyDockyard),
        (DistrictKind::Aqueduct, DistrictKind::Aerodrome),
    ] {
        rules.districts.insert(key, rules.districts[parent].clone());
        rules.unique_content.insert(
            key.as_str().into(),
            UniqueContent {
                constructible: true,
                kind: ContentKind::District,
                civilization: Some("england".into()),
                leader: None,
                replaces: Some(parent.as_str().into()),
            },
        );
    }
    game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
    bank(
        &mut game,
        city,
        Production::District {
            kind: DistrictKind::RoyalNavyDockyard,
            plot: PlotId(66),
            layout: Default::default(),
        },
        117,
    );
    engine::transfer_city(&rules, &mut game, city, NEW).unwrap();
    let site = game.districts.get(district).unwrap();
    assert_eq!(site.kind, DistrictKind::Aqueduct);
    assert_eq!(site.construction_cost, 237);
    assert_eq!(site.construction, ConstructionStatus::Placed);
    assert!(
        matches!(&game.cities.get(city).unwrap().production_bank.investments[0].item,
        Production::District {kind,..} if *kind == DistrictKind::Aqueduct)
    );
    let (mut rules, mut game, city, district) =
        authored_fixture("rome", "rome", DistrictKind::Encampment);
    for (key, parent) in [
        ("stable_alias_one", "stable"),
        ("stable_alias_two", "stable_alias_one"),
    ] {
        rules
            .buildings
            .insert(key.into(), rules.buildings[parent].clone());
        rules.unique_content.insert(
            key.into(),
            UniqueContent {
                constructible: true,
                kind: ContentKind::Building,
                civilization: Some("rome".into()),
                leader: None,
                replaces: Some(parent.into()),
            },
        );
    }
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("stable_alias_one".into());
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("stable_alias_one", true);
    bank(
        &mut game,
        city,
        Production::Repair(RepairTarget::Building {
            district,
            building: "stable_alias_one".into(),
        }),
        19,
    );
    engine::transfer_city(&rules, &mut game, city, NEW).unwrap();
    assert!(
        game.districts
            .get(district)
            .unwrap()
            .buildings
            .is_pillaged("stable_alias_two")
    );
    assert_eq!(
        game.cities.get(city).unwrap().production_bank.investments[0].item,
        Production::Repair(RepairTarget::Building {
            district,
            building: "stable_alias_two".into()
        })
    );
}
fn nelson_activation(
    game: &mut Game,
    owner: PlayerId,
    city: CityId,
    plot: PlotId,
) -> culture::Command {
    let person = game.systems.culture.people.len() as u32;
    game.systems.culture.people.push(culture::Person {
        definition: "horatio_nelson".into(),
        owner,
        charges: 1,
        location: culture::PersonLocation::OnMap {
            plot,
            movement: c6_sim::MovementPoints::from_whole(4),
            embarked: false,
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    culture::Command::Activate {
        person,
        target: culture::Target::City(city),
    }
}
#[test]
fn nested_captured_dockyard_supports_harbor_buildings_and_great_admiral_activation() {
    use c6_sim::{action_space::Availability, district_pricing, query};

    let (mut rules, mut game, city, district) = fixture("rome", "england", DistrictKind::Harbor);
    let plot = game.districts.get(district).unwrap().plot;
    game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    rules.districts.insert(
        DistrictKind::Aerodrome,
        rules.districts[DistrictKind::RoyalNavyDockyard].clone(),
    );
    rules.unique_content.insert(
        DistrictKind::Aerodrome.as_str().into(),
        UniqueContent {
            replaces: Some(DistrictKind::RoyalNavyDockyard.as_str().into()),
            ..rules.unique_content[DistrictKind::RoyalNavyDockyard.as_str()].clone()
        },
    );
    let player = game.players.get_mut(NEW).unwrap();
    player.technologies.insert("celestial_navigation".into());
    player.gold.set_cents(1_000_000);

    engine::transfer_city(&rules, &mut game, city, NEW).unwrap();
    let site = game.districts.get(district).unwrap();
    assert_eq!(site.kind, DistrictKind::Aerodrome);
    assert_eq!(
        district_pricing::family(&rules, site.kind.as_str()),
        Some(DistrictKind::Harbor.as_str())
    );
    let lighthouse = Production::Building("lighthouse".into());
    query::can_produce(&rules, &game, city, &lighthouse).unwrap();
    query::can_purchase(&rules, &game, city, &lighthouse, false).unwrap();
    assert!(engine::grant_building(&rules, &mut game, city, "lighthouse").unwrap());

    let activate = nelson_activation(&mut game, NEW, city, plot);
    game.active_player = NEW;
    let mut simulator = Simulator {
        rules: Arc::new(rules),
        game,
    };
    assert_eq!(
        simulator
            .player_view()
            .unwrap()
            .culture_availability(&activate),
        Some(Availability::Known)
    );
    simulator
        .execute(NEW, Command::System(SystemCommand::Culture(activate)))
        .unwrap();
    let buildings = &simulator.game.districts.get(district).unwrap().buildings;
    assert!(buildings.is_installed("lighthouse"));
    assert!(buildings.is_installed("shipyard"));
}
#[test]
fn replacement_families_prevent_duplicates_and_keep_named_requirements_directional() {
    use c6_sim::query;

    let (mut rules, mut game, city, district) =
        fixture("england", "rome", DistrictKind::RoyalNavyDockyard);
    for (key, parent) in [
        ("port_lighthouse", "lighthouse"),
        ("port_lighthouse_extension", "port_lighthouse"),
        ("sibling_lighthouse", "lighthouse"),
    ] {
        rules
            .buildings
            .insert(key.into(), rules.buildings["lighthouse"].clone());
        rules.unique_content.insert(
            key.into(),
            UniqueContent {
                constructible: true,
                kind: ContentKind::Building,
                civilization: Some("england".into()),
                leader: None,
                replaces: Some(parent.into()),
            },
        );
    }
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("port_lighthouse_extension".into());
    let player = game.players.get_mut(OLD).unwrap();
    player.gold.set_cents(1_000_000);
    player.technologies.insert("celestial_navigation".into());
    rules
        .unique_content
        .get_mut(DistrictKind::Cothon.as_str())
        .unwrap()
        .civilization = Some("england".into());
    let other_coast = PlotId(64);
    game.cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(other_coast);
    let tile = game.board.get_mut(other_coast).unwrap();
    tile.owner = Some(OLD);
    tile.terrain = Terrain::Coast;
    assert_eq!(
        query::can_place_district(&rules, &game, city, other_coast, DistrictKind::Cothon)
            .unwrap_err(),
        "district already present"
    );

    let sibling = Production::Building("sibling_lighthouse".into());
    assert_eq!(
        query::can_produce(&rules, &game, city, &sibling).unwrap_err(),
        "building replacement family already present"
    );
    assert_eq!(
        query::can_purchase(&rules, &game, city, &sibling, false).unwrap_err(),
        "building replacement family already present"
    );
    assert!(!engine::grant_building(&rules, &mut game, city, "sibling_lighthouse").unwrap());

    let shipyard = Production::Building("shipyard".into());
    let definition = rules.buildings.get_mut("shipyard").unwrap();
    definition.requirements = Default::default();
    definition.district = DistrictKind::Cothon;
    assert_eq!(
        query::can_produce(&rules, &game, city, &shipyard).unwrap_err(),
        "building district missing"
    );
    assert_eq!(
        engine::grant_building(&rules, &mut game, city, "shipyard").unwrap_err(),
        "grant requires matching district"
    );

    let definition = rules.buildings.get_mut("shipyard").unwrap();
    definition.district = DistrictKind::Harbor;
    definition.prerequisite_building = Some("sibling_lighthouse".into());
    assert_eq!(
        query::can_produce(&rules, &game, city, &shipyard).unwrap_err(),
        "prerequisite building missing"
    );
    let definition = rules.buildings.get_mut("shipyard").unwrap();
    definition.prerequisite_building = Some("port_lighthouse".into());
    definition.mutually_exclusive_buildings = vec!["port_lighthouse".into()];
    assert_eq!(
        query::can_produce(&rules, &game, city, &shipyard).unwrap_err(),
        "mutually exclusive building already present"
    );
    assert_eq!(
        engine::grant_building(&rules, &mut game, city, "shipyard").unwrap_err(),
        "grant conflicts with existing building"
    );
    let mut sim = Simulator {
        rules: Arc::new(rules.clone()),
        game: game.clone(),
    };
    let plot = sim.game.districts.get(district).unwrap().plot;
    let activate = nelson_activation(&mut sim.game, OLD, city, plot);
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.execute(
            OLD,
            Command::System(SystemCommand::Culture(activate.clone()))
        )
        .is_err()
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);

    rules
        .buildings
        .get_mut("shipyard")
        .unwrap()
        .mutually_exclusive_buildings = vec!["sibling_lighthouse".into()];
    culture::validate(&rules, &sim.game, OLD, &activate).unwrap();
    query::can_produce(&rules, &game, city, &shipyard).unwrap();
    query::can_purchase(&rules, &game, city, &shipyard, false).unwrap();
    assert!(engine::grant_building(&rules, &mut game, city, "shipyard").unwrap());
}
#[test]
fn invalid_replacement_ancestry_rejects_queries_and_city_transfer() {
    use c6_sim::{civilization::is_kind, district_pricing};

    let district_key = DistrictKind::RoyalNavyDockyard;
    let (rules, game, city, _) = fixture("england", "rome", district_key);
    for (parent, error) in [
        ("missing_harbor", "missing district replacement definition"),
        (
            DistrictKind::Cothon.as_str(),
            "incompatible district replacement declaration",
        ),
        (district_key.as_str(), "cyclic district replacement"),
    ] {
        let (mut rules, mut game) = (rules.clone(), game.clone());
        rules.districts.insert(
            DistrictKind::Cothon,
            rules.districts[DistrictKind::Harbor].clone(),
        );
        rules
            .buildings
            .insert("cothon".into(), rules.buildings["lighthouse"].clone());
        rules.unique_content.insert(
            "cothon".into(),
            UniqueContent {
                constructible: true,
                kind: ContentKind::Building,
                civilization: None,
                leader: None,
                replaces: None,
            },
        );
        rules
            .unique_content
            .get_mut(district_key.as_str())
            .unwrap()
            .replaces = Some(parent.into());
        assert_eq!(
            district_pricing::family(&rules, district_key.as_str()),
            None
        );
        assert!(!is_kind(
            &rules,
            ContentKind::District,
            district_key.as_str(),
            district_key.as_str()
        ));
        let before = serde_json::to_value(&game).unwrap();
        let rejected = engine::transfer_city(&rules, &mut game, city, NEW).unwrap_err();
        assert!(rejected.contains(error), "{rejected}");
        assert_eq!(serde_json::to_value(&game).unwrap(), before);
    }
}
#[test]
fn medici_city_slots_follow_bank_grand_bazaar_family_and_preserve_mixed_works() {
    let (rules, mut game, city, district) = fixture("rome", "ottoman", DistrictKind::CommercialHub);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("bank".into());
    game.systems
        .culture
        .people_effects
        .cities
        .entry(city)
        .or_default()
        .insert(culture::CityBonusKind::MediciBankSlots, 2);
    work(
        &mut game,
        city,
        "bank",
        0,
        WorkKind::Art(culture::ArtKind::Sculpture),
    );
    work(&mut game, city, "bank", 1, WorkKind::Writing);
    engine::transfer_city(&rules, &mut game, city, NEW).unwrap();
    for (index, work) in game.systems.culture.works.iter().enumerate() {
        assert_eq!(
            work.location,
            Slot {
                city,
                building: "grand_bazaar".into(),
                index: index as u8
            }
        );
    }
    assert_eq!(
        culture::slots(&game, city)
            .iter()
            .filter(|slot| slot.building == "grand_bazaar")
            .count(),
        2
    );
    assert_eq!(culture::city_yields(&rules, &game, city).culture, 500);
    assert!(culture::validate_state(&game).is_empty());
    engine::transfer_city(&rules, &mut game, city, OLD).unwrap();
    assert!(
        game.systems
            .culture
            .works
            .iter()
            .all(|work| work.location.building() == Some("bank"))
    );
    assert_eq!(culture::city_yields(&rules, &game, city).culture, 500);
}
#[test]
fn reserve_art_keeps_age_lock_and_artifact_fullness_has_explicit_reserve_profile() {
    use c6_sim::action_space::Availability;
    for kind in [
        WorkKind::Art(culture::ArtKind::Landscape),
        WorkKind::Artifact,
    ] {
        let (mut rules, mut game, city, district) =
            fixture("rome", "rome", DistrictKind::TheaterSquare);
        let original = if kind == WorkKind::Artifact {
            "archaeological_museum"
        } else {
            "art_museum"
        };
        rules
            .buildings
            .insert("slotless_museum".into(), rules.buildings[original].clone());
        rules.unique_content.insert(
            "slotless_museum".into(),
            UniqueContent {
                constructible: true,
                kind: ContentKind::Building,
                civilization: Some("rome".into()),
                leader: None,
                replaces: Some(original.into()),
            },
        );
        game.districts
            .get_mut(district)
            .unwrap()
            .buildings
            .install(original.into());
        work(&mut game, city, original, 0, kind);
        game.systems.culture.work_created_turn.insert(0, game.turn);
        assert!(!culture::work_move_allowed(&game, 0));
        engine::transfer_city(&rules, &mut game, city, NEW).unwrap();
        assert_eq!(
            game.systems.culture.works[0].location,
            WorkLocation::Reserve { owner: NEW }
        );
        let to = Slot {
            city: game.players.get(NEW).unwrap().capital.unwrap(),
            building: "palace".into(),
            index: 0,
        };
        let command = culture::Command::MoveWork { work: 0, to };
        game.active_player = NEW;
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let offered = |sim: &Simulator| {
            sim.player_view()
                .unwrap()
                .culture_options(culture::DecisionScope::Work(0))
                .iter()
                .any(|choice| {
                    choice.availability == Availability::Known && choice.command == command
                })
        };
        let allowed = kind == WorkKind::Artifact;
        assert_eq!(culture::work_move_allowed(&sim.game, 0), allowed);
        assert_eq!(
            culture::validate(&sim.rules, &sim.game, NEW, &command).is_ok(),
            allowed
        );
        assert_eq!(offered(&sim), allowed);
        sim.game.turn += 10;
        assert!(culture::work_move_allowed(&sim.game, 0));
        assert!(offered(&sim));
        culture::validate(&sim.rules, &sim.game, NEW, &command).unwrap();
        culture::apply(&sim.rules, &mut sim.game, NEW, command);
        assert_eq!(
            sim.game.systems.culture.work_created_turn[&0],
            sim.game.turn
        );
    }
}
#[test]
fn recipient_view_shows_final_identity_and_preserves_hidden_previous_memories() {
    let (rules, mut game, city, district) = fixture("greece", "rome", DistrictKind::Acropolis);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    assert!(game.players.get(OLD).unwrap().visible.contains(&PlotId(66)));
    let memory = serde_json::to_value(&game.players.get(OLD).unwrap().known_plots).unwrap();
    engine::transfer_city(&rules, &mut game, city, NEW).unwrap();
    assert_eq!(
        serde_json::to_value(&game.players.get(OLD).unwrap().known_plots).unwrap(),
        memory
    );
    assert_eq!(
        game.players.get(OLD).unwrap().known_plots[&PlotId(66)].owner,
        Some(OLD)
    );
    assert_eq!(game.board.get(PlotId(66)).unwrap().owner, Some(NEW));
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    game.active_player = OLD;
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let old_view = sim.player_view().unwrap();
    assert!(!old_view.is_visible(PlotId(66)));
    assert_eq!(old_view.known_plot(PlotId(66)).unwrap().owner, Some(OLD));
    assert!(old_view.owned_district(district).is_none());
    sim.game.active_player = NEW;
    let new_view = sim.player_view().unwrap();
    let seen = new_view.owned_district(district).unwrap();
    assert_eq!(seen.kind, DistrictKind::TheaterSquare);
    assert_eq!(seen.construction_cost, 237);
}
#[test]
fn unsupported_automatic_rebellion_rejects_snapshot_and_end_turn_before_progress() {
    let (mut rules, mut game, city, district) =
        authored_fixture("mongolia", "rome", DistrictKind::Encampment);
    configuration_fixture::repair_state(&mut rules, &mut game, OLD);
    configuration_fixture::repair_state(&mut rules, &mut game, NEW);
    // Round-closing EndTurn checks every prospective rebellion transfer.
    let free = free_cities(&game);
    game.active_player = free;
    // Both map to the Free Cities Stable; preserve the two distinct payments.
    bank(&mut game, city, Production::Building("ordu".into()), 23);
    bank(&mut game, city, Production::Building("stable".into()), 47);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("ordu".into());
    let pressure = add_city(&mut game, NEW, PlotId(64));
    game.cities.get_mut(pressure).unwrap().population = 100;
    game.cities.get_mut(city).unwrap().population = 1;
    game.cities.get_mut(city).unwrap().loyalty = 0;
    assert!(diplomacy::loyalty_change(&rules, &game, city) < 0);
    let error = Simulator::new(Arc::new(rules.clone()), game.clone())
        .err()
        .unwrap();
    assert!(
        format!("{error:?}").contains("unsupported automatic city transfer"),
        "{error:?}"
    );
    // Public Game can be manually edited after construction; checked commands
    // must still reject before loyalty, payments, callbacks, RNG or the turn move.
    let mut simulator = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let before = serde_json::to_value(&simulator.game).unwrap();
    let error = simulator.execute(free, Command::EndTurn).unwrap_err();
    assert!(
        format!("{error:?}").contains("unsupported automatic city transfer"),
        "{error:?}"
    );
    assert_eq!(serde_json::to_value(&simulator.game).unwrap(), before);
}
fn ready_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    use c6_sim::research::ResearchKind;
    for kind in ResearchKind::ALL {
        let player = game.players.get(actor).unwrap();
        let key = kind
            .definitions(rules)
            .keys()
            .find(|key| kind.available(rules, game, player, key))
            .cloned()
            .unwrap();
        let track = if kind == ResearchKind::Technology {
            &mut game.players.get_mut(actor).unwrap().research
        } else {
            &mut game.players.get_mut(actor).unwrap().civic_research
        };
        track.selected = Some(key.into());
    }
    for city in game.players.get(actor).unwrap().cities.clone() {
        c6_sim::production::select(rules, game, city, Production::Unit("warrior".into())).unwrap();
    }
}
#[test]
fn ordinary_nonwrap_without_due_unrest_skips_global_rebellion_preflight() {
    let (mut rules, mut game, city, district) =
        authored_fixture("mongolia", "rome", DistrictKind::Encampment);
    configuration_fixture::repair_state(&mut rules, &mut game, OLD);
    configuration_fixture::repair_state(&mut rules, &mut game, NEW);
    ready_turn(&rules, &mut game, OLD);
    bank(&mut game, city, Production::Building("ordu".into()), 23);
    bank(&mut game, city, Production::Building("stable".into()), 47);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("ordu".into());
    let turn = game.turn;
    let mut simulator = Simulator {
        rules: Arc::new(rules),
        game,
    };
    simulator.execute(OLD, Command::EndTurn).unwrap();
    assert_eq!(simulator.game.turn, turn);
    assert_eq!(simulator.game.active_player, NEW);
    assert_eq!(simulator.game.cities.get(city).unwrap().owner, OLD);
}
fn due_foment_unrest(game: &mut Game, actor: PlayerId, city: CityId) {
    use c6_sim::espionage::{Mission, MissionState, Spy};
    use c6_sim::rng::Rng;

    let target = game.cities.get(city).unwrap();
    let spy = game.units.insert(Unit {
        owner: actor,
        kind: "spy".into(),
        plot: target.plot,
        hp: 100,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(spy);
    game.systems.espionage.spies.insert(
        spy,
        Spy {
            owner: actor,
            level: 0,
            promotions: Default::default(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Default::default(),
            intel: vec![],
            status: MissionState::Active {
                city,
                owner: target.owner,
                mission: Mission::FomentUnrest,
                district: None,
                due: game.turn,
            },
        },
    );
    let seed = (0..1000)
        .find(|&seed| Rng::new(seed).below(216).unwrap() == 215)
        .unwrap();
    game.rng.gameplay = Rng::new(seed);
}

#[test]
fn due_unrest_transfers_on_same_round_incoming_owner_activation() {
    let (mut rules, mut game, city, district) =
        authored_fixture("rome", "mongolia", DistrictKind::Encampment);
    crate::disable_domination(&mut game);
    engine::transfer_city(&rules, &mut game, city, NEW).unwrap();
    let pressure = add_city(&mut game, OLD, PlotId(64));
    game.cities.get_mut(pressure).unwrap().population = 100;
    let target = game.cities.get_mut(city).unwrap();
    target.population = 1;
    target.loyalty = 15;
    configuration_fixture::repair_state(&mut rules, &mut game, OLD);
    configuration_fixture::repair_state(&mut rules, &mut game, NEW);
    ready_turn(&rules, &mut game, OLD);
    ready_turn(&rules, &mut game, NEW);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("ordu".into());
    due_foment_unrest(&mut game, OLD, city);
    let turn = game.turn;
    let mut supported = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let mut unsupported = Simulator {
        rules: supported.rules.clone(),
        game: supported.game.clone(),
    };
    // These commitments collide when both are normalized to Stables.
    bank(
        &mut unsupported.game,
        city,
        Production::Building("ordu".into()),
        23,
    );
    bank(
        &mut unsupported.game,
        city,
        Production::Building("stable".into()),
        47,
    );

    let before = serde_json::to_value(&unsupported.game).unwrap();
    let error = unsupported.execute(OLD, Command::EndTurn).unwrap_err();
    assert!(
        format!("{error:?}").contains("unsupported automatic city transfer"),
        "{error:?}"
    );
    assert_eq!(serde_json::to_value(&unsupported.game).unwrap(), before);

    let report = supported.execute(OLD, Command::EndTurn).unwrap();
    assert!(
        report
            .events
            .iter()
            .any(|event| event.contains("success=true"))
    );
    assert_eq!(supported.game.turn, turn);
    let target = supported.game.cities.get(city).unwrap();
    assert_eq!(
        supported.game.players.get(target.owner).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert_eq!(target.loyalty, 100);
    assert!(
        supported
            .game
            .districts
            .get(district)
            .unwrap()
            .building_operational("stable")
    );
}
#[test]
fn round_wrap_incoming_activation_completes_loyalty_transfer_and_normalization() {
    let (mut rules, mut game, city, district) = fixture("greece", "rome", DistrictKind::Acropolis);
    let pressure = add_city(&mut game, NEW, PlotId(64));
    game.cities.get_mut(pressure).unwrap().population = 100;
    game.cities.get_mut(city).unwrap().population = 1;
    game.cities.get_mut(city).unwrap().loyalty = 30;
    configuration_fixture::repair_state(&mut rules, &mut game, OLD);
    configuration_fixture::repair_state(&mut rules, &mut game, NEW);
    ready_turn(&rules, &mut game, OLD);
    due_foment_unrest(&mut game, NEW, city);
    // The opening City border draws precede the Spy's mission roll.
    game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(27_688);
    let turn = game.turn;
    let mut simulator = Simulator::new(Arc::new(rules), game).unwrap();
    let report = simulator.execute(OLD, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (turn, Some(NEW)));
    assert!(
        report
            .events
            .iter()
            .any(|event| event.contains("success=true")),
        "{:?}",
        report.events
    );
    configuration_fixture::repair(&mut simulator, NEW);
    ready_turn(&simulator.rules, &mut simulator.game, NEW);
    let report = simulator.execute(NEW, Command::EndTurn).unwrap();
    let free = free_cities(&simulator.game);
    assert_eq!((report.round, report.next_player), (turn, Some(free)));
    assert_eq!(simulator.game.cities.get(city).unwrap().owner, OLD);
    simulator.execute(free, Command::EndTurn).unwrap();
    assert_eq!(simulator.game.turn, turn + 1);
    let owner = simulator.game.cities.get(city).unwrap().owner;
    assert_eq!(
        simulator.game.players.get(owner).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert_eq!(
        simulator.game.districts.get(district).unwrap().kind,
        DistrictKind::TheaterSquare
    );
    assert_eq!(
        simulator
            .game
            .districts
            .get(district)
            .unwrap()
            .construction_cost,
        237
    );
}

fn inherited_improvement(game: &mut Game, city: CityId, plot: PlotId, kind: &str, pillaged: bool) {
    let city = game.cities.get_mut(city).unwrap();
    city.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(city.owner);
    tile.improvement = Some(Improvement {
        kind: kind.into(),
        pillaged,
    });
}

#[test]
fn resolving_raze_removes_only_stock_improvements_assigned_to_the_destroyed_city() {
    for stock in [true, false] {
        let (mut rules, mut game, city, _) = if stock {
            fixture("rome", "rome", DistrictKind::Encampment)
        } else {
            authored_fixture("rome", "rome", DistrictKind::Encampment)
        };
        let [mine, mill, nearby_center, nearby_farm] = [53, 67, 62, 64].map(PlotId);
        let nearby = add_city(&mut game, NEW, nearby_center);
        let center = game.cities.get(city).unwrap().plot;
        assert_eq!(game.board.distance(center, nearby_farm), Some(1));

        let from = game
            .board
            .neighbors(center)
            .into_iter()
            .find(|&plot| plot != nearby_farm && game.board.get(plot).unwrap().district.is_none())
            .unwrap();
        game.cities.get_mut(city).unwrap().hp = 1;
        let attacker = game.units.insert(Unit {
            owner: NEW,
            kind: "warrior".into(),
            plot: from,
            hp: 100,
            movement: c6_sim::MovementPoints::from_whole(4),
            attacks_remaining: 1,
            ..Default::default()
        });
        game.players.get_mut(NEW).unwrap().units.push(attacker);
        game.diplomacy.relation_mut(OLD, NEW).at_war = true;
        crate::disable_domination(&mut game);
        game.active_player = NEW;
        game.systems.district_pricing = Default::default();
        configuration_fixture::repair_state(&mut rules, &mut game, OLD);
        configuration_fixture::repair_state(&mut rules, &mut game, NEW);
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        sim.execute(
            NEW,
            Command::Attack {
                attacker,
                target: AttackTarget::City(city),
                mode: AttackMode::Melee,
            },
        )
        .unwrap();

        // Set up the plot assignments after combat, which can claim adjacent land.
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .remove(&nearby_farm);
        inherited_improvement(&mut sim.game, nearby, nearby_farm, "farm", false);
        inherited_improvement(&mut sim.game, city, mine, "mine", true);
        let tile = sim.game.board.get_mut(mine).unwrap();
        tile.hills = true;
        tile.resource = Some("iron".into());
        tile.road = c6_sim::RouteTier::Railroad;
        tile.route_pillaged = true;
        inherited_improvement(&mut sim.game, city, mill, "lumber_mill", false);
        sim.game.board.get_mut(mill).unwrap().feature = Some(Feature::Woods);
        let third_party = free_cities(&sim.game);
        sim.game.systems.improvement_ownership.insert(
            mill,
            ImprovementOwnership {
                kind: "lumber_mill".into(),
                owner: Some(third_party),
                original_builder: Some(third_party),
            },
        );
        assert_eq!(sim.game.improvement_owner(mine), Some(NEW));
        assert_eq!(sim.game.improvement_owner(mill), Some(third_party));

        sim.execute(
            NEW,
            Command::System(SystemCommand::ResolveCapturedCity {
                city,
                disposition: CaptureDisposition::Raze,
            }),
        )
        .unwrap();

        let snapshot = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        for game in [&sim.game, &restored.game] {
            assert!(!game.cities.contains(city));
            for (plot, kind, pillaged) in [(mine, "mine", true), (mill, "lumber_mill", false)] {
                let tile = game.board.get(plot).unwrap();
                assert_eq!(tile.owner, None);
                assert_eq!(
                    tile.improvement,
                    (!stock).then(|| Improvement {
                        kind: kind.into(),
                        pillaged,
                    })
                );
                assert_eq!(
                    game.improvement_owner(plot),
                    (!stock && plot == mill).then_some(third_party)
                );
            }
            assert_eq!(
                game.systems.improvement_ownership.contains_key(&mill),
                !stock
            );
            let tile = game.board.get(mine).unwrap();
            assert_eq!(tile.resource.as_deref(), Some("iron"));
            assert_eq!(tile.road, c6_sim::RouteTier::Railroad);
            assert!(tile.route_is_pillaged());
            assert_eq!(game.board.get(mill).unwrap().feature, Some(Feature::Woods));
            let tile = game.board.get(nearby_farm).unwrap();
            assert_eq!(tile.owner, Some(NEW));
            assert_eq!(tile.improvement.as_ref().unwrap().kind, "farm");
            assert!(
                game.cities
                    .get(nearby)
                    .unwrap()
                    .territory
                    .contains(&nearby_farm)
            );
        }
    }
}

#[test]
fn stock_combat_recreates_owned_improvements_before_restoring_damage() {
    let (mut rules, mut game, city, _) = fixture("inca", "rome", DistrictKind::Encampment);
    let [
        farm,
        mine,
        unique,
        foreign,
        unowned,
        tunnel,
        old_strip,
        foreign_strip,
    ] = [53, 54, 55, 67, 77, 78, 79, 80].map(PlotId);
    for (plot, kind, pillaged) in [
        (farm, "farm", true),
        (mine, "mine", true),
        (unique, "qhapaq_nan", false),
        (foreign, "mine", false),
        (unowned, "farm", false),
        (tunnel, "mountain_tunnel", true),
        (old_strip, "airstrip", true),
        (foreign_strip, "airstrip", false),
    ] {
        inherited_improvement(&mut game, city, plot, kind, pillaged);
    }
    for (plot, kind, owner) in [(foreign, "mine", Some(NEW)), (unowned, "farm", None)] {
        game.systems.improvement_ownership.insert(
            plot,
            ImprovementOwnership {
                kind: kind.into(),
                owner,
                original_builder: Some(NEW),
            },
        );
    }
    game.systems.air.airstrip_owners.insert(foreign_strip, NEW);
    game.systems.air.airstrip_owners.insert(old_strip, OLD);
    game.board.get_mut(tunnel).unwrap().terrain = Terrain::Mountain;
    rules.improvements.get_mut("farm").unwrap().can_pillage = false;
    let mine_tile = game.board.get_mut(mine).unwrap();
    mine_tile.resource = Some("iron".into());
    mine_tile.road = c6_sim::RouteTier::Railroad;
    mine_tile.route_pillaged = true;
    game.board.get_mut(farm).unwrap().resource = Some("wheat".into());
    let center = game.cities.get(city).unwrap().plot;
    game.cities.get_mut(city).unwrap().hp = 1;
    let attacker = game.units.insert(Unit {
        owner: NEW,
        kind: "warrior".into(),
        plot: PlotId(64),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        ..Default::default()
    });
    crate::disable_domination(&mut game);
    game.active_player = NEW;
    game.diplomacy.relation_mut(OLD, NEW).at_war = true;
    configuration_fixture::repair_state(&mut rules, &mut game, NEW);
    let player = game.players.get_mut(NEW).unwrap();
    player.units.push(attacker);
    player.technologies.insert("bronze_working".into());
    for plot in [farm, mine] {
        player
            .known_plots
            .insert(plot, game.board.get(plot).unwrap().clone());
    }
    let resources = player.resources.clone();
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game: serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap(),
    };

    let result = sim
        .execute(
            NEW,
            Command::Attack {
                attacker,
                target: AttackTarget::City(city),
                mode: AttackMode::Melee,
            },
        )
        .unwrap();

    assert_eq!(sim.game.cities.get(city).unwrap().owner, NEW);
    assert_eq!(sim.game.units.get(attacker).unwrap().plot, center);
    for (plot, kind, pillaged) in [
        (farm, "farm", true),
        (mine, "mine", true),
        (tunnel, "mountain_tunnel", false),
        (old_strip, "airstrip", true),
    ] {
        let improvement = sim
            .game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap();
        assert_eq!(improvement.kind, kind);
        assert_eq!(improvement.pillaged, pillaged);
        assert_eq!(sim.game.improvement_owner(plot), Some(NEW));
        assert_eq!(
            sim.game.systems.improvement_ownership[&plot].original_builder,
            Some(NEW)
        );
    }
    for plot in [unique, foreign, unowned, foreign_strip] {
        assert!(sim.game.board.get(plot).unwrap().improvement.is_none());
        assert!(!sim.game.systems.improvement_ownership.contains_key(&plot));
    }
    assert!(
        !sim.game
            .systems
            .air
            .airstrip_owners
            .contains_key(&foreign_strip)
    );
    let tile = sim.game.board.get(mine).unwrap();
    assert_eq!(tile.resource.as_deref(), Some("iron"));
    assert_eq!(tile.road, c6_sim::RouteTier::Railroad);
    assert!(tile.route_is_pillaged());
    assert_eq!(sim.game.players.get(NEW).unwrap().resources, resources);
    let improvement_boosts: Vec<_> = result
        .events
        .iter()
        .filter_map(|event| event.strip_prefix("Research boost: "))
        .filter(|key| matches!(*key, "irrigation" | "wheel" | "iron_working"))
        .collect();
    assert_eq!(improvement_boosts, ["wheel", "iron_working", "irrigation"]);

    let restored: Game = serde_json::from_slice(&serde_json::to_vec(&sim.game).unwrap()).unwrap();
    assert_eq!(
        restored.systems.improvement_ownership,
        sim.game.systems.improvement_ownership
    );
    assert_eq!(restored.improvement_owner(old_strip), Some(NEW));
}

#[test]
fn stock_transfer_recreates_trait_improvement_without_construction_rewards() {
    let (rules, mut game, city, _) = fixture("inca", "inca", DistrictKind::Encampment);
    let plot = PlotId(67);
    inherited_improvement(&mut game, city, plot, "qhapaq_nan", false);
    let score = game.players.get(NEW).unwrap().era_score;
    assert!(
        !game
            .players
            .get(NEW)
            .unwrap()
            .civics
            .contains("foreign_trade")
    );

    engine::transfer_city(&rules, &mut game, city, NEW).unwrap();

    assert_eq!(
        game.board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .kind,
        "qhapaq_nan"
    );
    assert_eq!(game.improvement_owner(plot), Some(NEW));
    assert_eq!(
        game.systems.improvement_ownership[&plot].original_builder,
        Some(NEW)
    );
    assert_eq!(game.players.get(NEW).unwrap().era_score, score);
    assert_eq!(game.board.get(plot).unwrap().road, c6_sim::RouteTier::None);
}

#[test]
fn stock_transfer_uses_improvement_allowance_from_another_recipient_city() {
    let (rules, mut game, city, _) = fixture("rome", "rome", DistrictKind::Encampment);
    let other = game.players.get(NEW).unwrap().capital.unwrap();
    let [fishery, park] = [67, 68].map(PlotId);
    inherited_improvement(&mut game, city, fishery, "fishery", false);
    inherited_improvement(&mut game, city, park, "city_park", false);
    game.board.get_mut(fishery).unwrap().terrain = Terrain::Coast;
    let mut liang = Governor {
        kind: "liang".into(),
        city: Some(other),
        established_turn: game.turn,
        ..Default::default()
    };
    liang
        .promotions
        .insert_id(diplomacy::Promotion::Aquaculture);
    game.players.get_mut(NEW).unwrap().governors.push(liang);
    game.cities.get_mut(other).unwrap().governor = Some("liang".into());

    engine::transfer_city(&rules, &mut game, city, NEW).unwrap();

    assert_eq!(game.improvement_owner(fishery), Some(NEW));
    assert!(game.board.get(park).unwrap().improvement.is_none());
}
