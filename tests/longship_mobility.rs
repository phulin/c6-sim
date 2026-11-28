use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use c6_sim::model::GovernmentKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, MovementPoints as Mp, Simulator,
    content::stock_ruleset,
    ids::{PlayerId, PlotId, UnitId},
    model::{PlayerKind, Terrain, Unit},
    query, readiness,
    rules::{Domain, StartMovementBonus, StartMovementCondition},
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);

fn fixture() -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.npc.villages.clear();
    game.systems.geography = Default::default();
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.technologies.insert(TechnologyId::Cartography);
        p.known_cliff_edges.clear();
        p.visible.extend(game.board.ids());
        p.discovered = (*p.visible).clone();
        p.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        p.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    for tile in &mut game.board.plots {
        *tile = Default::default();
        tile.terrain = Terrain::Coast;
    }
    Simulator {
        rules: Arc::new(rules),
        game,
    }
}
fn add(s: &mut Simulator, kind: UnitKind) -> UnitId {
    let id = s.game.units.insert(Unit {
        owner: A,
        kind,
        plot: PlotId(0),
        hp: 100,
        movement: Mp::ZERO,
        movement_start: Some(Mp::ZERO),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game.players.get_mut(A).unwrap().units.push(id);
    id
}
fn activate(s: &mut Simulator) {
    s.execute(A, Command::EndTurn).unwrap();
    s.execute(B, Command::EndTurn).unwrap();
    let free_cities = s
        .game
        .players
        .iter()
        .find_map(|(id, p)| (p.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap();
    s.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(s.game.active_player, A);
}
fn budget(s: &Simulator, id: UnitId) -> Mp {
    s.game.units.get(id).unwrap().movement
}
fn step(s: &mut Simulator, id: UnitId, to: PlotId) {
    visibility::refresh_visibility(&s.rules, &mut s.game);
    let cmd = Command::MoveUnit { unit: id, to };
    assert!(
        s.player_view()
            .unwrap()
            .move_unit_destinations(id)
            .contains(&to)
    );
    s.execute(A, cmd).unwrap();
}
fn no_step(s: &mut Simulator, id: UnitId, to: PlotId) {
    let cmd = Command::MoveUnit { unit: id, to };
    assert!(
        !s.player_view()
            .unwrap()
            .move_unit_destinations(id)
            .contains(&to)
    );
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(A, cmd).is_err());
    assert_eq!(before, s.snapshot_json().unwrap());
}

#[test]
fn coast_start_assigns_four_real_steps_and_snapshot_continuation() {
    let mut s = fixture();
    let id = add(&mut s, UnitKind::VikingLongship);
    assert_eq!(s.rules.units[UnitKind::VikingLongship].movement, 3);
    activate(&mut s);
    assert_eq!(budget(&s, id), Mp::from_whole(4));
    assert_eq!(
        s.game.units.get(id).unwrap().movement_start,
        Some(Mp::from_whole(4))
    );
    // The bonus is not a dynamic query statistic or a cheaper Coast entry.
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, id).unwrap().movement,
        Mp::from_whole(3)
    );
    s.game.board.get_mut(PlotId(1)).unwrap().terrain = Terrain::Ocean;
    let rng = s.game.rng.clone();
    step(&mut s, id, PlotId(1));
    assert_eq!(budget(&s, id), Mp::from_whole(3));
    let mut restored =
        Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    for to in [PlotId(2), PlotId(3), PlotId(4)] {
        step(&mut s, id, to);
        step(&mut restored, id, to);
    }
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(budget(&s, id), Mp::ZERO);
    no_step(&mut s, id, PlotId(5));
    assert_eq!(s.game.rng, rng);
    activate(&mut s);
    assert_eq!(budget(&s, id), Mp::from_whole(4));
}

#[test]
fn ocean_start_gets_three_and_entering_coast_never_refunds_or_regrants() {
    let mut s = fixture();
    let id = add(&mut s, UnitKind::VikingLongship);
    s.game.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Ocean;
    activate(&mut s);
    assert_eq!(budget(&s, id), Mp::from_whole(3));
    for to in [PlotId(1), PlotId(0), PlotId(1)] {
        step(&mut s, id, to);
    }
    assert_eq!(budget(&s, id), Mp::ZERO);
    no_step(&mut s, id, PlotId(2));
    activate(&mut s);
    assert_eq!(budget(&s, id), Mp::from_whole(4));
}

#[test]
fn capability_is_definition_driven_and_applies_only_to_sea_on_coast() {
    let mut s = fixture();
    let id = add(&mut s, UnitKind::VikingLongship);
    Arc::make_mut(&mut s.rules)
        .units
        .get_mut(UnitKind::VikingLongship)
        .unwrap()
        .start_movement_bonus = None;
    activate(&mut s);
    assert_eq!(budget(&s, id), Mp::from_whole(3));
    let mut custom = s.rules.units[UnitKind::Galley].clone();
    custom.start_movement_bonus = Some(StartMovementBonus {
        condition: StartMovementCondition::CoastalWaters,
        amount: 2,
    });
    Arc::make_mut(&mut s.rules)
        .units
        .insert(UnitKind::Caravel, custom);
    s.game.units.get_mut(id).unwrap().kind = UnitKind::Caravel;
    assert_eq!(
        readiness::movement_allowance(&s.rules, &s.game, id),
        Mp::from_whole(5)
    );
    // Coast is a terrain tag; no bonus for an adjacent-water land passage,
    // nor for Ocean. Lake topology is not distinguished in this profile.
    for terrain in [Terrain::Grassland, Terrain::Ocean] {
        s.game.board.get_mut(PlotId(0)).unwrap().terrain = terrain;
        assert_eq!(
            readiness::movement_allowance(&s.rules, &s.game, id),
            Mp::from_whole(3)
        );
    }
}

#[test]
fn rules_admission_preserves_condition_specific_domains_and_checked_amounts() {
    for (condition, domain, amount, valid) in [
        (StartMovementCondition::CoastalWaters, Domain::Sea, 1, true),
        (
            StartMovementCondition::CoastalWaters,
            Domain::Land,
            1,
            false,
        ),
        (StartMovementCondition::CoastalWaters, Domain::Air, 1, false),
        (StartMovementCondition::CoastalWaters, Domain::Sea, 0, false),
        (
            StartMovementCondition::CoastalWaters,
            Domain::Sea,
            -1,
            false,
        ),
        (
            StartMovementCondition::CoastalWaters,
            Domain::Sea,
            i32::MAX,
            false,
        ),
        (StartMovementCondition::OpenTerrain, Domain::Sea, 1, false),
        (
            StartMovementCondition::EnemyTerritory,
            Domain::Sea,
            1,
            false,
        ),
    ] {
        let mut s = fixture();
        let d = Arc::make_mut(&mut s.rules)
            .units
            .get_mut(UnitKind::Galley)
            .unwrap();
        d.domain = domain;
        d.start_movement_bonus = Some(StartMovementBonus { condition, amount });
        let result = Simulator::new(s.rules, s.game);
        if valid {
            assert!(result.is_ok());
        } else {
            assert!(
                result
                    .err()
                    .unwrap()
                    .to_string()
                    .contains("invalid unit start movement bonus: galley")
            );
        }
    }
}

#[test]
fn policy_stacks_and_transfer_or_upgrade_never_grants_midturn_movement() {
    let mut s = fixture();
    let id = add(&mut s, UnitKind::VikingLongship);
    let reserve = add(&mut s, UnitKind::Galley);
    s.game.units.get_mut(reserve).unwrap().plot = PlotId(100);
    s.game.board.get_mut(PlotId(0)).unwrap().owner = Some(A);
    let p = s.game.players.get_mut(A).unwrap();
    p.government = Some(GovernmentKind::Democracy);
    p.government_history = c6_sim::government::initial_history(p.government);
    p.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&s.rules, p.government);
    p.civics.insert(CivicId::Mercantilism);
    p.policies.insert(PolicyKind::Logistics);
    configuration_fixture::repair(&mut s, A);
    activate(&mut s);
    assert_eq!(budget(&s, id), Mp::from_whole(5));
    c6_sim::engine::transfer_unit(&s.rules, &mut s.game, id, B).unwrap();
    assert_eq!(budget(&s, id), Mp::ZERO);
    s.execute(A, Command::EndTurn).unwrap();
    assert_eq!(budget(&s, id), Mp::from_whole(4));
    s.game.board.get_mut(PlotId(0)).unwrap().owner = Some(B);
    s.game.players.get_mut(B).unwrap().gold.set_cents(1_000_000);
    let id = upgrade_replacement::upgrade(&mut s, B, id);
    assert_eq!(s.game.units.get(id).unwrap().kind, UnitKind::Caravel);
    assert_eq!(budget(&s, id), Mp::ZERO);
    assert!(
        s.rules.units[UnitKind::Caravel]
            .start_movement_bonus
            .is_none()
    );
}

#[test]
fn production_and_purchase_use_deployment_terrain_then_next_coast_activation() {
    use c6_sim::{engine::Currency, model::Production, production};
    for purchase in [false, true] {
        let mut s = fixture();
        s.game.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Grassland;
        let settler = add(&mut s, UnitKind::Settler);
        let u = s.game.units.get_mut(settler).unwrap();
        u.movement = Mp::from_whole(2);
        u.movement_start = Some(Mp::from_whole(2));
        s.execute(
            A,
            Command::FoundCity {
                settler,
                name: "Port".into(),
            },
        )
        .unwrap();
        let city = s.game.players.get(A).unwrap().cities[0];
        let p = s.game.players.get_mut(A).unwrap();
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Norway));
        p.leader = Some(LeaderKind::HaraldHardrada);
        p.technologies.remove(&TechnologyId::Cartography);
        p.technologies.insert(TechnologyId::Sailing);
        p.gold.set_cents(1_000_000);
        let item = Production::Unit(UnitKind::VikingLongship.into());
        if purchase {
            s.execute(
                A,
                Command::Purchase {
                    city,
                    item,
                    currency: Currency::Gold,
                },
            )
            .unwrap();
        } else {
            let cost = query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
            production::select(&s.rules, &mut s.game, city, item).unwrap();
            production::add(&s.rules, &mut s.game, city, cost).unwrap();
            assert!(c6_sim::engine::complete_city_production(
                &s.rules,
                &mut s.game,
                city,
                &mut Vec::new()
            ));
        }
        let id = s
            .game
            .players
            .get(A)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|id| s.game.units.get(*id).unwrap().kind == UnitKind::VikingLongship)
            .unwrap();
        assert_eq!(s.game.units.get(id).unwrap().plot, PlotId(0));
        production::select(
            &s.rules,
            &mut s.game,
            city,
            Production::Unit(UnitKind::Warrior.into()),
        )
        .unwrap();
        if purchase {
            assert_eq!(budget(&s, id), Mp::ZERO);
            no_step(&mut s, id, PlotId(1));
            activate(&mut s);
        }
        assert_eq!(budget(&s, id), Mp::from_whole(3));
        step(&mut s, id, PlotId(1));
        assert_eq!(budget(&s, id), Mp::from_whole(2));
        activate(&mut s);
        assert_eq!(budget(&s, id), Mp::from_whole(4));
    }
}
