use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::{
    Command, Simulator,
    content::stock_ruleset,
    culture::Class,
    diplomacy::Quest,
    ids::*,
    model::*,
    policy::{NpcPolicy, Policy},
    query,
    rng::{Rng, RngStreams},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

#[path = "support/city_state_opening.rs"]
mod city_state_opening;
use city_state_opening::found_city_state_capital;

fn founded_city_state_game(rules: &Ruleset) -> (Game, CityId) {
    let game = new_game(rules, GameConfig::default()).unwrap();
    let actor = game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
        .unwrap();
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let city = found_city_state_capital(&mut sim, actor);
    (sim.game, city)
}

#[test]
fn seeded_setup_is_reproducible_with_map_and_research_streams() {
    let rules = stock_ruleset();
    let config = GameConfig::default();
    let a = new_game(&rules, config.clone()).unwrap();
    let b = new_game(&rules, config.clone()).unwrap();
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&b).unwrap()
    );
    let streams = RngStreams::new(config.seed);
    // Default seed 1 advances through two full City-State shuffles before research.
    let mut research_rng = Rng::stock_gameplay(2_274_957_893);
    let layout = c6_sim::research::layout::generate(&rules, &mut research_rng).unwrap();
    assert_eq!(a.research_layout, layout);
    for _ in 0..(config.major_players + config.city_states + 2) * 128 {
        research_rng.below(100).unwrap();
    }
    for ticket in [17, 9, 7, 12] {
        assert_eq!(research_rng.below(20), Some(ticket));
    }
    for size in [3, 3, 3, 3, 6, 3, 4, 4, 5] {
        research_rng.below(size).unwrap();
    }
    let named_volcanoes = a
        .systems
        .environment
        .volcano_sites
        .iter()
        .flatten()
        .filter(|site| site.name_ordinal.is_some())
        .count();
    assert!(!a.systems.geography.river_names.is_empty());
    for _ in 0..a.systems.geography.river_names.len() + named_volcanoes {
        research_rng.next_u64();
    }
    assert_eq!(a.rng.gameplay, research_rng);
    assert_eq!(a.rng.policy, streams.policy);
    assert_ne!(a.rng.map, streams.map);
    let c = new_game(&rules, GameConfig { seed: 2, ..config }).unwrap();
    assert_ne!(
        serde_json::to_string(&a.board).unwrap(),
        serde_json::to_string(&c.board).unwrap()
    );
}

#[test]
fn ancient_starts_have_opening_units_and_city_states_found_on_their_turn() {
    let rules = Arc::new(stock_ruleset());
    let mut saw_non_grassland_center = false;
    for seed in 0..16 {
        let game = new_game(
            &rules,
            GameConfig {
                seed,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let mut starts = Vec::new();
        for (id, p) in game
            .players
            .iter()
            .filter(|(_, p)| p.kind == PlayerKind::Major)
        {
            assert!(p.alive);
            let units: Vec<_> = game.units.iter().filter(|(_, u)| u.owner == id).collect();
            assert_eq!(units.len(), 2);
            let start = units
                .iter()
                .find(|(_, unit)| unit.kind == "settler")
                .unwrap()
                .1
                .plot;
            let starting_military = c6_sim::civilization::replacement_for(
                &rules,
                p,
                c6_sim::civilization::ContentKind::Unit,
                "warrior",
            );
            let military_plot = units
                .iter()
                .find(|(_, unit)| unit.kind == starting_military)
                .unwrap()
                .1
                .plot;
            assert!(query::is_passable_land(
                game.board.get(military_plot).unwrap()
            ));
            assert!((1..=2).contains(&game.board.distance(start, military_plot).unwrap()));
            let center = game.board.get(start).unwrap();
            assert!(query::is_passable_land(center));
            saw_non_grassland_center |= center.terrain != Terrain::Grassland;
            assert!(game.board.has_river(start));
            assert!(
                game.board
                    .neighbors(start)
                    .into_iter()
                    .filter(|&p| {
                        query::is_passable_land(game.board.get(p).unwrap())
                            && query::tile_yields(&rules, &game, p).food >= 200
                    })
                    .count()
                    >= 2,
                "seed {seed}, player {id:?}, start {start:?} needs two workable food tiles"
            );
            for plot in std::iter::once(start).chain(game.board.neighbors(start)) {
                assert!(
                    c6_sim::geography::natural_wonder_at(&game, plot).is_none(),
                    "seed {seed}, player {id:?}: generated wonder replaced start patch {plot:?}"
                );
            }
            for previous in &starts {
                assert!(game.board.distance(start, *previous).unwrap() >= 4);
            }
            starts.push(start);
        }
        assert_eq!(starts.len(), 4);
        assert!(game.cities.is_empty());
        assert!(game.world.camps.is_empty());
        assert!(game.systems.npc.spawn_new_camps);

        let city_states: Vec<_> = game
            .players
            .iter()
            .filter(|(_, player)| player.kind == PlayerKind::CityState)
            .map(|(actor, player)| {
                assert!(player.alive);
                assert_eq!(player.capital, None);
                assert_eq!(player.units.len(), 3);
                let settler = player
                    .units
                    .iter()
                    .copied()
                    .find(|&unit| game.units.get(unit).unwrap().kind == "settler")
                    .unwrap();
                let start = game.units.get(settler).unwrap().plot;
                assert_eq!(
                    game.systems.culture.people_effects.starting_plots[&actor],
                    start
                );
                for &unit in player.units.iter().filter(|&&unit| unit != settler) {
                    assert_eq!(game.units.get(unit).unwrap().kind, "warrior");
                }
                (actor, settler, start)
            })
            .collect();
        assert_eq!(city_states.len(), 3);
        let mut sim = Simulator::new(rules.clone(), game).unwrap();
        for actor in (0..4).map(PlayerId) {
            for command in [
                Command::ChooseResearch {
                    technology: "pottery".into(),
                },
                Command::EndTurn,
            ] {
                sim.execute(actor, command).unwrap();
            }
        }
        let mut npc = NpcPolicy::new(seed);
        for (index, (actor, settler, start)) in city_states.into_iter().enumerate() {
            assert_eq!((sim.game.turn, sim.game.active_player), (1, actor));
            assert_eq!(sim.game.cities.len(), index);
            assert_eq!(sim.game.players.get(actor).unwrap().capital, None);
            let action = npc
                .choose_view(&sim.player_view().unwrap())
                .unwrap()
                .unwrap();
            assert!(
                matches!(action, Command::FoundCity { settler: chosen, .. } if chosen == settler)
            );
            sim.execute(actor, action).unwrap();
            let capital = sim.game.players.get(actor).unwrap().capital.unwrap();
            assert_eq!(sim.game.cities.get(capital).unwrap().plot, start);
            assert!(!sim.game.units.contains(settler));
            sim.execute(actor, Command::EndTurn).unwrap();
        }
    }
    assert!(saw_non_grassland_center);
}

#[test]
fn player_view_preserves_last_known_information_without_hidden_truth() {
    let rules = Arc::new(stock_ruleset());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let mut sim = Simulator { rules, game };
    let view = sim.player_view().unwrap();
    let id = view.player();
    let (_, unit) = view.owned_units().next().unwrap();
    let origin = unit.plot;
    let hidden = sim.game.board.ids().find(|&p| !view.is_visible(p)).unwrap();
    assert!(view.known_plot(hidden).is_none());

    sim.game.board.get_mut(origin).unwrap().resource = Some("uranium".into());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(
        sim.player_view()
            .unwrap()
            .known_plot(origin)
            .unwrap()
            .resource
            .is_none()
    );
    let old = sim.game.board.get(origin).unwrap().terrain;
    for uid in sim.game.players.get(id).unwrap().units.clone() {
        sim.game.units.get_mut(uid).unwrap().plot = hidden;
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.game.board.get_mut(origin).unwrap().terrain = Terrain::Desert;
    let rng_before = sim.game.rng.clone();
    let view = sim.player_view().unwrap();
    assert!(!view.is_visible(origin));
    assert_eq!(view.known_plot(origin).unwrap().terrain, old);
    assert!(
        view.entity_knowledge()
            .unwrap()
            .units
            .current_entries()
            .all(|(_, unit)| view.is_visible(unit.plot))
    );
    assert_eq!(sim.game.rng, rng_before);
}

#[test]
fn visibility_contacts_use_unit_detection_and_stable_first_viewer_order() {
    let mut rules = stock_ruleset();
    // Keep the scout from initiating contact while it is two tiles away.
    rules.units.get_mut("scout").unwrap().sight = 1;
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let first = PlayerId(0);
    let second = PlayerId(1);
    let city_state = PlayerId(2);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let capital = found_city_state_capital(&mut sim, city_state);
    let Simulator { rules, mut game } = sim;
    let scout = game.players.get(city_state).unwrap().units[0];
    let center = game.cities.get(capital).unwrap().plot;
    let initial_viewer = game
        .board
        .ids()
        .find(|&plot| game.board.distance(center, plot).unwrap() >= 8)
        .unwrap();
    let concealed_plot = game
        .board
        .ids()
        .find(|&plot| game.board.distance(initial_viewer, plot) == Some(2))
        .unwrap();
    let adjacent_to_scout = game
        .board
        .neighbors(concealed_plot)
        .into_iter()
        .find(|&plot| game.board.distance(initial_viewer, plot) == Some(1))
        .unwrap();
    let adjacent_to_city = game.board.neighbors(center)[0];
    game.board.clear_rivers();
    for tile in &mut game.board.plots {
        tile.feature = None;
        tile.hills = false;
        tile.terrain = Terrain::Grassland;
    }
    game.systems.geography = Default::default();
    game.systems.diplomacy.first_meet_envoys.clear();
    game.systems
        .diplomacy
        .city_states
        .get_mut(&city_state)
        .unwrap()
        .quests
        .clear();
    for (_, player) in game.players.iter_mut() {
        player.met.clear();
        player.envoys.clear();
    }
    for (_, unit) in game.units.iter_mut() {
        if unit.owner == city_state {
            unit.kind = "scout".into();
            unit.plot = concealed_plot;
            unit.promotions.insert("camouflage".into());
        } else {
            unit.plot = initial_viewer;
        }
    }
    // The authored map and units need a fixed stream for their first-contact quests.
    game.rng.gameplay = Rng::stock_gameplay(1206);
    let rng = game.rng.clone();
    visibility::refresh_visibility(&rules, &mut game);
    for viewer in [first, second] {
        let player = game.players.get(viewer).unwrap();
        assert!(player.visible.contains(&concealed_plot));
        assert!(!visibility::unit_visible(&rules, &game, viewer, scout));
        assert!(!player.met.contains(&city_state));
    }
    assert!(game.systems.diplomacy.first_meet_envoys.is_empty());
    assert_eq!(game.rng, rng);

    for (_, unit) in game.units.iter_mut() {
        match unit.owner {
            id if id == first => unit.plot = adjacent_to_city,
            id if id == second => unit.plot = adjacent_to_scout,
            _ => {}
        }
    }
    let mut expected_gameplay = rng.gameplay;
    // Each viewer draws a quest kind and a Great Person class in viewer order.
    for _ in 0..4 {
        expected_gameplay.next_u64();
    }
    for _ in 0..2 {
        visibility::refresh_visibility(&rules, &mut game);
        let first_viewer = game.players.get(first).unwrap();
        let second_viewer = game.players.get(second).unwrap();
        assert!(first_viewer.visible.contains(&center));
        assert!(!second_viewer.visible.contains(&center));
        assert!(visibility::unit_visible(&rules, &game, second, scout));
        assert!(first_viewer.met.contains(&city_state));
        assert!(second_viewer.met.contains(&city_state));
        let issuer = game.players.get(city_state).unwrap();
        assert!(issuer.met.contains(&first));
        assert!(issuer.met.contains(&second));
        assert_eq!(game.systems.diplomacy.first_meet_envoys[&city_state], first);
        assert_eq!(first_viewer.envoys[&city_state], 1);
        assert!(!second_viewer.envoys.contains_key(&city_state));
        let quests = &game.systems.diplomacy.city_states[&city_state].quests;
        assert_eq!(quests[&first], Quest::RecruitGreatPerson(Class::Scientist));
        assert_eq!(quests[&second], Quest::RecruitGreatPerson(Class::General));
        assert_eq!(game.rng.gameplay, expected_gameplay);
        assert_eq!(game.rng.map, rng.map);
        assert_eq!(game.rng.policy, rng.policy);
    }
}

#[test]
fn invalid_generation_config_is_an_error() {
    let rules = stock_ruleset();
    assert!(
        new_game(
            &rules,
            GameConfig {
                width: 0,
                ..GameConfig::default()
            }
        )
        .is_err()
    );
    assert!(
        new_game(
            &rules,
            GameConfig {
                major_players: 0,
                ..GameConfig::default()
            }
        )
        .is_err()
    );
    assert!(
        new_game(
            &rules,
            GameConfig {
                width: u32::MAX,
                height: u32::MAX,
                ..GameConfig::default()
            }
        )
        .is_err()
    );
}

#[test]
fn derived_economy_obeys_catalog_and_active_modifiers() {
    let rules = stock_ruleset();
    let (mut game, city) = founded_city_state_game(&rules);
    let owner = game.cities.get(city).unwrap().owner;
    game.cities.get_mut(city).unwrap().amenities_bonus = 1;
    let before = query::city_yields(&rules, &game, city);
    let housing = query::housing(&rules, &game, city);
    game.players
        .get_mut(owner)
        .unwrap()
        .policies
        .insert("urban_planning".into());
    game.players
        .get_mut(owner)
        .unwrap()
        .civics
        .insert("code_of_laws".into());
    // The stock City-State Production modifier halves Urban Planning's raw bonus.
    assert_eq!(
        query::city_yields(&rules, &game, city).production,
        before.production + 50
    );
    game.players.get_mut(owner).unwrap().government = "monarchy".into();
    game.players.get_mut(owner).unwrap().government_history =
        c6_sim::government::initial_history(&game.players.get_mut(owner).unwrap().government);
    game.players
        .get_mut(owner)
        .unwrap()
        .last_adopted_government_by_tier = c6_sim::government::initial_tier_history(
        &rules,
        &game.players.get_mut(owner).unwrap().government,
    );
    // Monarchy has no flat Housing grant in a city without operational walls.
    assert_eq!(query::housing(&rules, &game, city), housing);
    let center = game
        .cities
        .get(city)
        .unwrap()
        .districts
        .iter()
        .copied()
        .find(|id| game.districts.get(*id).unwrap().kind == DistrictKind::CityCenter)
        .unwrap();
    for (level, wall) in ["ancient_walls", "medieval_walls", "renaissance_walls"]
        .into_iter()
        .enumerate()
    {
        game.districts
            .get_mut(center)
            .unwrap()
            .buildings
            .install(wall.into());
        assert_eq!(
            query::housing(&rules, &game, city),
            housing + level as i32 + 1
        );
    }
    game.districts
        .get_mut(center)
        .unwrap()
        .buildings
        .set_pillaged("renaissance_walls", true);
    assert_eq!(query::housing(&rules, &game, city), housing + 2);
    assert!(query::can_research(&rules, &game, owner, "pottery", false));
    assert!(!query::can_research(&rules, &game, owner, "writing", false));
    let player = game.players.get_mut(owner).unwrap();
    player.technologies.insert("pottery".into());
    assert!(query::can_research(&rules, &game, owner, "writing", false));
}

#[test]
fn theater_adjacency_counts_actual_wonder_tiles_and_respects_placement() {
    let mut rules = stock_ruleset();
    let (mut game, city) = founded_city_state_game(&rules);
    let center = game.cities.get(city).unwrap().plot;
    let neighbors = game.board.neighbors(center);
    for n in &neighbors {
        let p = game.board.get_mut(*n).unwrap();
        p.district = None;
        p.wonder = None;
    }
    game.world.wonders.insert(WonderKind::Pyramids, city);
    assert_eq!(
        query::district_adjacency(&rules, &game, center, DistrictKind::TheaterSquare),
        c6_sim::yields::Yields::ZERO
    );
    let wonder = neighbors[0];
    game.board.get_mut(wonder).unwrap().wonder = Some(WonderKind::Pyramids);
    assert_eq!(
        query::district_adjacency(&rules, &game, center, DistrictKind::TheaterSquare),
        rules.districts[DistrictKind::TheaterSquare]
            .adjacency
            .scale_percent(200)
    );
    assert_eq!(
        query::tile_yields(&rules, &game, wonder),
        c6_sim::yields::Yields::ZERO
    );
    assert!(!query::workable_plots(&game, city).contains(&wonder));
    let def = rules
        .districts
        .get_mut(DistrictKind::TheaterSquare)
        .unwrap();
    def.requirements = Default::default();
    def.population_required = 0;
    def.specialty = false;
    assert!(
        query::can_place_district(&rules, &game, city, wonder, DistrictKind::TheaterSquare)
            .is_err()
    );
}

#[test]
fn completed_trade_routes_stop_income_and_keep_the_live_trader() {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let owner = PlayerId(0);
    game.systems.geography = Default::default();
    let mut cities = Vec::new();
    for plot in [PlotId(0), PlotId(2)] {
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            population: 1,
            territory: [plot].into(),
            hp: 200,
            loyalty: 100,
            ..City::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(city);
        let capital = game.players.get(owner).unwrap().capital.is_none();
        let center = game.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..Default::default()
        });
        let c = game.cities.get_mut(city).unwrap();
        c.districts.push(center);
        if capital {
            game.players.get_mut(owner).unwrap().capital = Some(city);
        }
        let tile = game.board.get_mut(plot).unwrap();
        tile.city = Some(city);
        tile.district = Some(center);
        cities.push(city);
    }
    for plot in [PlotId(0), PlotId(1), PlotId(2)] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        tile.feature = None;
        tile.owner = Some(owner);
    }
    let known: Vec<_> = game
        .board
        .ids()
        .map(|id| (id, game.board.get(id).unwrap().clone()))
        .collect();
    let p = game.players.get_mut(owner).unwrap();
    p.discovered.extend(known.iter().map(|(id, _)| *id));
    p.known_plots.extend(known);
    let baseline = query::city_yields(&rules, &game, cities[0]);
    let trader = game.units.insert(Unit {
        owner,
        kind: "trader".into(),
        plot: PlotId(1),
        hp: 100,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(trader);
    let route = game.trade_routes.insert(TradeRoute {
        path_domains: Vec::new(),
        owner,
        origin: cities[0],
        destination: cities[1],
        trader,
        path: vec![PlotId(0), PlotId(1), PlotId(2)],
        path_index: 1,
        returning: true,
        elapsed_turns: 23,
        started_turn: None,
    });
    let expected =
        c6_sim::trade::route_yields(&rules, &game, game.trade_routes.get(route).unwrap());
    assert_ne!(expected, c6_sim::yields::Yields::ZERO);
    assert_eq!(
        query::city_yields(&rules, &game, cities[0]),
        baseline + expected
    );
    c6_sim::trade::on_player_turn(&rules, &mut game, owner);
    assert!(!game.trade_routes.contains(route));
    assert_eq!(query::city_yields(&rules, &game, cities[0]), baseline);
    assert_eq!(game.units.get(trader).unwrap().plot, PlotId(0));
    assert!(game.players.get(owner).unwrap().units.contains(&trader));
}

#[test]
fn trade_capacity_applies_global_and_active_local_sources_once() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};
    let mut rules = stock_ruleset();
    let (mut game, city) = founded_city_state_game(&rules);
    let owner = game.cities.get(city).unwrap().owner;
    assert_eq!(query::trade_capacity(&rules, &game, owner), 0);
    game.players
        .get_mut(owner)
        .unwrap()
        .civics
        .insert("foreign_trade".into());
    assert_eq!(query::trade_capacity(&rules, &game, owner), 1);
    // A synthetic global modifier isolates accumulation from named policy balance.
    game.players
        .get_mut(owner)
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Player,
            condition: Condition::Always,
            effect: Effect::TradeCapacity(3),
        });
    assert_eq!(query::trade_capacity(&rules, &game, owner), 4);
    // More cities must not multiply an empire-wide contribution.
    let extra_plot = game
        .board
        .ids()
        .find(|plot| {
            game.board.get(*plot).is_some_and(|t| {
                t.owner.is_none() && t.city.is_none() && t.district.is_none() && t.wonder.is_none()
            })
        })
        .unwrap();
    let extra = game.cities.insert(City {
        owner,
        founder: owner,
        plot: extra_plot,
        population: 1,
        hp: 200,
        loyalty: 100,
        territory: [extra_plot].into(),
        ..City::default()
    });
    let center = game.districts.insert(District {
        city: extra,
        kind: DistrictKind::CityCenter,
        plot: extra_plot,
        ..Default::default()
    });
    game.cities.get_mut(extra).unwrap().districts.push(center);
    let tile = game.board.get_mut(extra_plot).unwrap();
    tile.city = Some(extra);
    tile.district = Some(center);
    tile.owner = Some(owner);
    tile.terrain = Terrain::Grassland;
    game.players.get_mut(owner).unwrap().cities.push(extra);
    assert_eq!(query::trade_capacity(&rules, &game, owner), 4);
    let district_plot = game
        .board
        .ids()
        .find(|plot| {
            game.board.get(*plot).is_some_and(|t| {
                t.owner.is_none() && t.city.is_none() && t.district.is_none() && t.wonder.is_none()
            })
        })
        .unwrap();
    let district = game.districts.insert(District {
        city,
        kind: DistrictKind::CommercialHub,
        plot: district_plot,
        buildings: ["market".into()].into(),
        ..District::default()
    });
    let c = game.cities.get_mut(city).unwrap();
    c.districts.push(district);
    c.territory.insert(district_plot);
    let tile = game.board.get_mut(district_plot).unwrap();
    tile.district = Some(district);
    tile.owner = Some(owner);
    tile.terrain = Terrain::Grassland;
    // The installed Market supplies the city slot; an empty district supplies none.
    assert_eq!(query::trade_capacity(&rules, &game, owner), 5);
    game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(query::trade_capacity(&rules, &game, owner), 4);
    game.districts.get_mut(district).unwrap().pillaged = false;
    game.districts.get_mut(district).unwrap().buildings = Default::default();
    assert_eq!(query::trade_capacity(&rules, &game, owner), 4);
    rules
        .wonders
        .get_mut(WonderKind::Pyramids)
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Player,
            condition: Condition::Always,
            effect: Effect::TradeCapacity(4),
        });
    game.world.wonders.insert(WonderKind::Pyramids, city);
    assert_eq!(query::trade_capacity(&rules, &game, owner), 8);
    game.world.wonders.clear();
    game.players.get_mut(owner).unwrap().modifiers.clear();
    game.players.get_mut(owner).unwrap().policies.clear();
    game.players.get_mut(owner).unwrap().government = "chiefdom".into();
    game.players.get_mut(owner).unwrap().government_history =
        c6_sim::government::initial_history(&game.players.get_mut(owner).unwrap().government);
    game.players
        .get_mut(owner)
        .unwrap()
        .last_adopted_government_by_tier = c6_sim::government::initial_tier_history(
        &rules,
        &game.players.get_mut(owner).unwrap().government,
    );
    assert_eq!(query::trade_capacity(&rules, &game, owner), 1);
    game.players
        .get_mut(owner)
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Player,
            condition: Condition::HasTechnology("pottery".into()),
            effect: Effect::TradeCapacity(3),
        });
    assert_eq!(query::trade_capacity(&rules, &game, owner), 1);
    game.players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("pottery".into());
    assert_eq!(query::trade_capacity(&rules, &game, owner), 4);
}

#[test]
fn unit_modifiers_include_owned_wonders_and_unpillaged_buildings_once() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};
    let mut rules = stock_ruleset();
    let (mut game, city) = founded_city_state_game(&rules);
    let owner = game.cities.get(city).unwrap().owner;
    let unit = game.players.get(owner).unwrap().units[0];
    let baseline = query::unit_stats(&rules, &game, unit).unwrap().movement;
    rules
        .wonders
        .get_mut(WonderKind::GreatLighthouse)
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Unit,
            condition: Condition::Always,
            effect: Effect::Movement(2),
        });
    game.world.wonders.insert(WonderKind::GreatLighthouse, city);
    assert_eq!(
        query::unit_stats(&rules, &game, unit).unwrap().movement,
        baseline.with_whole_bonus(2)
    );
    rules
        .buildings
        .get_mut("market")
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Unit,
            condition: Condition::Always,
            effect: Effect::Movement(1),
        });
    let district = game.districts.insert(District {
        city,
        kind: DistrictKind::CommercialHub,
        buildings: ["market".into()].into(),
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    assert_eq!(
        query::unit_stats(&rules, &game, unit).unwrap().movement,
        baseline.with_whole_bonus(3)
    );
    game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(
        query::unit_stats(&rules, &game, unit).unwrap().movement,
        baseline.with_whole_bonus(3)
    );
    game.world.wonders.clear();
    assert_eq!(
        query::unit_stats(&rules, &game, unit).unwrap().movement,
        baseline.with_whole_bonus(1)
    );
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("market", true);
    assert_eq!(
        query::unit_stats(&rules, &game, unit).unwrap().movement,
        baseline
    );
}
