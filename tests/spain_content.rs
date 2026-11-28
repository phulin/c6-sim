//! Independent public-documentation profile, not native Civ VI parity.
use c6_sim::model::CivilizationKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/owner_activation.rs"]
mod owner_activation;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::action_space::resolves;
use c6_sim::{
    MovementPoints,
    civilization::{self, Ability, traits::Trait},
    engine::{AttackMode, AttackTarget, Command, Simulator},
    geography::ContinentId,
    hex::Board,
    ids::*,
    model::*,
    production::ConstructionStatus,
    query, religion,
    rules::{ImprovementEffect, Ruleset},
    setup::{self, GameConfig},
    systems::SystemCommand,
    tactics::{self, Formation},
    trade::{self, TradeRoute},
    yields::Yields,
};
use std::sync::Arc;
const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);

fn scenario() -> (Ruleset, Game, [CityId; 3]) {
    let r = Ruleset::stock();
    let mut g = setup::new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.board = Board::new(12, 8, false, Plot::default());
    g.units = Default::default();
    g.systems.geography.unit_gifts.clear();
    g.systems.geography.fjord_visits.clear();
    g.systems.geography.continents = g.board.ids().map(|id| (id, ContinentId(0))).collect();
    g.systems.geography.knowledge.clear();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.cities.clear();
        p.civilization = None;
        p.leader = None;
        p.capital = None;
        p.capital_identity = None;
        p.visible = g.board.ids().collect();
        p.discovered = g.board.ids().collect();
        p.known_plots = g
            .board
            .ids()
            .map(|id| (id, g.board.get(id).unwrap().clone()))
            .collect();
        p.gold.set_cents(1_000_000);
    }
    g.players.get_mut(A).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Spain));
    let cities = [(A, PlotId(13)), (A, PlotId(57)), (B, PlotId(61))]
        .map(|(owner, plot)| add_city(&mut g, owner, plot));
    (r, g, cities)
}

fn add_city(g: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let city = g.cities.insert(City {
        owner,
        founder: owner,
        plot,
        hp: 200,
        population: 6,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    let district = g.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(district);
    let t = g.board.get_mut(plot).unwrap();
    t.city = Some(city);
    t.district = Some(district);
    t.owner = Some(owner);
    let p = g.players.get_mut(owner).unwrap();
    p.cities.push(city);
    if p.capital.is_none() {
        p.capital = Some(city);
        p.capital_identity = Some(c6_sim::capital::CapitalIdentity {
            first_founded_plot: plot,
            domination_city: city,
        });
    }
    city
}

fn add_rival_capital(g: &mut Game) -> CityId {
    // Preserve a rival original capital so capturing the target does not end the game.
    g.players.get_mut(B).unwrap().capital = None;
    add_city(g, B, PlotId(89))
}
fn unit(g: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = g.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(4),
        attacks_remaining: 1,
        charges: 3,
        ..Default::default()
    });
    g.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn mission(g: &mut Game, city: CityId, plot: PlotId, kind: ImprovementKind) {
    let owner = g.cities.get(city).unwrap().owner;
    g.cities.get_mut(city).unwrap().territory.insert(plot);
    let tile = g.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.improvement = Some(Improvement {
        kind,
        pillaged: false,
    });
}
fn delta(r: &Ruleset, g: &Game, plot: PlotId) -> Yields {
    let mut bare = g.clone();
    bare.board.get_mut(plot).unwrap().improvement = None;
    query::tile_yields(r, g, plot) - query::tile_yields(r, &bare, plot)
}
fn faith(g: &mut Game, city: CityId, faith: ReligionId) {
    let c = g.cities.get_mut(city).unwrap();
    c.religious_pressure = [(faith, 10_000)].into();
    religion::recompute_followers(c);
}
fn religion(g: &mut Game, name: &str) -> ReligionId {
    g.world.religions.insert(Religion {
        founder: A,
        name: name.into(),
        ..Default::default()
    })
}
fn capture(s: &mut Simulator, attacker: UnitId, city: CityId) {
    s.execute(
        A,
        Command::Attack {
            mode: AttackMode::Melee,
            attacker,
            target: AttackTarget::City(city),
        },
    )
    .unwrap();
}

#[test]
fn treasure_fleet_final_routes_baseline_tripled_domestic_and_international() {
    for foreign in [false, true] {
        for cross in [false, true] {
            let (r, mut g, c) = scenario();
            let destination = if foreign { c[2] } else { c[1] };
            if cross {
                g.systems
                    .geography
                    .continents
                    .insert(g.cities.get(destination).unwrap().plot, ContinentId(1));
            }
            let trader = unit(&mut g, A, UnitKind::Trader, PlotId(13));
            let route = TradeRoute {
                owner: A,
                origin: c[0],
                destination,
                trader,
                path: vec![],
                path_domains: vec![],
                path_index: 0,
                returning: false,
                elapsed_turns: 0,
                started_turn: None,
            };
            let with = trade::route_yields(&r, &g, &route);
            let capacity = query::trade_capacity(&r, &g, A);
            let mut neutral = r.clone();
            neutral
                .civilizations
                .get_mut(CivilizationKind::Spain)
                .unwrap()
                .abilities
                .clear();
            let without = trade::route_yields(&neutral, &g, &route);
            let m = if cross { 3 } else { 1 };
            assert_eq!(
                with - without,
                Yields {
                    production: 100 * m,
                    gold: 300 * m,
                    faith: 200 * m,
                    ..Yields::ZERO
                }
            );
            assert_eq!(capacity, query::trade_capacity(&neutral, &g, A));
            // No extra route capacity is advertised by Treasure Fleet.
            g.systems
                .geography
                .continents
                .remove(&g.cities.get(destination).unwrap().plot);
            assert_eq!(
                (trade::route_yields(&r, &g, &route) - trade::route_yields(&neutral, &g, &route))
                    .gold,
                300
            );
        }
    }
}
#[test]
fn mission_yields_research_and_district_replacements_use_installed_definition() {
    let (mut r, mut g, c) = scenario();
    let plot = PlotId(56);
    mission(&mut g, c[1], plot, ImprovementKind::Mission);
    assert_eq!(
        delta(&r, &g, plot),
        Yields {
            faith: 200,
            ..Yields::ZERO
        }
    );
    g.systems.geography.continents.insert(plot, ContinentId(1));
    assert_eq!(
        delta(&r, &g, plot),
        Yields {
            food: 100,
            production: 100,
            faith: 400,
            ..Yields::ZERO
        }
    );
    for (kind, neighbor) in [
        (DistrictKind::Seowon, PlotId(55)),
        (DistrictKind::Lavra, PlotId(44)),
        (DistrictKind::Campus, PlotId(68)),
    ] {
        assert!(g.board.neighbors(plot).contains(&neighbor));
        let district = g.districts.insert(District {
            city: if kind == DistrictKind::Campus {
                c[0]
            } else {
                c[1]
            },
            kind: kind.into(),
            plot: neighbor,
            ..Default::default()
        });
        g.board.get_mut(neighbor).unwrap().district = Some(district);
    }
    assert_eq!(delta(&r, &g, plot).science, 300);
    g.players
        .get_mut(A)
        .unwrap()
        .civics
        .insert(CivicId::CulturalHeritage);
    assert_eq!(delta(&r, &g, plot).science, 500);
    let d = g.board.get(PlotId(55)).unwrap().district.unwrap();
    g.districts.get_mut(d).unwrap().pillaged = true;
    assert_eq!(delta(&r, &g, plot).science, 400);
    g.districts.get_mut(d).unwrap().pillaged = false;
    g.districts.get_mut(d).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(delta(&r, &g, plot).science, 400);
    // No runtime content-key dispatch: scale and rename, remove original definition.
    let mut custom = r.improvements.remove(ImprovementKind::Mission).unwrap();
    custom.effects = vec![ImprovementEffect::CivicYields {
        civic: CivicId::CulturalHeritage,
        yields: Yields {
            science: 750,
            ..Yields::ZERO
        },
    }];
    custom.adjacency_effects.clear();
    r.improvements.insert(ImprovementKind::Fort, custom);
    g.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .kind = ImprovementKind::Fort;
    assert_eq!(
        delta(&r, &g, plot),
        Yields {
            faith: 200,
            science: 750,
            ..Yields::ZERO
        }
    );
    r.improvements
        .get_mut(ImprovementKind::Fort)
        .unwrap()
        .effects
        .clear();
    assert_eq!(delta(&r, &g, plot).science, 0);
    g.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(delta(&r, &g, plot), Yields::ZERO);
}
#[test]
fn mission_current_capital_yields_original_capital_loyalty_and_captured_owner() {
    let (r, mut g, c) = scenario();
    let plot = PlotId(56);
    g.systems.geography.continents.insert(plot, ContinentId(1));
    g.systems
        .geography
        .continents
        .insert(PlotId(57), ContinentId(1));
    mission(&mut g, c[1], plot, ImprovementKind::Mission);
    mission(&mut g, c[1], PlotId(58), ImprovementKind::Mission);
    assert_eq!(civilization::complete::loyalty(&r, &g, c[1]), 2);
    assert_eq!(delta(&r, &g, plot).food, 100);
    g.players.get_mut(A).unwrap().capital = Some(c[1]);
    assert_eq!(delta(&r, &g, plot).food, 0);
    assert_eq!(civilization::complete::loyalty(&r, &g, c[1]), 2);
    for p in [plot, PlotId(58)] {
        g.board
            .get_mut(p)
            .unwrap()
            .improvement
            .as_mut()
            .unwrap()
            .pillaged = true;
    }
    assert_eq!(civilization::complete::loyalty(&r, &g, c[1]), 0);
    g.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = false;
    let mut roman_recipient = g.clone();
    roman_recipient.players.get_mut(B).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Rome));
    c6_sim::engine::transfer_city(&r, &mut roman_recipient, c[1], B).unwrap();
    let tile = roman_recipient.board.get(plot).unwrap();
    assert!(tile.improvement.is_none());

    // A Spanish recipient keeps the Mission and applies its own capital and research.
    g.players.get_mut(B).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Spain));
    c6_sim::engine::transfer_city(&r, &mut g, c[1], B).unwrap();
    assert_eq!(g.improvement_owner(plot), Some(B));
    g.players
        .get_mut(B)
        .unwrap()
        .civics
        .insert(CivicId::CulturalHeritage);
    assert_eq!(
        delta(&r, &g, plot),
        Yields {
            food: 100,
            production: 100,
            faith: 400,
            science: 200,
            ..Yields::ZERO
        }
    );
    assert_eq!(civilization::complete::loyalty(&r, &g, c[1]), 2);
    g.board.get_mut(plot).unwrap().owner = Some(A);
    assert_eq!(civilization::complete::loyalty(&r, &g, c[1]), 0);
}
#[test]
fn mission_commands_education_unlock_and_features_rejected_transactionally() {
    for feature in [
        None,
        Some(Feature::Woods),
        Some(Feature::Rainforest),
        Some(Feature::Marsh),
        Some(Feature::Floodplains),
    ] {
        let (r, mut g, c) = scenario();
        let plot = PlotId(56);
        mission(&mut g, c[1], plot, ImprovementKind::Mission);
        g.board.get_mut(plot).unwrap().improvement = None;
        g.board.get_mut(plot).unwrap().feature = feature;
        let builder = unit(&mut g, A, UnitKind::Builder, plot);
        g.players
            .get_mut(A)
            .unwrap()
            .civics
            .insert(CivicId::Exploration);
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        configuration_fixture::repair(&mut s, A);
        let command = Command::ImproveTile {
            builder,
            plot,
            improvement: ImprovementKind::Mission,
        };
        assert!(s.validate(A, &command).is_err());
        s.game
            .players
            .get_mut(A)
            .unwrap()
            .technologies
            .insert(TechnologyId::Education);
        if feature.is_none() {
            let rng = serde_json::to_value(&s.game.rng).unwrap();
            s.execute(A, command).unwrap();
            assert_eq!(s.game.units.get(builder).unwrap().charges, 2);
            assert_eq!(serde_json::to_value(&s.game.rng).unwrap(), rng);
            assert_eq!(
                s.game
                    .board
                    .get(plot)
                    .unwrap()
                    .improvement
                    .as_ref()
                    .unwrap()
                    .kind,
                ImprovementKind::Mission
            );
        } else {
            let before = s.snapshot_json().unwrap();
            assert!(s.execute(A, command).is_err());
            assert_eq!(s.snapshot_json().unwrap(), before);
        }
    }
}

#[test]
fn conquistador_support_uses_live_definition_distance_owner_and_not_faith() {
    for distance in [0, 1, 2] {
        for owner in [A, B] {
            for has_faith in [false, true] {
                let (mut r, mut g, _) = scenario();
                let plot = PlotId(40);
                let id = unit(&mut g, A, UnitKind::Conquistador, plot);
                let source_plot = g
                    .board
                    .ids()
                    .find(|p| g.board.distance(plot, *p) == Some(distance))
                    .unwrap();
                let source = unit(&mut g, owner, UnitKind::Guru, source_plot);
                if has_faith {
                    let faith = religion(&mut g, "Foreign unit faith");
                    g.units.get_mut(source).unwrap().religion = Some(faith);
                }
                let expected = if owner == A && distance <= 1 { 10 } else { 0 };
                assert_eq!(
                    civilization::complete::strength(&r, &g, id, None, true, PlotId(41)),
                    expected
                );
                assert_eq!(
                    civilization::complete::strength(&r, &g, id, None, false, plot),
                    expected
                );
                let rng = serde_json::to_value(&g.rng).unwrap();
                let mut renamed = r.units.remove(UnitKind::Conquistador).unwrap();
                renamed
                    .religious_support_strength
                    .as_mut()
                    .unwrap()
                    .strength = 17;
                r.units.insert(UnitKind::Redcoat, renamed);
                g.units.get_mut(id).unwrap().kind = UnitKind::Redcoat;
                assert_eq!(
                    civilization::complete::strength(&r, &g, id, None, true, PlotId(41)),
                    if expected > 0 { 17 } else { 0 }
                );
                r.units
                    .get_mut(UnitKind::Redcoat)
                    .unwrap()
                    .religious_support_strength = None;
                assert_eq!(
                    civilization::complete::strength(&r, &g, id, None, true, PlotId(41)),
                    0
                );
                assert_eq!(serde_json::to_value(&g.rng).unwrap(), rng);
            }
        }
    }
}
#[test]
fn conquest_converts_current_empire_majority_not_founded_or_unit_faith() {
    for adjacent in [false, true] {
        for faith_mode in [0, 1, 2] {
            let (r, mut g, c) = scenario();
            let founded = religion(&mut g, "Founded");
            let majority = religion(&mut g, "Current majority");
            let unit_faith = religion(&mut g, "Unit faith");
            let enemy = religion(&mut g, "Enemy");
            g.players.get_mut(A).unwrap().religion = Some(founded);
            if faith_mode == 0 {
                faith(&mut g, c[0], majority);
                faith(&mut g, c[1], majority);
            }
            if faith_mode == 1 {
                faith(&mut g, c[0], majority);
                faith(&mut g, c[1], founded);
            }
            if faith_mode == 2 {
                faith(&mut g, c[0], majority);
                g.cities.get_mut(c[1]).unwrap().religious_pressure.clear();
                g.cities.get_mut(c[1]).unwrap().religion_followers.clear();
            }
            faith(&mut g, c[2], enemy);
            let target = g.cities.get(c[2]).unwrap().plot;
            let from = g.board.neighbors(target)[0];
            let attacker = unit(
                &mut g,
                A,
                if adjacent {
                    UnitKind::LineInfantry
                } else {
                    UnitKind::Conquistador
                },
                from,
            );
            let witness_plot = g.board.neighbors(target)[1];
            let witness = if adjacent {
                unit(&mut g, A, UnitKind::Conquistador, witness_plot)
            } else {
                attacker
            };
            g.units.get_mut(witness).unwrap().religion = Some(unit_faith);
            g.cities.get_mut(c[2]).unwrap().hp = 1;
            g.diplomacy.relation_mut(A, B).at_war = true;
            let mut s = Simulator {
                rules: Arc::new(r),
                game: g,
            };
            capture(&mut s, attacker, c[2]);
            assert_eq!(s.game.cities.get(c[2]).unwrap().owner, A);
            assert_eq!(
                religion::majority(s.game.cities.get(c[2]).unwrap()),
                if faith_mode == 0 {
                    Some(majority)
                } else {
                    None
                }
            );
            assert_eq!(
                s.game.units.get(witness).unwrap().religion,
                Some(unit_faith)
            );
            assert!(s.game.systems.pending_captures.contains_key(&c[2]));
        }
    }
}
#[test]
fn transfer_conversion_uses_the_nearby_capability_regardless_of_ownership() {
    for (capable, owner, distance) in [(true, A, 1), (false, A, 1), (true, B, 1), (true, A, 2)] {
        let (mut r, mut g, c) = scenario();
        let faith_id = religion(&mut g, "Current");
        faith(&mut g, c[0], faith_id);
        faith(&mut g, c[1], faith_id);
        let target = g.cities.get(c[2]).unwrap().plot;
        let from = g.board.neighbors(target)[0];
        let attacker = unit(&mut g, A, UnitKind::LineInfantry, from);
        let mut custom = r.units[UnitKind::Conquistador].clone();
        custom.converts_captured_city = capable;
        custom.religious_support_strength = None;
        r.units.insert(UnitKind::Infantry, custom);
        let witness_plot = g
            .board
            .ids()
            .find(|p| *p != from && g.board.distance(*p, target) == Some(distance))
            .unwrap();
        unit(&mut g, owner, UnitKind::Infantry, witness_plot);
        g.cities.get_mut(c[2]).unwrap().hp = 1;
        g.diplomacy.relation_mut(A, B).at_war = true;
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        capture(&mut s, attacker, c[2]);
        assert_eq!(
            religion::majority(s.game.cities.get(c[2]).unwrap()),
            if capable && distance == 1 {
                Some(faith_id)
            } else {
                None
            }
        );
    }
    let (r, mut g, c) = scenario();
    let faith_id = religion(&mut g, "Current");
    faith(&mut g, c[0], faith_id);
    faith(&mut g, c[1], faith_id);
    let original_faith = religion(&mut g, "Original");
    faith(&mut g, c[2], original_faith);
    let third = g.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Player::default()
    });
    let target = g.cities.get(c[2]).unwrap().plot;
    let neighbor = g.board.neighbors(target)[0];
    unit(&mut g, third, UnitKind::Conquistador, neighbor);
    c6_sim::engine::transfer_city(&r, &mut g, c[2], A).unwrap();
    let received = g.cities.get(c[2]).unwrap();
    assert_eq!(religion::majority(received), Some(faith_id));
    assert_eq!(received.religious_pressure[&original_faith], 10_000);
    assert_eq!(received.religious_pressure[&faith_id], 20_602);
    assert!(!received.religious_pressure_subunits.contains_key(&faith_id));
}
#[test]
fn treasure_fleet_formation_commands_enable_fleet_and_armada_at_mercantilism() {
    for civic in [None, Some(CivicId::Mercantilism)] {
        let (r, mut g, _) = scenario();
        let plot = PlotId(40);
        let neighbors = g.board.neighbors(plot);
        let [a, b, c] = [plot, neighbors[0], neighbors[1]].map(|plot| {
            g.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
            unit(&mut g, A, UnitKind::Galley, plot)
        });
        if let Some(civic) = civic {
            g.players.get_mut(A).unwrap().civics.insert(civic);
        }
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        configuration_fixture::repair(&mut s, A);
        let cmd = Command::System(SystemCommand::Tactics(tactics::Command::FormFormation {
            unit: a,
            other: b,
        }));
        if civic.is_none() {
            assert!(s.execute(A, cmd).is_err());
            continue;
        }
        s.execute(A, cmd).unwrap();
        assert_eq!(tactics::formation(&s.game, a), 2);
        s.game.units.get_mut(a).unwrap().movement = MovementPoints::from_whole(2);
        s.execute(
            A,
            Command::System(SystemCommand::Tactics(tactics::Command::FormFormation {
                unit: a,
                other: c,
            })),
        )
        .unwrap();
        assert_eq!(
            tactics::formation(&s.game, a),
            Formation::ArmyOrArmada.size()
        );
        assert!(!s.game.units.contains(b));
        assert!(!s.game.units.contains(c));
    }
}

#[test]
fn colonial_capture_builders_repeat_and_defer_through_shared_grant_path() {
    let (r, mut g, c) = scenario();
    add_rival_capital(&mut g);
    let target = g.cities.get(c[2]).unwrap().plot;
    g.systems
        .geography
        .continents
        .insert(target, ContinentId(1));
    g.systems
        .geography
        .city_home_continents
        .insert(A, Some(ContinentId(0)));
    let neighbors = g.board.neighbors(target);
    let from = neighbors[0];
    let attacker = unit(&mut g, A, UnitKind::Conquistador, from);
    let blocker = unit(&mut g, A, UnitKind::Builder, target);
    // Stock city placement can claim adjacent tiles on transfer. Block the
    // civilian slot across that ring as well as at the City Center.
    for plot in neighbors {
        unit(&mut g, A, UnitKind::Settler, plot);
    }
    g.cities.get_mut(c[2]).unwrap().hp = 1;
    g.diplomacy.relation_mut(A, B).at_war = true;
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    capture(&mut s, attacker, c[2]);
    let pending = c6_sim::ordinary_content::pending_unit_grants(&s.game, A);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].remaining, 1);
    assert_eq!(pending[0].city, c[2]);
    // Disposition is an external decision and must not replay the grant.
    s.execute(
        A,
        Command::System(SystemCommand::ResolveCapturedCity {
            city: c[2],
            disposition: c6_sim::systems::CaptureDisposition::Keep,
        }),
    )
    .unwrap();
    assert_eq!(
        c6_sim::ordinary_content::pending_unit_grants(&s.game, A).len(),
        1
    );
    // Open a deployment tile and retry with the normal activation callback.
    s.execute(A, Command::DisbandUnit { unit: blocker })
        .unwrap();
    c6_sim::ordinary_content::on_event(
        &s.rules,
        &mut s.game,
        &c6_sim::engine::GameEvent::TurnStarted { actor: A },
    );
    assert!(c6_sim::ordinary_content::pending_unit_grants(&s.game, A).is_empty());
    assert_eq!(
        s.game
            .units
            .iter()
            .filter(|(_, u)| u.owner == A && u.kind == UnitKind::Builder)
            .count(),
        1
    );
    assert!(s.game.players.get(B).unwrap().alive);
    c6_sim::engine::transfer_city(&s.rules, &mut s.game, c[2], B).unwrap();
    s.game.units.get_mut(attacker).unwrap().plot = from;
    s.game.units.get_mut(attacker).unwrap().movement = MovementPoints::from_whole(2);
    s.game.units.get_mut(attacker).unwrap().attacks_remaining = 1;
    s.game.cities.get_mut(c[2]).unwrap().hp = 1;
    capture(&mut s, attacker, c[2]);
    assert_eq!(
        c6_sim::ordinary_content::pending_unit_grants(&s.game, A)
            .iter()
            .map(|p| p.remaining)
            .sum::<u32>(),
        1
    );
}
#[test]
fn colonial_district_production_uses_original_capital_current_owner_and_known_continents() {
    let (mut r, mut g, c) = scenario();
    let item = Production::District {
        kind: DistrictKind::Campus,
        plot: PlotId(56),
        layout: Default::default(),
    };
    assert_eq!(
        civilization::complete::production_percent(&r, &g, c[1], &item),
        0
    );
    g.systems
        .geography
        .continents
        .insert(PlotId(57), ContinentId(1));
    assert_eq!(
        civilization::complete::production_percent(&r, &g, c[1], &item),
        25
    );
    g.players.get_mut(A).unwrap().capital = Some(c[1]);
    assert_eq!(
        civilization::complete::production_percent(&r, &g, c[1], &item),
        25
    );
    assert_eq!(
        civilization::complete::production_percent(
            &r,
            &g,
            c[1],
            &Production::Building(c6_sim::model::BuildingKind::Monument)
        ),
        0
    );
    g.systems.geography.continents.remove(&PlotId(57));
    assert_eq!(
        civilization::complete::production_percent(&r, &g, c[1], &item),
        0
    );
    g.systems
        .geography
        .continents
        .insert(PlotId(57), ContinentId(1));
    r.civilizations
        .get_mut(CivilizationKind::Spain)
        .unwrap()
        .abilities
        .retain(|a| !matches!(a, Ability::Rule(Trait::TreasureFleet)));
    assert_eq!(
        civilization::complete::production_percent(&r, &g, c[1], &item),
        0
    );
}

#[test]
fn founding_colony_commands_grant_builder_and_stack_ancestral_hall() {
    for (cross, hall) in [(false, false), (true, false), (true, true)] {
        let (r, mut g, c) = scenario();
        let plot = PlotId(17);
        assert_eq!(g.board.neighbors(plot).len(), 6);
        let from = g.cities.get(c[0]).unwrap().plot;
        assert!(g.board.distance(plot, from).unwrap() >= 4);
        if cross {
            g.systems.geography.continents.insert(plot, ContinentId(1));
        }
        if hall {
            let plaza_plot = PlotId(14);
            let d = g.districts.insert(District {
                city: c[0],
                kind: DistrictKind::GovernmentPlaza,
                plot: plaza_plot,
                buildings: [c6_sim::model::BuildingKind::AncestralHall].into(),
                ..Default::default()
            });
            g.cities.get_mut(c[0]).unwrap().districts.push(d);
            g.board.get_mut(plaza_plot).unwrap().district = Some(d);
            g.board.get_mut(plaza_plot).unwrap().owner = Some(A);
            g.cities.get_mut(c[0]).unwrap().territory.insert(plaza_plot);
        }
        let settler = unit(&mut g, A, UnitKind::Settler, plot);
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        let rng = s.game.rng.clone();
        s.execute(
            A,
            Command::FoundCity {
                settler,
                name: "Colony".into(),
            },
        )
        .unwrap();
        assert!(!s.game.units.contains(settler));
        let colony = s.game.board.get(plot).unwrap().city.unwrap();
        assert_eq!(s.game.cities.get(colony).unwrap().founder, A);
        let actual = s
            .game
            .units
            .iter()
            .filter(|(_, u)| u.owner == A && u.kind == UnitKind::Builder)
            .count()
            + c6_sim::ordinary_content::pending_unit_grants(&s.game, A)
                .iter()
                .map(|p| p.remaining as usize)
                .sum::<usize>();
        assert_eq!(actual, usize::from(cross) + usize::from(hall));
        assert_eq!(s.game.rng, rng);
    }
}

#[test]
fn mission_definition_pillage_scales_and_credits_faith_during_anarchy() {
    for anarchy in [false, true] {
        for (renamed, amount, raid) in [(false, 25, false), (true, 40, false), (true, 40, true)] {
            let (mut r, mut g, c) = scenario();
            let plot = PlotId(60);
            let kind = if renamed {
                ImprovementKind::TradingDome
            } else {
                ImprovementKind::Mission
            };
            if renamed {
                let mut d = r.improvements.remove(ImprovementKind::Mission).unwrap();
                d.pillage_reward = Some(tactics::Plunder::Faith(amount));
                r.improvements.insert(kind, d);
            }
            mission(&mut g, c[2], plot, kind);
            let id = unit(&mut g, A, UnitKind::Conquistador, plot);
            g.diplomacy.relation_mut(A, B).at_war = true;
            let p = g.players.get_mut(A).unwrap();
            if raid {
                p.civics.insert(CivicId::MilitaryTraining);
                p.government = Some(GovernmentKind::Autocracy);
                p.government_history = c6_sim::government::initial_history(p.government);
                p.last_adopted_government_by_tier =
                    c6_sim::government::initial_tier_history(&r, p.government);
                p.policies.clear();
                p.policies.insert(PolicyKind::Raid);
            }
            if anarchy {
                p.government_phase = c6_sim::government::GovernmentPhase::Anarchy {
                    remaining_owner_settlements: 1,
                };
                p.policies.clear();
            }
            let expected = tactics::scaled_pillage_amount(&r, &g, A, amount);
            let before = g.players.get(A).unwrap().faith.hundredths();
            let rng = g.rng.clone();
            let mut s = Simulator {
                rules: Arc::new(r),
                game: g,
            };
            if raid && !anarchy {
                // Preserve the pillage research-scaling denominator: these two currently
                // eligible stock Military cards are the maximum feasible Autocracy loadout.
                s.execute(
                    A,
                    Command::SetPolicies {
                        policies: vec![PolicyKind::Raid, PolicyKind::Veterancy],
                    },
                )
                .unwrap();
            }
            s.execute(
                A,
                Command::System(SystemCommand::Tactics(tactics::Command::Pillage {
                    unit: id,
                    target: tactics::PillageTarget::Improvement,
                })),
            )
            .unwrap();
            assert!(
                s.game
                    .board
                    .get(plot)
                    .unwrap()
                    .improvement
                    .as_ref()
                    .unwrap()
                    .pillaged
            );
            assert_eq!(
                s.game.players.get(A).unwrap().faith.hundredths() - before,
                expected
            );
            assert_eq!(s.game.rng, rng);
            let mut removed = (*s.rules).clone();
            removed.improvements.get_mut(kind).unwrap().pillage_reward = None;
            assert!(
                tactics::pillage_reward(
                    &removed,
                    &s.game,
                    A,
                    tactics::PillageSource::Improvement(kind)
                )
                .is_none()
            );
        }
    }
}

#[test]
fn capture_conversion_historic_moment_and_source_specific_diplomacy() {
    for holy in [false, true] {
        let (r, mut g, c) = scenario();
        let own = religion(&mut g, "Own");
        let enemy = g.world.religions.insert(Religion {
            founder: B,
            name: "Enemy".into(),
            holy_city: holy.then_some(c[2]),
            ..Default::default()
        });
        g.players.get_mut(A).unwrap().religion = Some(own);
        g.players.get_mut(B).unwrap().religion = Some(enemy);
        faith(&mut g, c[0], own);
        faith(&mut g, c[1], own);
        faith(&mut g, c[2], enemy);
        let target = g.cities.get(c[2]).unwrap().plot;
        let from = g.board.neighbors(target)[0];
        let attacker = unit(&mut g, A, UnitKind::Conquistador, from);
        g.cities.get_mut(c[2]).unwrap().hp = 1;
        g.diplomacy.relation_mut(A, B).at_war = true;
        g.systems
            .diplomacy
            .promises
            .push(c6_sim::diplomacy::Promise {
                by: A,
                to: B,
                kind: c6_sim::diplomacy::PromiseKind::StopConverting,
                requested: 0,
                source_occurrence: 1,
                expires: 100,
                accepted: Some(true),
                accepted_turn: Some(0),
                broken: None,
                offenses: 0,
                refunded: false,
            });
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        let mut neutral = (*s.rules).clone();
        neutral
            .units
            .get_mut(UnitKind::Conquistador)
            .unwrap()
            .converts_captured_city = false;
        let mut control = Simulator {
            rules: Arc::new(neutral),
            game: s.game.clone(),
        };
        capture(&mut control, attacker, c[2]);
        capture(&mut s, attacker, c[2]);
        assert_eq!(
            s.game.players.get(A).unwrap().era_score
                - control.game.players.get(A).unwrap().era_score,
            if holy { 7 } else { 3 }
        );
        assert!(
            s.game.systems.environment.historic_moments[&A]
                .contains(&format!("religion-conversion-war:{}", c[2].0))
        );
        assert!(s.game.systems.diplomacy.conversions.is_empty());
        assert_eq!(
            serde_json::to_value(&s.game.systems.diplomacy.promises).unwrap(),
            serde_json::to_value(&control.game.systems.diplomacy.promises).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&s.game.diplomacy).unwrap(),
            serde_json::to_value(&control.game.diplomacy).unwrap()
        );
        assert!(s.game.systems.diplomacy.promises[0].broken.is_none());
        assert!(
            !s.game
                .systems
                .congress
                .opportunities
                .iter()
                .any(|o| matches!(o.kind, c6_sim::congress::EmergencyKind::Religious { .. }))
        );
        assert_eq!(s.game.rng, control.game.rng);
    }
}

#[test]
fn foreign_founded_majority_capture_credits_actual_converter_fez_once() {
    let (r, mut g, c) = scenario();
    let faith_id = g.world.religions.insert(Religion {
        founder: B,
        name: "Foreign founded faith".into(),
        ..Default::default()
    });
    let founded = religion(&mut g, "Captor founded faith");
    g.players.get_mut(A).unwrap().religion = Some(founded);
    g.players.get_mut(B).unwrap().religion = Some(faith_id);
    faith(&mut g, c[0], faith_id);
    faith(&mut g, c[1], faith_id);
    let cs = g.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    g.systems.diplomacy.city_states.insert(
        cs,
        c6_sim::diplomacy::CityState {
            identity: c6_sim::diplomacy::CityStateIdentity::Fez,
            category: c6_sim::diplomacy::CityStateCategory::Scientific,
            quests: Default::default(),
        },
    );
    g.players.get_mut(A).unwrap().envoys.insert(cs, 3);
    let target = g.cities.get(c[2]).unwrap().plot;
    let from = g.board.neighbors(target)[0];
    let attacker = unit(&mut g, A, UnitKind::Conquistador, from);
    g.cities.get_mut(c[2]).unwrap().hp = 1;
    g.diplomacy.relation_mut(A, B).at_war = true;
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    capture(&mut s, attacker, c[2]);
    assert_eq!(
        religion::majority(s.game.cities.get(c[2]).unwrap()),
        Some(faith_id)
    );
    assert!(s.game.systems.diplomacy.fez_converted.contains(&(A, c[2])));
    assert!(!s.game.systems.diplomacy.fez_converted.contains(&(B, c[2])));
    assert_eq!(
        s.game.players.get(A).unwrap().research.overflow,
        s.game.cities.get(c[2]).unwrap().population as i32 * 2000
    );
    assert_eq!(s.game.players.get(B).unwrap().research.overflow, 0);
    assert!(
        !s.game
            .systems
            .environment
            .historic_moments
            .get(&A)
            .is_some_and(|set| set.contains(&format!("religion-conversion-war:{}", c[2].0)))
    );
    let before = s.game.players.get(A).unwrap().research.overflow;
    c6_sim::diplomacy::on_citystate_event(
        &s.rules,
        &mut s.game,
        &c6_sim::engine::GameEvent::ReligionConverted {
            actor: Some(A),
            source: religion::ConversionSource::MilitaryCapture { during_war: true },
            city: c[2],
            city_owner: A,
            religion: faith_id,
        },
    );
    assert_eq!(s.game.players.get(A).unwrap().research.overflow, before);
}

#[test]
fn capture_uses_pre_acquisition_majority_when_new_city_would_create_tie() {
    let (r, mut g, c) = scenario();
    let own = religion(&mut g, "Pre-capture majority");
    faith(&mut g, c[0], own);
    faith(&mut g, c[1], own);
    let neutral = g.cities.insert(City {
        owner: A,
        founder: A,
        plot: PlotId(90),
        population: 6,
        hp: 200,
        loyalty: 100,
        ..Default::default()
    });
    g.players.get_mut(A).unwrap().cities.push(neutral);
    assert_eq!(religion::empire_majority(&g, A), Some(own));
    let target = g.cities.get(c[2]).unwrap().plot;
    let from = g.board.neighbors(target)[0];
    let attacker = unit(&mut g, A, UnitKind::Conquistador, from);
    g.cities.get_mut(c[2]).unwrap().hp = 1;
    g.diplomacy.relation_mut(A, B).at_war = true;
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    capture(&mut s, attacker, c[2]);
    assert_eq!(
        religion::majority(s.game.cities.get(c[2]).unwrap()),
        Some(own)
    );
}

#[test]
fn mission_pillage_damages_with_an_omitted_or_zero_reward() {
    for reward in [None, Some(tactics::Plunder::None)] {
        let (mut r, mut g, c) = scenario();
        let plot = PlotId(60);
        mission(&mut g, c[2], plot, ImprovementKind::Mission);
        r.improvements
            .get_mut(ImprovementKind::Mission)
            .unwrap()
            .pillage_reward = reward;
        let id = unit(&mut g, A, UnitKind::Conquistador, plot);
        g.diplomacy.relation_mut(A, B).at_war = true;
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        let command = Command::System(SystemCommand::Tactics(tactics::Command::Pillage {
            unit: id,
            target: tactics::PillageTarget::Improvement,
        }));
        let faith = s.game.players.get(A).unwrap().faith.hundredths();
        s.execute(A, command).unwrap();
        assert!(
            s.game
                .board
                .get(plot)
                .unwrap()
                .improvement
                .as_ref()
                .unwrap()
                .pillaged
        );
        assert!(s.game.units.get(id).unwrap().movement < MovementPoints::from_whole(4));
        assert_eq!(s.game.players.get(A).unwrap().faith.hundredths(), faith);
    }
}

#[test]
fn actual_supported_conquistador_attack_uses_bonus_without_extra_rng() {
    let (r, mut g, _) = scenario();
    let from = PlotId(40);
    let target = PlotId(41);
    let attacker = unit(&mut g, A, UnitKind::Conquistador, from);
    let defender = unit(&mut g, B, UnitKind::Musketman, target);
    unit(&mut g, A, UnitKind::Guru, from);
    g.diplomacy.relation_mut(A, B).at_war = true;
    let mut removed = r.clone();
    removed
        .units
        .get_mut(UnitKind::Conquistador)
        .unwrap()
        .religious_support_strength = None;
    let mut supported = Simulator {
        rules: Arc::new(r),
        game: g.clone(),
    };
    let mut control = Simulator {
        rules: Arc::new(removed),
        game: g,
    };
    let command = Command::Attack {
        mode: AttackMode::Melee,
        attacker,
        target: AttackTarget::Unit(defender),
    };
    supported.execute(A, command.clone()).unwrap();
    control.execute(A, command).unwrap();
    assert!(
        supported.game.units.get(defender).unwrap().hp
            < control.game.units.get(defender).unwrap().hp
    );
    assert!(
        supported.game.units.get(attacker).unwrap().hp
            > control.game.units.get(attacker).unwrap().hp
    );
    assert_eq!(supported.game.rng, control.game.rng);
    assert_eq!(
        supported
            .game
            .units
            .get(attacker)
            .unwrap()
            .attacks_remaining,
        0
    );
}

#[test]
fn worked_mission_collected_in_actual_owner_settlement() {
    let (r, mut g, c) = scenario();
    let plot = PlotId(56);
    // Keep the six-population city Content to isolate the Mission's yields.
    g.cities.get_mut(c[1]).unwrap().amenities_bonus = 3;
    g.systems.geography.continents.insert(plot, ContinentId(1));
    mission(&mut g, c[1], plot, ImprovementKind::Mission);
    g.players
        .get_mut(A)
        .unwrap()
        .civics
        .insert(CivicId::CulturalHeritage);
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    configuration_fixture::repair(&mut s, A);
    s.execute(
        A,
        Command::AssignCitizen {
            city: c[1],
            plot,
            worked: true,
        },
    )
    .unwrap();
    for _ in 0..10 {
        let view = s.player_view().unwrap();
        if view.obligations().is_empty() {
            break;
        }
        let cmd = view
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|cmd| view.obligations().iter().any(|need| resolves(need, cmd)))
            .unwrap();
        s.execute(A, cmd).unwrap();
    }
    let mut control = Simulator {
        rules: s.rules.clone(),
        game: s.game.clone(),
    };
    control.game.board.get_mut(plot).unwrap().improvement = None;
    let before = s.game.rng.clone();
    owner_activation::next_activation(&mut s, A);
    owner_activation::next_activation(&mut control, A);
    assert_eq!(
        s.game.players.get(A).unwrap().faith.hundredths()
            - control.game.players.get(A).unwrap().faith.hundredths(),
        400
    );
    let progress = |game: &Game| {
        let p = game.players.get(A).unwrap();
        p.research
            .investments
            .values()
            .map(|work| work.hundredths())
            .sum::<i32>()
            + p.research.overflow.hundredths()
    };
    assert_eq!(progress(&s.game) - progress(&control.game), 200);
    assert_eq!(s.game.rng, control.game.rng);
    assert_eq!(s.game.rng.map, before.map);
    assert_eq!(s.game.active_player, A);
}

#[test]
fn foreign_founded_capture_keeps_exodus_recipient_separate_from_converter() {
    use c6_sim::environment::{Age, Dedication};
    for actor_exodus in [false, true] {
        for founder_exodus in [false, true] {
            let (r, mut g, c) = scenario();
            let foreign = g.world.religions.insert(Religion {
                founder: B,
                name: "Foreign founded majority".into(),
                ..Default::default()
            });
            let own = religion(&mut g, "Captor founded faith");
            g.players.get_mut(A).unwrap().religion = Some(own);
            g.players.get_mut(B).unwrap().religion = Some(foreign);
            faith(&mut g, c[0], foreign);
            faith(&mut g, c[1], foreign);
            for (actor, selected) in [(A, actor_exodus), (B, founder_exodus)] {
                let era = g.systems.environment.eras.entry(actor).or_default();
                era.age = Age::Normal;
                era.dedications.clear();
                if selected {
                    era.dedications.insert(Dedication::Exodus);
                }
            }
            let target = g.cities.get(c[2]).unwrap().plot;
            let from = g.board.neighbors(target)[0];
            let attacker = unit(&mut g, A, UnitKind::Conquistador, from);
            g.cities.get_mut(c[2]).unwrap().hp = 1;
            g.diplomacy.relation_mut(A, B).at_war = true;
            let mut neutral = r.clone();
            neutral
                .units
                .get_mut(UnitKind::Conquistador)
                .unwrap()
                .converts_captured_city = false;
            let mut control = Simulator {
                rules: Arc::new(neutral),
                game: g.clone(),
            };
            let mut s = Simulator {
                rules: Arc::new(r),
                game: g,
            };
            capture(&mut control, attacker, c[2]);
            capture(&mut s, attacker, c[2]);
            assert_eq!(
                religion::majority(s.game.cities.get(c[2]).unwrap()),
                Some(foreign)
            );
            assert_eq!(
                s.game.players.get(A).unwrap().era_score
                    - control.game.players.get(A).unwrap().era_score,
                0,
                "foreign faith does not earn converter Exodus: actor={actor_exodus}, founder={founder_exodus}"
            );
            assert_eq!(
                s.game.players.get(B).unwrap().era_score
                    - control.game.players.get(B).unwrap().era_score,
                if founder_exodus { 2 } else { 0 },
                "founded-faith hook remains with founder: actor={actor_exodus}, founder={founder_exodus}"
            );
            let marker = format!("converted:{}", c[2].0);
            assert!(
                s.game.systems.environment.eras[&B]
                    .milestones
                    .contains(&marker)
            );
            assert!(
                !s.game.systems.environment.eras[&A]
                    .milestones
                    .contains(&marker)
            );
            assert!(s.game.systems.religion.converted.contains(&(foreign, c[2])));
            assert_eq!(s.game.rng, control.game.rng);
        }
    }
}

#[test]
fn founded_faith_capture_awards_one_exodus_bonus_alongside_war_moment() {
    use c6_sim::environment::{Age, Dedication};
    for (holy, taj) in [(false, false), (true, false), (false, true), (true, true)] {
        let (r, mut g, c) = scenario();
        let own = religion(&mut g, "Captor founded faith");
        if holy {
            g.world.religions.insert(Religion {
                founder: B,
                name: "Holy city religion".into(),
                holy_city: Some(c[2]),
                ..Default::default()
            });
        }
        if taj {
            g.world.wonders.insert(WonderKind::TajMahal, c[0]);
        }
        g.players.get_mut(A).unwrap().religion = Some(own);
        faith(&mut g, c[0], own);
        faith(&mut g, c[1], own);
        let era = g.systems.environment.eras.entry(A).or_default();
        era.age = Age::Normal;
        era.dedications.clear();
        era.dedications.insert(Dedication::Exodus);
        let target = g.cities.get(c[2]).unwrap().plot;
        let from = g.board.neighbors(target)[0];
        let attacker = unit(&mut g, A, UnitKind::Conquistador, from);
        g.cities.get_mut(c[2]).unwrap().hp = 1;
        g.diplomacy.relation_mut(A, B).at_war = true;
        let mut neutral = r.clone();
        neutral
            .units
            .get_mut(UnitKind::Conquistador)
            .unwrap()
            .converts_captured_city = false;
        let mut control = Simulator {
            rules: Arc::new(neutral),
            game: g.clone(),
        };
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        capture(&mut control, attacker, c[2]);
        capture(&mut s, attacker, c[2]);
        assert_eq!(
            s.game.players.get(A).unwrap().era_score
                - control.game.players.get(A).unwrap().era_score,
            if holy { 9 } else { 5 } + if taj { if holy { 3 } else { 2 } } else { 0 }
        );
    }
}

#[test]
fn own_founded_reconversion_and_recapture_do_not_replay_first_conversion_score() {
    use c6_sim::environment::{Age, Dedication};
    for converted_previously in [false, true] {
        let (r, mut g, c) = scenario();
        let rival_capital = add_rival_capital(&mut g);
        let own = religion(&mut g, "Own");
        let rival = g.world.religions.insert(Religion {
            founder: B,
            name: "Rival".into(),
            ..Default::default()
        });
        g.players.get_mut(A).unwrap().religion = Some(own);
        faith(&mut g, c[0], own);
        faith(&mut g, c[1], own);
        faith(&mut g, c[2], rival);
        faith(&mut g, rival_capital, rival);
        let era = g.systems.environment.eras.entry(A).or_default();
        era.age = Age::Normal;
        era.dedications = [Dedication::Exodus].into();
        let marker = format!("converted:{}", c[2].0);
        if converted_previously {
            g.systems.religion.converted.insert((own, c[2]));
            g.systems
                .environment
                .eras
                .get_mut(&A)
                .unwrap()
                .milestones
                .insert_other(marker.clone());
        }
        let target = g.cities.get(c[2]).unwrap().plot;
        let from = g.board.neighbors(target)[0];
        let attacker = unit(&mut g, A, UnitKind::Conquistador, from);
        g.cities.get_mut(c[2]).unwrap().hp = 1;
        g.diplomacy.relation_mut(A, B).at_war = true;
        let mut neutral = r.clone();
        neutral
            .units
            .get_mut(UnitKind::Conquistador)
            .unwrap()
            .converts_captured_city = false;
        let mut control = Simulator {
            rules: Arc::new(neutral),
            game: g.clone(),
        };
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        capture(&mut control, attacker, c[2]);
        capture(&mut s, attacker, c[2]);
        assert_eq!(
            s.game.players.get(A).unwrap().era_score
                - control.game.players.get(A).unwrap().era_score,
            if converted_previously { 3 } else { 5 }
        );
        s.execute(
            A,
            Command::System(SystemCommand::ResolveCapturedCity {
                city: c[2],
                disposition: c6_sim::systems::CaptureDisposition::Keep,
            }),
        )
        .unwrap();
        assert!(s.game.players.get(B).unwrap().alive);
        c6_sim::engine::transfer_city(&s.rules, &mut s.game, c[2], B).unwrap();
        faith(&mut s.game, c[2], rival);
        s.game.cities.get_mut(c[2]).unwrap().hp = 1;
        let u = s.game.units.get_mut(attacker).unwrap();
        u.plot = from;
        u.movement = MovementPoints::from_whole(2);
        u.attacks_remaining = 1;
        let before = s.game.players.get(A).unwrap().era_score;
        capture(&mut s, attacker, c[2]);
        assert_eq!(s.game.players.get(A).unwrap().era_score, before + 3);
        assert_eq!(
            religion::majority(s.game.cities.get(c[2]).unwrap()),
            Some(own)
        );
        assert!(
            s.game.systems.environment.eras[&A]
                .milestones
                .contains(&marker)
        );
    }
}
