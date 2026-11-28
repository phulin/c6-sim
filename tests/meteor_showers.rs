#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use std::sync::Arc;

use c6_sim::{
    Command, MovementPoints, RouteTier, Simulator, city_economy,
    environment::{self, DisasterKind, Event},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, Improvement, Plot, Terrain, Unit},
    npc,
    rng::Rng,
    rules::Ruleset,
    setup::{DisasterIntensity, GameConfig, new_game},
    systems::SystemCommand,
    unit_economy, visibility,
};

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const KIND: DisasterKind = DisasterKind::MeteorShower;
const WIDTH: u32 = 24;
const HOME: PlotId = at(8, 8);
const APPROACH: PlotId = at(9, 8);
const SITE: PlotId = at(10, 8);
const BEYOND: PlotId = at(11, 8);

const fn at(column: u32, row: u32) -> PlotId {
    PlotId(row * WIDTH + column)
}

fn fixture() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            width: WIDTH,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            natural_wonder_pool: Some(vec![]),
            ..Default::default()
        },
    )
    .unwrap();
    game.board.plots.fill(Plot::default());
    game.board.clear_rivers();
    game.systems.geography.river_names.clear();
    game.board.cliff_edges.clear();
    game.systems.environment.hazards.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for (_, unit) in game.units.iter_mut() {
        let column = if unit.owner == ACTOR { 8 } else { 18 };
        unit.plot = at(column - u32::from(unit.kind != "settler"), 8);
    }
    let mut sim = Simulator { rules, game };
    refresh(&mut sim);
    sim
}

fn refresh(sim: &mut Simulator) {
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
}

fn add(sim: &mut Simulator, kind: &str, plot: PlotId) -> UnitId {
    let movement = MovementPoints::from_whole(sim.rules.units[kind].movement);
    let id = sim.game.units.insert(Unit {
        owner: ACTOR,
        kind: kind.into(),
        plot,
        hp: 100,
        movement,
        movement_start: Some(movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(ACTOR).unwrap().units.push(id);
    id
}

fn found(sim: &mut Simulator, name: &str, settler: UnitId) -> CityId {
    sim.execute(
        ACTOR,
        Command::FoundCity {
            settler,
            name: name.into(),
        },
    )
    .unwrap();
    *sim.game.players.get(ACTOR).unwrap().cities.last().unwrap()
}

fn found_home(sim: &mut Simulator) -> CityId {
    let settler = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == ACTOR && u.kind == "settler")
        .unwrap()
        .0;
    found(sim, "Home", settler)
}

fn strike(sim: &mut Simulator, plot: PlotId) {
    environment::resolve_disaster(&sim.rules, &mut sim.game, KIND, plot, 3);
}

fn move_unit(sim: &mut Simulator, unit: UnitId, to: PlotId) {
    sim.execute(ACTOR, Command::MoveUnit { unit, to }).unwrap();
}

fn cavalry(game: &Game, kind: &str) -> Vec<(UnitId, PlotId)> {
    game.units
        .iter()
        .filter(|(_, u)| u.owner == ACTOR && u.kind == kind)
        .map(|(id, u)| (id, u.plot))
        .collect()
}

#[test]
fn meteor_showers_require_authored_dispatch_and_an_eligible_site() {
    let mut sim = fixture();
    for tile in &mut sim.game.board.plots {
        tile.terrain = Terrain::Mountain;
    }
    sim.game.board.get_mut(SITE).unwrap().terrain = Terrain::Tundra;
    sim.game.turn += 1;
    sim.game.world.turn_limit = 21;
    sim.game.systems.environment.disaster_intensity = DisasterIntensity::Hyperreal;
    assert!(environment::disaster_eligible(&sim.game, KIND, SITE));
    for seed in 0..32 {
        let mut game = sim.game.clone();
        game.rng.gameplay = Rng::stock_gameplay(seed);
        environment::on_round(&sim.rules, &mut game);
        assert!(!environment::has_meteor_site(&game, SITE));
    }

    let mut enabled = sim.game.clone();
    environment::resolve_disaster(&sim.rules, &mut enabled, KIND, SITE, 3);
    assert!(environment::has_meteor_site(&enabled, SITE));
    assert_eq!(enabled.rng, sim.game.rng);
    assert!(enabled.systems.environment.weather.is_empty());
    assert!(
        matches!(enabled.systems.environment.events.as_slice(), [Event::Disaster {
            kind: KIND, epicenter: SITE, affected, ..
        }] if affected == &[SITE])
    );
    assert!(environment::disaster_footprint(&enabled, KIND, SITE).is_empty());
    assert!(!environment::disaster_eligible(&enabled, KIND, APPROACH));

    let tile = sim.game.board.get_mut(SITE).unwrap();
    tile.owner = Some(ACTOR);
    assert!(!environment::disaster_eligible(&sim.game, KIND, SITE));
    strike(&mut sim, SITE);
    assert!(sim.game.systems.environment.events.is_empty());
    let tile = sim.game.board.get_mut(SITE).unwrap();
    tile.owner = None;
    tile.terrain = Terrain::Coast;
    assert!(!environment::disaster_eligible(&sim.game, KIND, SITE));
}

#[test]
fn impact_preserves_units_and_terrain_and_keeps_neutral_sites_separate() {
    let mut sim = fixture();
    let unit = add(&mut sim, "scout", SITE);
    sim.game.units.get_mut(unit).unwrap().hp = 54;
    let tile = sim.game.board.get_mut(SITE).unwrap();
    tile.resource = Some("iron".into());
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    tile.road = RouteTier::Ancient;
    let rng = sim.game.rng.clone();
    assert_eq!(
        environment::disaster_footprint(&sim.game, KIND, SITE),
        [SITE]
    );
    strike(&mut sim, SITE);
    let tile = sim.game.board.get(SITE).unwrap();
    assert!(tile.improvement.is_none());
    assert_eq!(tile.terrain, Terrain::Grassland);
    assert_eq!(tile.resource.as_deref(), Some("iron"));
    assert_eq!(tile.road, RouteTier::Ancient);
    assert_eq!(sim.game.units.get(unit).unwrap().hp, 54);
    assert_eq!(sim.game.units.get(unit).unwrap().experience, 0);
    assert_eq!(sim.game.rng, rng);
    assert!(environment::has_meteor_site(&sim.game, SITE));

    strike(&mut sim, BEYOND);
    assert!(npc::place_village(&mut sim.game, BEYOND).is_err());
    let village = at(12, 8);
    npc::place_village(&mut sim.game, village).unwrap();
    strike(&mut sim, village);
    assert!(!environment::has_meteor_site(&sim.game, village));
    assert!(sim.game.systems.npc.villages.contains(&village));
}

#[test]
fn fog_and_snapshot_preserve_live_sites_until_submergence() {
    let mut sim = fixture();
    add(&mut sim, "scout", APPROACH);
    refresh(&mut sim);
    assert!(sim.game.players.get(ACTOR).unwrap().visible.contains(&SITE));
    assert!(!sim.game.players.get(RIVAL).unwrap().visible.contains(&SITE));

    let absent = sim
        .game
        .systems
        .environment
        .hazards
        .entry(SITE)
        .or_default();
    absent.lowland = Some(1);
    let older = sim.snapshot_json().unwrap();
    assert!(!older.contains("meteor_site"));
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &older).unwrap();
    assert!(!environment::has_meteor_site(&restored.game, SITE));

    strike(&mut sim, SITE);
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert!(environment::has_meteor_site(&restored.game, SITE));
    let view = restored.player_view().unwrap();
    assert_eq!(view.player(), ACTOR);
    assert!(view.visible_hazard_at(SITE).unwrap().meteor_site);
    restored.game.active_player = RIVAL;
    assert!(
        restored
            .player_view()
            .unwrap()
            .visible_hazard_at(SITE)
            .is_none()
    );
    restored.game.active_player = ACTOR;
    for (_, unit) in restored
        .game
        .units
        .iter_mut()
        .filter(|(_, u)| u.owner == ACTOR)
    {
        unit.plot = PlotId(unit.plot.0 - 6);
    }
    refresh(&mut restored);
    let player = restored.game.players.get(ACTOR).unwrap();
    assert!(player.known_plots.contains_key(&SITE));
    assert!(
        restored
            .player_view()
            .unwrap()
            .visible_hazard_at(SITE)
            .is_none()
    );

    let mut invalid = restored.game.clone();
    invalid.board.get_mut(SITE).unwrap().terrain = Terrain::Coast;
    assert!(environment::validate_state(&sim.rules, &invalid).is_err());
    restored.game.rng.gameplay = Rng::new(0);
    vegetation_fixture::advance_climate_to(&sim.rules, &mut restored.game, 7);
    assert_eq!(
        restored.game.board.get(SITE).unwrap().terrain,
        Terrain::Coast
    );
    assert!(!environment::has_meteor_site(&restored.game, SITE));
    assert!(environment::validate_state(&sim.rules, &restored.game).is_ok());
}

#[test]
fn collection_before_the_wheel_waits_for_a_city_and_only_grants_once() {
    let mut sim = fixture();
    let scout = add(&mut sim, "scout", APPROACH);
    refresh(&mut sim);
    strike(&mut sim, SITE);
    move_unit(&mut sim, scout, SITE);
    assert!(cavalry(&sim.game, "heavy_chariot").is_empty());
    assert!(environment::has_meteor_site(&sim.game, SITE));
    found_home(&mut sim);
    assert!(environment::has_meteor_site(&sim.game, SITE));
    move_unit(&mut sim, scout, APPROACH);
    move_unit(&mut sim, scout, SITE);
    let grants = cavalry(&sim.game, "heavy_chariot");
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].1, HOME);
    assert!(!environment::has_meteor_site(&sim.game, SITE));
    assert!(sim.game.systems.civilization.units[&grants[0].0].resource_exempt);
    assert_eq!(sim.game.units.get(scout).unwrap().experience, 0);

    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let second = add(&mut restored, "builder", APPROACH);
    move_unit(&mut restored, second, SITE);
    assert_eq!(cavalry(&restored.game, "heavy_chariot"), grants);
}

#[test]
fn reward_respects_unique_replacements_and_resource_exemption_is_per_unit() {
    let mut sim = fixture();
    found_home(&mut sim);
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.civilization = "sumeria".into();
    player.leader = "gilgamesh".into();
    assert!(!player.technologies.contains("wheel"));
    let builder = add(&mut sim, "builder", APPROACH);
    refresh(&mut sim);
    strike(&mut sim, SITE);
    move_unit(&mut sim, builder, SITE);
    assert_eq!(cavalry(&sim.game, "war_cart").len(), 1);
    assert!(cavalry(&sim.game, "heavy_chariot").is_empty());

    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.technologies.insert("stirrups".into());
    player.technologies.insert("combustion".into());
    assert_eq!(player.resources.get("oil").copied().unwrap_or_default(), 0);
    strike(&mut sim, BEYOND);
    move_unit(&mut sim, builder, BEYOND);
    let tanks = cavalry(&sim.game, "tank");
    assert_eq!(tanks.len(), 1);
    let granted = tanks[0].0;
    assert_ne!(tanks[0].1, HOME);
    assert_eq!(sim.game.board.distance(HOME, tanks[0].1), Some(1));
    assert!(sim.game.systems.civilization.units[&granted].resource_exempt);
    let ordinary = add(&mut sim, "tank", at(7, 7));
    unit_economy::settle_resources(&sim.rules, &mut sim.game, ACTOR);
    let oil = &sim.game.systems.unit_economy.upkeep[&ACTOR]["oil"];
    assert_eq!(oil.demand, 1);
    assert_eq!(oil.paid, 0);
    assert_eq!(oil.units, [granted, ordinary].into());
    for tank in [granted, ordinary] {
        assert_eq!(
            unit_economy::shortage_strength(&sim.rules, &sim.game, tank),
            -20
        );
        assert!(!unit_economy::can_heal(&sim.rules, &sim.game, tank));
    }
}

#[test]
fn claim_by_purchase_survives_blocked_nearest_city_and_can_be_redeemed_by_entry() {
    let mut sim = fixture();
    let city = found_home(&mut sim);
    let second = add(&mut sim, "settler", at(12, 8));
    let second_city = found(&mut sim, "East", second);
    assert!(city < second_city);
    let mut blocked = vec![HOME];
    blocked.extend(sim.game.board.neighbors(HOME));
    for plot in blocked {
        if !sim.game.units.iter().any(|(_, u)| u.plot == plot) {
            add(&mut sim, "warrior", plot);
        }
    }
    let builder = add(&mut sim, "builder", APPROACH);
    refresh(&mut sim);
    strike(&mut sim, SITE);
    let price = city_economy::tile_purchase_cost(&sim.rules, &sim.game, city, SITE).unwrap();
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .gold
        .set_cents(price);
    sim.execute(
        ACTOR,
        Command::System(SystemCommand::CityEconomy(city_economy::Command::BuyTile {
            city,
            plot: SITE,
        })),
    )
    .unwrap();
    assert_eq!(sim.game.board.get(SITE).unwrap().owner, Some(ACTOR));
    assert_eq!(sim.game.players.get(ACTOR).unwrap().gold.cents(), 0);
    assert!(environment::has_meteor_site(&sim.game, SITE));
    assert!(cavalry(&sim.game, "heavy_chariot").is_empty());

    let garrison = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.plot == APPROACH && u.kind == "warrior")
        .unwrap()
        .0;
    // Keep the occupying military unit out of the destination that the builder will enter.
    move_unit(&mut sim, garrison, at(9, 9));
    move_unit(&mut sim, builder, SITE);
    assert!(!environment::has_meteor_site(&sim.game, SITE));
    assert_eq!(cavalry(&sim.game, "heavy_chariot")[0].1, APPROACH);
}

#[test]
fn culture_growth_free_expansion_and_founding_claim_sites() {
    let mut sim = fixture();
    strike(&mut sim, APPROACH);
    let home = found_home(&mut sim);
    assert!(!environment::has_meteor_site(&sim.game, APPROACH));
    assert_eq!(cavalry(&sim.game, "heavy_chariot").len(), 1);

    for free in [false, true] {
        let mut preview = sim.game.clone();
        city_economy::advance_borders(&sim.rules, &mut preview, home, 0);
        let plot = city_economy::next_border_tile(&sim.rules, &preview, home).unwrap();
        strike(&mut sim, plot);
        assert!(environment::has_meteor_site(&sim.game, plot));
        if free {
            city_economy::grant_border_tiles(&sim.rules, &mut sim.game, home, 1);
        } else {
            let threshold = city_economy::border_culture_threshold_for_game(&sim.game, 0);
            city_economy::advance_borders(&sim.rules, &mut sim.game, home, threshold);
        }
        assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(ACTOR));
        assert!(!environment::has_meteor_site(&sim.game, plot));
    }
    assert_eq!(cavalry(&sim.game, "heavy_chariot").len(), 3);
}

#[test]
fn routed_passage_collects_at_the_waypoint_using_live_occupancy() {
    for (origin, destination, approach_occupied, final_plot, reward_plot) in [
        // The mover frees the only deployment slot when it enters the site.
        (APPROACH, BEYOND, false, BEYOND, Some(APPROACH)),
        // Deployment fills the planned destination before the mover can reach it.
        (BEYOND, APPROACH, false, BEYOND, Some(APPROACH)),
        // The route crosses the site while all deployment slots stay occupied.
        (at(10, 7), at(9, 9), true, at(9, 9), None),
    ] {
        let mut sim = fixture();
        found_home(&mut sim);
        let mover = add(&mut sim, "warrior", origin);
        add(&mut sim, "warrior", SITE);
        let mut blocked = vec![HOME];
        blocked.extend(sim.game.board.neighbors(HOME));
        for plot in blocked {
            if (plot != APPROACH || approach_occupied)
                && !sim.game.units.iter().any(|(_, u)| u.plot == plot)
            {
                add(&mut sim, "warrior", plot);
            }
        }
        refresh(&mut sim);
        strike(&mut sim, SITE);
        assert_eq!(
            sim.player_view().unwrap().plan_move_to(mover, destination),
            Some(vec![SITE, destination])
        );
        let report = sim
            .execute(
                ACTOR,
                Command::MoveTo {
                    unit: mover,
                    destination,
                },
            )
            .unwrap();
        assert!(
            report
                .events
                .contains(&format!("Unit {} moved to {}", mover.0, SITE.0))
        );
        assert_eq!(sim.game.units.get(mover).unwrap().plot, final_plot);
        let grants: Vec<_> = cavalry(&sim.game, "heavy_chariot")
            .into_iter()
            .map(|(_, plot)| plot)
            .collect();
        assert_eq!(grants, reward_plot.as_slice());
        assert_eq!(
            environment::has_meteor_site(&sim.game, SITE),
            reward_plot.is_none()
        );
    }
}
