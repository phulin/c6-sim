use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::membership::TechnologyId;
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, MovementPoints as Mp, Simulator,
    content::stock_ruleset,
    engine::MovementResult,
    ids::{PlayerId, PlotId, UnitId},
    model::{City, Religion, Terrain, Unit, UnitActivity},
    query,
    setup::{GameConfig, new_game},
    tactics, visibility,
};

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const FROM: PlotId = PlotId(0);
const TO: PlotId = PlotId(1);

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
    game.systems.geography = Default::default();
    game.systems.npc.villages.clear();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.known_cliff_edges.clear();
        player.visible.extend(game.board.ids());
        player.technologies.insert(TechnologyId::Shipbuilding);
    }
    for plot in &mut game.board.plots {
        *plot = Default::default();
    }
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    let player = game.players.get_mut(ACTOR).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Indonesia));
    player.leader = Some(LeaderKind::Gitarja);
    Simulator::new(rules.into(), game).unwrap()
}

fn unit(sim: &mut Simulator, kind: UnitKind, at: PlotId, owner: PlayerId, budget: Mp) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind,
        plot: at,
        hp: 100,
        movement: budget,
        movement_start: Some(Mp::from_whole(sim.rules.units[kind].movement)),
        embarked: sim.game.board.get(at).unwrap().terrain == Terrain::Coast,
        charges: 2,
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn landing(kind: UnitKind, budget: Mp) -> (Simulator, UnitId) {
    let mut sim = fixture();
    sim.game.board.get_mut(FROM).unwrap().terrain = Terrain::Coast;
    let id = unit(&mut sim, kind, FROM, ACTOR, budget);
    (sim, id)
}

fn cross(sim: &mut Simulator, id: UnitId, destination: PlotId, price: Mp, remaining: Mp) {
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let command = Command::MoveUnit {
        unit: id,
        to: destination,
    };
    let before = sim.snapshot_json().unwrap();
    let rng = sim.game.rng.clone();
    assert_eq!(
        query::movement_cost(&sim.rules, &sim.game, id, destination).unwrap(),
        price
    );
    sim.validate(ACTOR, &command).unwrap();
    let view = sim.player_view().unwrap();
    assert!(view.move_unit_destinations(id).contains(&destination));
    assert_eq!(view.move_unit_remaining(id, destination), Some(remaining));
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    let actual = sim
        .execute(ACTOR, command.clone())
        .unwrap()
        .movement
        .unwrap();
    let restored = replay.execute(ACTOR, command).unwrap().movement.unwrap();
    assert_eq!(
        serde_json::to_value(&actual).unwrap(),
        serde_json::to_value(restored).unwrap()
    );
    assert_eq!(actual.result, MovementResult::Moved { to: destination });
    assert_eq!(actual.remaining, Some(remaining));
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    let u = sim.game.units.get(id).unwrap();
    assert_eq!(u.movement, remaining);
    assert_eq!(u.activity, UnitActivity::Active);
    assert_eq!(
        u.embarked,
        matches!(
            sim.game.board.get(destination).unwrap().terrain,
            Terrain::Coast | Terrain::Ocean
        )
    );
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn religious_shores_are_free_in_both_directions_and_partial_budgets_survive() {
    let mut origin = fixture();
    origin.game.board.get_mut(FROM).unwrap().terrain = Terrain::Coast;
    for kind in [
        UnitKind::Missionary,
        UnitKind::Apostle,
        UnitKind::Inquisitor,
        UnitKind::Guru,
    ] {
        for budget in [Mp::ONE, Mp::from_quarters(1)] {
            let mut sim = Simulator {
                rules: origin.rules.clone(),
                game: origin.game.clone(),
            };
            let id = unit(&mut sim, kind, FROM, ACTOR, budget);
            let tile = sim.game.board.get_mut(TO).unwrap();
            tile.hills = true;
            tile.feature = Some(c6_sim::model::Feature::Woods);
            sim.game.board.set_river(FROM, TO, true);
            cross(&mut sim, id, TO, Mp::ZERO, budget);
            cross(&mut sim, id, FROM, Mp::ZERO, budget);
            let water = sim
                .game
                .board
                .neighbors(FROM)
                .into_iter()
                .find(|&p| p != TO)
                .unwrap();
            sim.game.board.get_mut(water).unwrap().terrain = Terrain::Coast;
            if budget == Mp::ONE {
                cross(&mut sim, id, water, Mp::ONE, Mp::ZERO);
            } else {
                assert_eq!(
                    query::movement_cost(&sim.rules, &sim.game, id, water).unwrap(),
                    Mp::ONE
                );
                reject(&mut sim, id, water);
            }
        }
    }
}

#[test]
fn landing_preserves_one_point_for_an_actual_spread_and_replays() {
    let (mut sim, id) = landing(UnitKind::Missionary, Mp::ONE);
    let city_plot = sim
        .game
        .board
        .neighbors(TO)
        .into_iter()
        .find(|&p| p != FROM)
        .unwrap();
    let city = sim.game.cities.insert(City {
        owner: RIVAL,
        founder: RIVAL,
        plot: city_plot,
        territory: [city_plot].into(),
        population: 4,
        ..Default::default()
    });
    sim.game.players.get_mut(RIVAL).unwrap().cities.push(city);
    sim.game.board.get_mut(city_plot).unwrap().city = Some(city);
    sim.game.board.get_mut(city_plot).unwrap().owner = Some(RIVAL);
    let center = sim.game.districts.insert(c6_sim::model::District {
        city,
        kind: DistrictKind::CityCenter,
        plot: city_plot,
        construction: c6_sim::production::ConstructionStatus::Complete,
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(center);
    sim.game.board.get_mut(city_plot).unwrap().district = Some(center);
    let naval_access = c6_sim::canals::naval_access(&sim.rules, &sim.game, city_plot);
    sim.game.cities.get_mut(city).unwrap().naval_access = Some(naval_access);
    let faith = sim.game.world.religions.insert(Religion {
        founder: ACTOR,
        name: "Shore faith".into(),
        ..Default::default()
    });
    let u = sim.game.units.get_mut(id).unwrap();
    u.religion = Some(faith);
    u.religious_strength = 100;
    cross(&mut sim, id, TO, Mp::ZERO, Mp::ONE);
    let command = Command::System(c6_sim::systems::SystemCommand::Religion(
        c6_sim::religion::Command::Spread { unit: id, city },
    ));
    sim.validate(ACTOR, &command).unwrap();
    assert!(
        sim.player_view()
            .unwrap()
            .religion_unit_options(id)
            .iter()
            .any(|family| family.choices.contains(&command))
    );
    let rng = sim.game.rng.clone();
    let before = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    sim.execute(ACTOR, command.clone()).unwrap();
    replay.execute(ACTOR, command).unwrap();
    assert_eq!(sim.game.units.get(id).unwrap().charges, 1);
    assert_eq!(sim.game.units.get(id).unwrap().movement, Mp::ZERO);
    assert!(sim.game.cities.get(city).unwrap().religious_pressure[&faith] > 0);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn installed_trait_and_unit_class_are_authoritative() {
    use c6_sim::civilization::{Ability, traits::Trait};
    for custom in [false, true] {
        let budget = if custom { Mp::ONE } else { Mp::from_whole(4) };
        let (mut sim, id) = landing(UnitKind::Missionary, budget);
        let rules = std::sync::Arc::make_mut(&mut sim.rules);
        let mut leader = rules.leaders[LeaderKind::Gitarja].clone();
        if custom {
            let mut replacement = rules.leaders[LeaderKind::Jadwiga].clone();
            replacement.civilizations.push(CivilizationKind::Indonesia);
            replacement.abilities = leader.abilities;
            rules.leaders.insert(LeaderKind::Jadwiga, replacement);
            sim.game.players.get_mut(ACTOR).unwrap().leader = Some(LeaderKind::Jadwiga);
            let mut unit = rules.units[UnitKind::Missionary].clone();
            unit.name = "Custom religious unit".into();
            rules.units.insert(UnitKind::GreatAdmiral, unit);
            sim.game.units.get_mut(id).unwrap().kind = UnitKind::GreatAdmiral;
            cross(&mut sim, id, TO, Mp::ZERO, Mp::ONE);
        } else {
            leader
                .abilities
                .retain(|a| !matches!(a, Ability::Rule(Trait::ExaltedGoddess)));
            rules.leaders.insert(LeaderKind::Gitarja, leader);
            cross(&mut sim, id, TO, Mp::from_whole(3), Mp::ONE);
        }
    }
    let (mut sim, id) = landing(UnitKind::Warrior, Mp::from_whole(2));
    cross(&mut sim, id, TO, Mp::from_whole(3), Mp::ZERO);
    let (mut sim, id) = landing(UnitKind::Missionary, Mp::from_whole(4));
    std::sync::Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(UnitKind::Missionary)
        .unwrap()
        .class = c6_sim::rules::UnitClass::Civilian;
    cross(&mut sim, id, TO, Mp::from_whole(3), Mp::ONE);
}

fn reject(sim: &mut Simulator, id: UnitId, to: PlotId) {
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let command = Command::MoveUnit { unit: id, to };
    let before = sim.snapshot_json().unwrap();
    assert!(sim.validate(ACTOR, &command).is_err());
    assert!(
        !sim.player_view()
            .unwrap()
            .move_unit_destinations(id)
            .contains(&to)
    );
    assert!(sim.execute(ACTOR, command).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn zero_price_keeps_positive_budget_tech_ocean_and_territory_gates() {
    for embark in [false, true] {
        let (mut sim, id) = landing(UnitKind::Missionary, Mp::ZERO);
        if embark {
            sim.game.board.get_mut(FROM).unwrap().terrain = Terrain::Grassland;
            sim.game.board.get_mut(TO).unwrap().terrain = Terrain::Coast;
            sim.game.units.get_mut(id).unwrap().embarked = false;
        }
        assert_eq!(
            query::movement_cost(&sim.rules, &sim.game, id, TO).unwrap(),
            Mp::ZERO
        );
        reject(&mut sim, id, TO);
    }
    for ocean in [false, true] {
        let mut sim = fixture();
        sim.game.board.get_mut(TO).unwrap().terrain = if ocean {
            Terrain::Ocean
        } else {
            Terrain::Coast
        };
        sim.game
            .players
            .get_mut(ACTOR)
            .unwrap()
            .technologies
            .clear();
        let id = unit(&mut sim, UnitKind::Missionary, FROM, ACTOR, Mp::ONE);
        reject(&mut sim, id, TO);
    }
    let (mut sim, id) = landing(UnitKind::Missionary, Mp::ONE);
    sim.game.board.get_mut(TO).unwrap().owner = Some(RIVAL);
    // Religious units may enter foreign territory under this simulator's existing rules.
    cross(&mut sim, id, TO, Mp::ZERO, Mp::ONE);
}

#[test]
fn religious_units_cannot_join_the_existing_escort_representation() {
    let (mut sim, id) = landing(UnitKind::Missionary, Mp::ONE);
    let military = unit(&mut sim, UnitKind::Redcoat, FROM, ACTOR, Mp::ONE);
    assert!(
        tactics::validate(
            &sim.rules,
            &sim.game,
            ACTOR,
            &tactics::Command::LinkEscort {
                military,
                civilian: id
            }
        )
        .is_err()
    );
    cross(&mut sim, id, TO, Mp::ZERO, Mp::ONE);
    assert_eq!(sim.game.units.get(military).unwrap().plot, FROM);
}

#[test]
fn ordinary_land_movement_keeps_terrain_price() {
    let mut sim = fixture();
    sim.game.board.get_mut(TO).unwrap().hills = true;
    let id = unit(
        &mut sim,
        UnitKind::Missionary,
        FROM,
        ACTOR,
        Mp::from_whole(3),
    );
    cross(&mut sim, id, TO, Mp::from_whole(2), Mp::ONE);
}
