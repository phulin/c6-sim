//! Weighted round-boundary disaster selection and placement.
use super::*;
use super::{carbon::temperature_change, disasters::stock_storm_origin_eligible};
use crate::{rng::Rng, setup::GameSpeed};

#[derive(Clone, Copy)]
struct WeatherDefinition {
    kind: DisasterKind,
    severity: u32,
    occurrence_tenths: [u32; 5],
    warming_per_degree: u32,
}

fn weather_definitions() -> impl Iterator<Item = WeatherDefinition> {
    use DisasterKind::*;
    let variants = [
        (Blizzard, [2, 5, 8, 10, 5], [0, 1, 2, 5, 10]),
        (Sandstorm, [2, 5, 8, 10, 5], [0, 1, 2, 5, 10]),
        (Tornado, [4, 10, 15, 20, 10], [0, 2, 3, 10, 20]),
        (Hurricane, [4, 10, 15, 20, 10], [0, 2, 3, 10, 20]),
        (Drought, [6, 15, 23, 30, 15], [0, 3, 5, 15, 30]),
    ];
    variants.into_iter().flat_map(|(kind, weak, strong)| {
        [
            WeatherDefinition {
                kind,
                severity: 1,
                occurrence_tenths: weak.map(|n| n * 10),
                warming_per_degree: 0,
            },
            WeatherDefinition {
                kind,
                severity: 3,
                occurrence_tenths: strong.map(|n| n * 10),
                warming_per_degree: 50,
            },
        ]
    })
}

// The definitions are Moderate Flood, Major Flood and 1000 Year Flood in world draw order.
const FLOOD_OCCURRENCES_TENTHS: [[i64; 5]; 3] = [
    [10, 15, 20, 30, 15],
    [6, 10, 15, 20, 20],
    [0, 6, 10, 15, 30],
];

fn flood_entries(game: &Game, temperature: f32) -> Vec<(WorldEvent, i64)> {
    let names = &game.systems.geography.river_names;
    let rivers: Vec<_> = game
        .board
        .rivers()
        .filter(|(river, _)| names.contains_key(river))
        .filter_map(|(river, floodplains)| Some((river, *floodplains.first()?)))
        .collect();
    if rivers.is_empty() {
        return Vec::new();
    }

    let previous_floods: BTreeSet<_> = game
        .systems
        .environment
        .events
        .iter()
        .filter_map(|event| match *event {
            Event::Disaster {
                kind: DisasterKind::Flood,
                river: Some(river),
                severity,
                ..
            } => Some((river, severity)),
            _ => None,
        })
        .collect();
    let intensity = usize::from(u8::from(game.systems.environment.disaster_intensity));
    let mut entries = Vec::new();
    for (index, occurrences) in FLOOD_OCCURRENCES_TENTHS.iter().enumerate() {
        let base = occurrences[intensity];
        if base == 0 {
            continue;
        }
        let severity = index as u32 + 1;
        for &(river, epicenter) in &rivers {
            let adjusted = if previous_floods.contains(&(river, severity)) {
                base
            } else {
                base * 130 / 100
            };
            let warming = (adjusted as f32 * 20.0 * temperature) as i64 / 100;
            entries.push((
                WorldEvent::Flood {
                    river,
                    epicenter,
                    severity,
                },
                adjusted + warming,
            ));
        }
    }
    entries
}

impl WeatherDefinition {
    fn weight(self, game: &Game, temperature: f32) -> Option<i64> {
        const STANDARD_AREA: u64 = 84 * 54;
        let intensity = usize::from(u8::from(game.systems.environment.disaster_intensity));
        let occurrences = self.occurrence_tenths[intensity];
        if occurrences == 0 {
            return None;
        }
        let area = u64::from(game.board.width) * u64::from(game.board.height);
        let base = i64::try_from(u64::from(occurrences).checked_mul(area)? / STANDARD_AREA).ok()?;
        let warming = (base as f32 * self.warming_per_degree as f32 * temperature) as i64 / 100;
        base.checked_add(warming)
    }

    fn select(self, game: &mut Game) -> SelectedEvent {
        let severity = self.severity;
        if self.kind == DisasterKind::Drought {
            let placement = DroughtPlacement::new(game);
            let footprints = game
                .board
                .ids()
                .filter_map(|plot| placement.footprint(plot))
                .collect();
            match draw_location(&mut game.rng.gameplay, footprints) {
                Some(footprint) => SelectedEvent::Drought {
                    severity,
                    footprint,
                },
                None => SelectedEvent::DroughtWithoutOrigin { severity },
            }
        } else {
            let kind = self.kind;
            let locations = game
                .board
                .ids()
                .filter(|&plot| stock_storm_origin_eligible(game, kind, severity, plot))
                .collect();
            match draw_location(&mut game.rng.gameplay, locations) {
                Some(plot) => {
                    SelectedEvent::Disaster(DisasterOccurrence::new(kind, plot, severity))
                }
                None => SelectedEvent::StormWithoutOrigin { kind, severity },
            }
        }
    }
}

fn draw_location<T>(rng: &mut Rng, mut locations: Vec<T>) -> Option<T> {
    if locations.is_empty() {
        return None;
    }
    let index = rng.native_below(locations.len() as u16) as usize;
    Some(locations.swap_remove(index))
}

#[derive(Clone, Copy)]
enum WorldEvent {
    Weather(WeatherDefinition),
    Flood {
        river: RiverId,
        epicenter: PlotId,
        severity: u32,
    },
    Eruption {
        plot: PlotId,
        severity: u32,
    },
    Reactor {
        severity: u32,
        plot: PlotId,
    },
    SeaLevel(u8),
}

pub(super) enum SelectedEvent {
    Disaster(DisasterOccurrence),
    Drought {
        severity: u32,
        footprint: DroughtFootprint,
    },
    StormWithoutOrigin {
        kind: DisasterKind,
        severity: u32,
    },
    DroughtWithoutOrigin {
        severity: u32,
    },
    SeaLevel(u8),
}

fn draw_world_ticket<'a, T>(
    rng: &mut Rng,
    entries: &'a [(T, i64)],
    total_floor: i64,
) -> Option<&'a T> {
    if entries.is_empty() {
        return None;
    }
    let total: i128 = entries.iter().map(|(_, weight)| i128::from(*weight)).sum();
    // The positive unused part is the final no-event ticket.
    let upper = total.max(i128::from(total_floor));
    let mut ticket = i128::from(rng.native_below(upper as u16));
    for (entry, weight) in entries {
        ticket -= i128::from(*weight);
        if ticket < 0 {
            return Some(entry);
        }
    }
    None
}

fn ordinary_entries(game: &Game) -> Vec<(WorldEvent, i64)> {
    let temperature = temperature_change(game);
    let weather_entry = |event: WeatherDefinition| {
        Some((WorldEvent::Weather(event), event.weight(game, temperature)?))
    };
    let mut entries = flood_entries(game, temperature);
    entries.extend(
        volcanoes::eruption_tickets(game)
            .into_iter()
            .map(|(plot, severity, weight)| (WorldEvent::Eruption { plot, severity }, weight)),
    );
    entries.extend(
        weather_definitions()
            .filter(|event| event.kind != DisasterKind::Drought)
            .filter_map(weather_entry),
    );
    for severity in 1..=3 {
        entries.extend(game.districts.iter().filter_map(|(id, district)| {
            if !district.buildings.is_unpillaged(reactors::NUCLEAR_PLANT) {
                return None;
            }
            let weight = i64::try_from(reactors::accident_weight(game, id, severity)?).ok()?;
            Some((
                WorldEvent::Reactor {
                    severity,
                    plot: district.plot,
                },
                weight,
            ))
        }));
    }
    entries.extend(
        weather_definitions()
            .filter(|event| event.kind == DisasterKind::Drought)
            .filter_map(weather_entry),
    );
    entries
}

pub(super) fn draw_world_event(game: &mut Game, sea_level: Option<u8>) -> Option<SelectedEvent> {
    let speed = disaster_speed(game);
    let opening = game.world.start_era.opening_turn(speed);
    if game.turn <= opening {
        return None;
    }
    let expected_turns = expected_game_turns(game, speed, opening);
    volcanoes::update_volcano_activity(game, expected_turns);
    let (entries, total_floor) = if let Some(phase) = sea_level {
        // No ordinary candidates or no-event tickets compete with a due rise.
        (vec![(WorldEvent::SeaLevel(phase), 1)], 0)
    } else {
        let total_floor = i64::from(expected_turns) * 10;
        (ordinary_entries(game), total_floor)
    };
    let occurrence = match *draw_world_ticket(&mut game.rng.gameplay, &entries, total_floor)? {
        WorldEvent::Weather(event) => return Some(event.select(game)),
        WorldEvent::Flood {
            river,
            epicenter,
            severity,
        } => DisasterOccurrence {
            kind: DisasterKind::Flood,
            epicenter,
            severity,
            river: Some(river),
        },
        WorldEvent::Eruption { plot, severity } => {
            DisasterOccurrence::new(DisasterKind::Volcano, plot, severity)
        }
        WorldEvent::Reactor { severity, plot } => {
            DisasterOccurrence::new(DisasterKind::NuclearAccident, plot, severity)
        }
        WorldEvent::SeaLevel(phase) => return Some(SelectedEvent::SeaLevel(phase)),
    };
    Some(SelectedEvent::Disaster(occurrence))
}

fn disaster_speed(game: &Game) -> GameSpeed {
    match speed_percent(game) {
        50 => GameSpeed::Online,
        67 => GameSpeed::Quick,
        150 => GameSpeed::Epic,
        300 => GameSpeed::Marathon,
        _ => GameSpeed::Standard,
    }
}

pub(super) fn disaster_opening_turn(game: &Game) -> u32 {
    game.world.start_era.opening_turn(disaster_speed(game))
}

fn expected_game_turns(game: &Game, speed: GameSpeed, opening: u32) -> u32 {
    game.world
        .finite_turn_limit()
        .and_then(|end| end.get().checked_sub(opening))
        .filter(|&duration| duration > 0)
        .unwrap_or_else(|| speed.default_turn_limit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ResourceKind;
    use crate::{
        geography::NaturalWonder,
        hex::Board,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn world_ticket_narrows_the_complete_signed_weight_and_skips_empty_pools() {
        let mut rng = Rng::stock_gameplay(0);
        assert!(draw_world_ticket::<WorldEvent>(&mut rng, &[], 5000).is_none());
        assert_eq!(rng.state, 0);
        let entries = [
            (WorldEvent::SeaLevel(1), -4),
            (WorldEvent::SeaLevel(2), 5),
            (WorldEvent::SeaLevel(3), 65_535),
        ];
        assert!(matches!(
            draw_world_ticket(&mut rng, &entries, 10),
            Some(WorldEvent::SeaLevel(2))
        ));
        assert_eq!(rng.state, 0x3039);
    }

    #[test]
    fn large_storm_origins_require_a_complete_first_ring_and_matching_terrain() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let origin = PlotId(5);
        let edge = PlotId(4);
        for (kind, terrain, adjacent_terrain, feature) in [
            (DisasterKind::Blizzard, Terrain::Snow, Terrain::Tundra, None),
            (
                DisasterKind::Hurricane,
                Terrain::Ocean,
                Terrain::Ocean,
                Some(Feature::Ice),
            ),
        ] {
            for wrap in [false, true] {
                game.board = Board::new(4, 4, wrap, Plot::default());
                let tile = game.board.get_mut(origin).unwrap();
                tile.terrain = terrain;
                tile.feature = feature;
                assert!(stock_storm_origin_eligible(&game, kind, 1, origin));
                assert!(!stock_storm_origin_eligible(&game, kind, 3, origin));

                let tile = game.board.get_mut(edge).unwrap();
                tile.terrain = adjacent_terrain;
                tile.hills = kind == DisasterKind::Blizzard;
                tile.feature = feature;
                assert!(stock_storm_origin_eligible(&game, kind, 3, origin));
                assert!(stock_storm_origin_eligible(&game, kind, 1, edge));
                assert_eq!(stock_storm_origin_eligible(&game, kind, 3, edge), wrap);
            }

            game.board = Board::new(1, 3, true, Plot::default());
            let origin = PlotId(1);
            let tile = game.board.get_mut(origin).unwrap();
            tile.terrain = terrain;
            tile.feature = feature;
            assert_eq!(game.board.neighbors(origin).len(), 2);
            assert!(stock_storm_origin_eligible(&game, kind, 3, origin));
        }
    }

    #[test]
    fn base_world_definitions_keep_flood_eruption_storm_reactor_and_drought_order() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(84, 54, false, Plot::default());
        game.systems.geography.wonders.clear();
        game.systems.environment.hazards.clear();
        game.systems.environment.events.clear();
        game.systems.environment.disaster_intensity = DisasterIntensity::Moderate;
        assert!(
            geography::place_wonder(
                &mut game,
                NaturalWonder::MountKilimanjaro,
                [PlotId(7)].into()
            )
            .is_ok()
        );
        assert!(
            geography::place_wonder(&mut game, NaturalWonder::MountVesuvius, [PlotId(8)].into())
                .is_ok()
        );
        let plot = PlotId(4);
        game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
        game.systems
            .environment
            .hazards
            .entry(plot)
            .or_default()
            .volcano = true;
        let mut site = VolcanoSite::new(plot);
        site.discoverer = Some(game.active_player);
        site.name_ordinal = Some(0);
        site.active_since = Some(1);
        game.systems.environment.volcano_sites = Some(vec![site]);

        let mut district = District {
            plot: PlotId(11),
            ..Default::default()
        };
        district.buildings.install(reactors::NUCLEAR_PLANT.into());
        let reactor = game.districts.insert(district);
        game.systems.environment.reactor_age.insert(reactor, 31);
        let river = RiverId(11);
        add_river(&mut game, river, PlotId(0), [PlotId(0)]);
        name_rivers(&rules, &mut game, vec![river]);
        use DisasterKind::*;
        assert_eq!(
            ordinary_entries(&game)
                .into_iter()
                .map(|(event, _)| match event {
                    WorldEvent::Weather(event) => (event.kind, event.severity),
                    WorldEvent::Flood { severity, .. } => (Flood, severity),
                    WorldEvent::Eruption { severity, .. } => (Volcano, severity),
                    WorldEvent::Reactor { severity, .. } => (NuclearAccident, severity),
                    WorldEvent::SeaLevel(_) => unreachable!(),
                })
                .collect::<Vec<_>>(),
            [
                (Flood, 1),
                (Flood, 2),
                (Flood, 3),
                (Volcano, 1),
                (Volcano, 2),
                (Volcano, 3),
                (Volcano, 1),
                (Volcano, 2),
                (Volcano, 3),
                (Blizzard, 1),
                (Blizzard, 3),
                (Sandstorm, 1),
                (Sandstorm, 3),
                (Tornado, 1),
                (Tornado, 3),
                (Hurricane, 1),
                (Hurricane, 3),
                (NuclearAccident, 1),
                (NuclearAccident, 2),
                (NuclearAccident, 3),
                (Drought, 1),
                (Drought, 3),
            ],
        );
    }

    fn add_river(
        game: &mut Game,
        river: RiverId,
        bank: PlotId,
        floodplains: impl IntoIterator<Item = PlotId>,
    ) {
        let other_bank = game.board.neighbors(bank)[0];
        assert!(game.board.set_river_id(bank, other_bank, river));
        assert!(game.board.set_river_floodplains(river, floodplains));
    }

    fn name_rivers(rules: &Ruleset, game: &mut Game, rivers: Vec<RiverId>) {
        let actor = game.active_player;
        geography::river_names::discover(rules, game, actor, rivers);
    }

    fn flood_test_game(rules: &Ruleset, width: u32, height: u32) -> Game {
        let mut game = new_game(rules, GameConfig::default()).unwrap();
        game.board = Board::new(width, height, false, Plot::default());
        game.systems.geography.wonders.clear();
        game.systems.geography.river_names.clear();
        game.systems.environment.hazards.clear();
        game.systems.environment.events.clear();
        game.systems.environment.volcano_sites = Some(Vec::new());
        game.turn = disaster_opening_turn(&game) + 1;
        game.world.turn_limit = game.turn;
        game
    }

    fn flood_tickets(game: &Game) -> Vec<(RiverId, PlotId, u32, i64)> {
        ordinary_entries(game)
            .into_iter()
            .filter_map(|(event, weight)| match event {
                WorldEvent::Flood {
                    river,
                    epicenter,
                    severity,
                } => Some((river, epicenter, severity, weight)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn scheduled_flood_uses_one_lottery_draw_and_the_rivers_first_stored_floodplain() {
        let rules = Ruleset::stock();
        let mut game = flood_test_game(&rules, 8, 6);
        let shared = PlotId(25);
        let first_bank = PlotId(20);
        let second_bank = PlotId(18);
        let first = RiverId(11);
        let second = RiverId(2);
        let banks = game.board.neighbors(shared);
        assert!(game.board.set_river_id(shared, banks[0], first));
        assert!(game.board.set_river_id(shared, banks[1], second));
        assert!(
            game.board
                .set_river_floodplains(first, [first_bank, shared])
        );
        assert!(
            game.board
                .set_river_floodplains(second, [shared, second_bank])
        );
        for plot in [shared, first_bank, second_bank] {
            game.board.get_mut(plot).unwrap().feature = Some(Feature::Floodplains);
        }
        name_rivers(&rules, &mut game, vec![second, first]);
        assert_eq!(game.board.first_floodplain_river(shared), Some(first));
        assert_eq!(
            flood_tickets(&game),
            [
                (first, first_bank, 1, 26),
                (second, shared, 1, 26),
                (first, first_bank, 2, 19),
                (second, shared, 2, 19),
                (first, first_bank, 3, 13),
                (second, shared, 3, 13),
            ],
        );

        game.rng.gameplay = Rng::stock_gameplay(1);
        let mut expected = game.rng.gameplay.clone();
        // The flood entries total 116 and the small board's weather adds 4.
        assert_eq!(expected.native_below(120), 30);
        // Moderate Flood rolls two structural rows across both selected plots.
        for _ in 0..4 {
            expected.native_below(100);
        }
        on_round(&rules, &mut game);
        assert_eq!(
            game.systems.environment.events.last(),
            Some(&Event::Disaster {
                turn: game.turn,
                kind: DisasterKind::Flood,
                epicenter: shared,
                severity: 1,
                affected: vec![second_bank, shared],
                river: Some(second),
            }),
        );
        assert_eq!(river_flood_count(&game, first), 0);
        assert_eq!(river_flood_count(&game, second), 1);
        assert_eq!(game.rng.gameplay, expected);
    }

    #[test]
    fn flood_tickets_require_a_name_and_stored_floodplains() {
        let rules = Ruleset::stock();
        let mut game = flood_test_game(&rules, 8, 6);
        let unnamed = RiverId(7);
        let empty = RiverId(3);
        let named = RiverId(8);
        let unnamed_bank = PlotId(12);
        let named_bank = PlotId(32);
        add_river(&mut game, unnamed, unnamed_bank, [unnamed_bank]);
        add_river(&mut game, empty, PlotId(22), []);
        add_river(&mut game, named, named_bank, [named_bank]);
        game.board.get_mut(unnamed_bank).unwrap().feature = Some(Feature::Floodplains);
        name_rivers(&rules, &mut game, vec![empty, named]);

        game.systems.environment.disaster_intensity = DisasterIntensity::Minimal;
        assert_eq!(
            flood_tickets(&game),
            [(named, named_bank, 1, 13), (named, named_bank, 2, 7)],
        );
        assert!(!disaster_eligible(&game, DisasterKind::Flood, named_bank));
        assert!(disaster_eligible(&game, DisasterKind::Flood, unnamed_bank));
        assert!(resolve_river_flood(
            &rules,
            &mut game,
            unnamed,
            unnamed_bank,
            1
        ));
        assert_eq!(river_flood_count(&game, unnamed), 1);
    }

    #[test]
    fn flood_weights_use_each_severity_history_and_signed_temperature_without_area_scaling() {
        let rules = Ruleset::stock();
        for (width, height) in [(8, 6), (84, 54)] {
            let mut game = flood_test_game(&rules, width, height);
            let first = RiverId(11);
            let second = RiverId(2);
            let first_bank = PlotId(12);
            let second_bank = PlotId(20);
            add_river(&mut game, first, first_bank, [first_bank]);
            add_river(&mut game, second, second_bank, [second_bank]);
            name_rivers(&rules, &mut game, vec![first, second]);

            for (intensity, weights) in [
                (DisasterIntensity::Minimal, &[13, 13, 7, 7][..]),
                (DisasterIntensity::Light, &[19, 19, 13, 13, 7, 7][..]),
                (DisasterIntensity::Moderate, &[26, 26, 19, 19, 13, 13][..]),
                (DisasterIntensity::Heavy, &[39, 39, 26, 26, 19, 19][..]),
                (DisasterIntensity::Hyperreal, &[19, 19, 26, 26, 39, 39][..]),
            ] {
                game.systems.environment.disaster_intensity = intensity;
                assert_eq!(
                    flood_tickets(&game)
                        .into_iter()
                        .map(|(_, _, _, weight)| weight)
                        .collect::<Vec<_>>(),
                    weights,
                );
            }

            game.systems.environment.disaster_intensity = DisasterIntensity::Moderate;
            for (river, epicenter, severity) in [(first, first_bank, 2), (second, second_bank, 1)] {
                game.systems.environment.events.push(Event::Disaster {
                    turn: 1,
                    kind: DisasterKind::Flood,
                    epicenter,
                    severity,
                    affected: Vec::new(),
                    river: Some(river),
                });
            }
            game.turn = 300;
            game.map_size = crate::model::MapSize::Standard;
            let actor = game.active_player;
            for (co2, weights) in [
                (0, [26, 20, 15, 19, 13, 13]),
                (2_500_000, [32, 25, 18, 23, 16, 16]),
                (-6_500_000, [10, 7, 6, 7, 5, 5]),
                (-12_000_000, [-5, -4, -3, -3, -2, -2]),
            ] {
                game.systems.environment.emissions.insert(actor, co2);
                assert_eq!(
                    flood_tickets(&game)
                        .into_iter()
                        .map(|(_, _, _, weight)| weight)
                        .collect::<Vec<_>>(),
                    weights,
                );
            }
        }
    }

    #[test]
    fn scheduled_flood_records_an_ineligible_origin_and_great_bath_faith_without_damage() {
        let rules = Ruleset::stock();
        let mut game = flood_test_game(&rules, 8, 6);
        let river = RiverId(7);
        let stale_origin = PlotId(20);
        let bath = PlotId(12);
        add_river(&mut game, river, stale_origin, [stale_origin, bath]);
        name_rivers(&rules, &mut game, vec![river]);
        let city = game.cities.insert(City {
            territory: [bath].into(),
            ..Default::default()
        });
        game.world
            .wonders
            .insert(crate::model::WonderKind::GreatBath, city);
        let tile = game.board.get_mut(bath).unwrap();
        tile.wonder = Some(crate::model::WonderKind::GreatBath);
        tile.feature = Some(Feature::Floodplains);
        tile.road = crate::RouteTier::Ancient;

        assert!(!resolve_river_flood(
            &rules,
            &mut game,
            river,
            stale_origin,
            1
        ));
        assert!(game.systems.environment.events.is_empty());
        assert_eq!(river_flood_count(&game, river), 0);
        game.rng.gameplay = Rng::stock_gameplay(1);
        on_round(&rules, &mut game);
        assert_eq!(
            game.systems.environment.events.last(),
            Some(&Event::Disaster {
                turn: game.turn,
                kind: DisasterKind::Flood,
                epicenter: stale_origin,
                severity: 1,
                affected: Vec::new(),
                river: Some(river),
            }),
        );
        assert_eq!(river_flood_count(&game, river), 1);
        assert_eq!(great_bath_faith(&game, bath, game.board.get(bath)), 100);
        assert!(game.systems.environment.hazards.is_empty());
        assert!(!game.board.get(bath).unwrap().route_pillaged);

        let mut save = serde_json::to_value(&game).unwrap();
        save["systems"]["environment"]
            .as_object_mut()
            .unwrap()
            .remove("explicit_river_flood_history");
        let mut loaded: Game = serde_json::from_value(save).unwrap();
        initialize_river_flood_history(&mut loaded);
        assert_eq!(great_bath_faith(&loaded, bath, loaded.board.get(bath)), 100);
        assert_eq!(
            flood_tickets(&loaded),
            [
                (river, stale_origin, 1, 20),
                (river, stale_origin, 2, 19),
                (river, stale_origin, 3, 13)
            ],
        );
        loaded.board.get_mut(stale_origin).unwrap().feature = Some(Feature::Floodplains);
        assert_eq!(river_flood_protection_for(&loaded, river), (false, true));
        loaded.rng.gameplay = Rng::stock_gameplay(1);
        on_round(&rules, &mut loaded);
        assert_eq!(river_flood_count(&loaded, river), 2);
        assert_eq!(great_bath_faith(&loaded, bath, loaded.board.get(bath)), 200);
        assert!(!loaded.board.get(bath).unwrap().route_pillaged);
    }

    #[test]
    fn older_unnamed_rivers_load_for_direct_floods_without_joining_the_lottery() {
        let rules = Ruleset::stock();
        let mut game = flood_test_game(&rules, 8, 6);
        let origin = PlotId(20);
        let tile = game.board.get_mut(origin).unwrap();
        tile.river = true;
        tile.feature = Some(Feature::Floodplains);
        let save = serde_json::to_value(&game).unwrap();
        assert!(save["systems"]["geography"].get("river_names").is_none());
        let mut loaded: Game = serde_json::from_value(save).unwrap();

        assert!(flood_tickets(&loaded).is_empty());
        assert!(loaded.board.rivers().next().is_none());
        assert!(disaster_eligible(&loaded, DisasterKind::Flood, origin));
        resolve_disaster(&rules, &mut loaded, DisasterKind::Flood, origin, 2);
        assert!(matches!(
            loaded.systems.environment.events.last(),
            Some(Event::Disaster {
                kind: DisasterKind::Flood,
                epicenter,
                severity: 2,
                affected,
                river: None,
                ..
            }) if *epicenter == origin && affected.contains(&origin)
        ));
        assert!(flood_tickets(&loaded).is_empty());
    }

    #[test]
    fn enabled_strong_weather_weights_scale_with_signed_temperature() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(84, 54, true, Plot::default());
        game.map_size = crate::model::MapSize::Standard;
        let actor = game.active_player;
        for (co2, multiplier, strong_drought) in [
            (-6_000_000, -1, -25),
            (-2_000_000, 1, 25),
            (0, 2, 50),
            (2_000_000, 3, 75),
        ] {
            game.systems.environment.emissions.insert(actor, co2);
            let temperature = temperature_change(&game);
            let drought_weights: Vec<_> = weather_definitions()
                .filter(|event| event.kind == DisasterKind::Drought)
                .map(|event| event.weight(&game, temperature))
                .collect();
            assert_eq!(drought_weights, [Some(230), Some(strong_drought)]);
            for kind in [
                DisasterKind::Blizzard,
                DisasterKind::Sandstorm,
                DisasterKind::Hurricane,
                DisasterKind::Tornado,
            ] {
                let strong = weather_definitions()
                    .find(|event| event.kind == kind && event.severity == 3)
                    .unwrap();
                let base = strong.weight(&game, 0.0).unwrap();
                assert_eq!(
                    strong.weight(&game, temperature),
                    Some(base * multiplier / 2)
                );
            }
        }
        game.systems.environment.disaster_intensity = DisasterIntensity::Minimal;
        assert!(
            weather_definitions()
                .filter(|event| event.severity == 3)
                .all(|event| event.weight(&game, 10.0).is_none())
        );
    }

    #[test]
    fn scheduled_drought_placement_blocks_physical_river_edges_without_plot_flags() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(
            9,
            7,
            false,
            Plot {
                terrain: Terrain::Desert,
                ..Default::default()
            },
        );
        game.systems.geography.wonders.clear();
        let center = PlotId(31);
        let bank = PlotId(32);
        let opposite = PlotId(33);
        for plot in std::iter::once(center).chain(game.board.neighbors(center)) {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        assert!(game.board.set_river(bank, opposite, true));
        for plot in [bank, opposite] {
            game.board.get_mut(plot).unwrap().river = false;
        }

        let event = weather_definitions()
            .find(|event| event.kind == DisasterKind::Drought && event.severity == 3)
            .unwrap();
        let mut expected = game.rng.gameplay.clone();
        assert!(matches!(
            event.select(&mut game),
            SelectedEvent::DroughtWithoutOrigin { severity: 3 }
        ));
        assert_eq!(game.rng.gameplay, expected);

        assert!(game.board.set_river(bank, opposite, false));
        assert!(matches!(
            event.select(&mut game),
            SelectedEvent::Drought { severity: 3, .. }
        ));
        expected.native_below(1);
        assert_eq!(game.rng.gameplay, expected);
    }

    #[test]
    fn scheduled_drought_without_origin_records_only_attempt_history() {
        let rules = Ruleset::stock();
        let mut fixture = new_game(&rules, GameConfig::default()).unwrap();
        fixture.board = Board::new(
            84,
            54,
            false,
            Plot {
                terrain: Terrain::Desert,
                ..Default::default()
            },
        );
        fixture.systems.geography.wonders.clear();
        fixture.systems.environment.hazards.clear();
        fixture.systems.environment.events.clear();
        fixture.systems.environment.volcano_sites = Some(Vec::new());
        let opening = disaster_opening_turn(&fixture);
        fixture.turn = opening + 1;
        fixture.world.turn_limit = opening + 100;

        for (seed, ticket, severity) in [(3, 770, 1), (7, 798, 3)] {
            let mut game = fixture.clone();
            game.rng.gameplay = Rng::stock_gameplay(seed);
            let mut expected = game.rng.clone();
            assert_eq!(expected.gameplay.native_below(1000), ticket);
            let turn = game.turn;

            settle_round_random_events(&rules, &mut game, None);

            let history = [Event::DroughtWithoutOrigin { turn, severity }];
            assert_eq!(game.systems.environment.events, history);
            assert_eq!(game.rng, expected);
            assert!(game.systems.environment.hazards.is_empty());
            assert!(game.systems.environment.weather.is_empty());
            assert!(game.systems.environment.storm_tracks.is_empty());
            assert_eq!(game.systems.environment.climate_phase, 0);

            let mut loaded: Game =
                serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
            assert_eq!(loaded.systems.environment.events, history);
            assert!(validate_state(&rules, &loaded).is_ok());
            for (turn, severity) in [(turn + 1, severity), (turn, 2)] {
                loaded.systems.environment.events[0] =
                    Event::DroughtWithoutOrigin { turn, severity };
                assert_eq!(
                    validate_state(&rules, &loaded),
                    Err("invalid drought history without origin".into())
                );
            }

            let epicenter = PlotId(0);
            resolve_disaster(&rules, &mut game, DisasterKind::Drought, epicenter, 2);
            assert_eq!(
                game.systems.environment.events.last(),
                Some(&Event::Disaster {
                    turn,
                    kind: DisasterKind::Drought,
                    epicenter,
                    severity: 2,
                    affected: Vec::new(),
                    river: None,
                })
            );
            assert_eq!(game.rng, expected);
        }
    }

    #[test]
    fn signed_tickets_affect_the_draw_bound_and_later_entries() {
        let entries = [('a', -4), ('b', 6), ('c', 4)];
        let mut expected = Rng::new(0);
        assert_eq!(expected.below(10), Some(5));
        let mut rng = Rng::new(0);
        assert_eq!(draw_world_ticket(&mut rng, &entries, 10), Some(&'c'));
        assert_eq!(rng, expected);

        let mut expected = Rng::new(0);
        assert_eq!(expected.below(6), Some(1));
        let mut rng = Rng::new(0);
        assert_eq!(draw_world_ticket(&mut rng, &entries, 0), Some(&'b'));
        assert_eq!(rng, expected);
    }

    #[test]
    fn singleton_and_no_event_tickets_keep_their_boundaries() {
        let mut expected = Rng::new(0);
        assert_eq!(expected.below(10), Some(5));
        for (weight, choice) in [(5, None), (6, Some(&'a'))] {
            let mut rng = Rng::new(0);
            assert_eq!(draw_world_ticket(&mut rng, &[('a', weight)], 10), choice);
            assert_eq!(rng, expected);
        }
    }

    #[test]
    fn sea_level_admits_only_the_next_phase_and_replaces_the_weather_lottery() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.map_size = MapSize::Duel;
        let actor = living_majors(&game).next().unwrap().0;
        record_carbon_use(
            &mut game,
            actor,
            ResourceKind::Coal,
            1000,
            CarbonUsage::Building,
        );
        assert_eq!(climate_phase_for_emissions(&game), 7);
        game.systems.environment.disaster_intensity = DisasterIntensity::Minimal;
        let volcano = game
            .board
            .ids()
            .find(|&plot| volcanoes::ordinary_volcano(&game, plot))
            .unwrap();
        game.systems.geography.wonders.clear();
        for (&plot, hazard) in &mut game.systems.environment.hazards {
            hazard.volcano = plot == volcano;
        }
        let mut site = VolcanoSite::new(volcano);
        site.name_ordinal = Some(5);
        site.discoverer = Some(actor);
        game.systems.environment.volcano_sites = Some(vec![site]);
        game.world.turn_limit = disaster_opening_turn(&game) + 1;
        let mut expected = game.rng.gameplay.clone();
        crate::systems::settle_round_start(&rules, &mut game, true);
        assert_eq!(game.systems.environment.climate_phase, 0);
        assert_eq!(game.rng.gameplay, expected);

        for next in 1..=2 {
            game.turn += 1;
            let before = game.systems.environment.events.len();
            let phase = settle_round_climate(&mut game);
            assert_eq!(phase, Some(next));
            assert_eq!(game.systems.environment.climate_phase, next - 1);
            assert_eq!(game.systems.environment.events.len(), before);
            assert_eq!(game.rng.gameplay, expected);
            assert_eq!(expected.native_below(0), 0);
            assert_eq!(expected.native_below(1), 0);
            assert_eq!(expected.native_below(1), 0);
            settle_round_random_events(&rules, &mut game, phase);
            assert_eq!(game.systems.environment.climate_phase, next);
            assert_eq!(game.rng.gameplay, expected);
            let events = &game.systems.environment.events[before..];
            assert!(matches!(
                events.last(),
                Some(Event::SeaRise { phase, .. }) if *phase == next
            ));
            assert_eq!(events.len(), 1);
            let site = game.systems.environment.volcano_sites.as_ref().unwrap()[0];
            assert_eq!(
                site.active_since,
                if next == 1 { Some(game.turn) } else { None }
            );
        }

        on_round(&rules, &mut game);
        assert_eq!(game.systems.environment.climate_phase, 2);
        game.turn += 1;
        carbon::sequester_carbon(&mut game, actor, 4_000_000);
        assert_eq!(climate_phase_for_emissions(&game), 0);
        on_round(&rules, &mut game);
        assert_eq!(game.systems.environment.climate_phase, 2);
    }

    #[test]
    fn expected_turns_uses_only_positive_time_between_game_limits() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let speed = GameSpeed::Epic;
        for (limit, expected) in [(0, 750), (74, 750), (75, 750), (76, 1), (500, 425)] {
            game.world.turn_limit = limit;
            assert_eq!(expected_game_turns(&game, speed, 75), expected);
        }
    }

    #[test]
    fn zero_weight_reactors_share_the_no_event_ticket_until_their_risk_increases() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let id = DistrictId(0);
        game.systems.environment.reactor_age.insert(id, 10);
        assert_eq!(reactors::accident_weight(&game, id, 1), Some(0));
        assert_eq!(reactors::accident_weight(&game, id, 2), None);
        game.systems.environment.reactor_age.insert(id, 31);
        assert_eq!(
            [1, 2, 3].map(|severity| reactors::accident_weight(&game, id, severity)),
            [Some(21), Some(11), Some(1)]
        );
        game.systems.environment.speed_percent = 50;
        assert_eq!(
            [1, 2, 3].map(|severity| reactors::accident_weight(&game, id, severity)),
            [Some(26), Some(21), Some(16)]
        );
        let mut rng = Rng::new(0);
        let mut expected = rng.clone();
        expected.below(5000);
        assert_eq!(draw_world_ticket(&mut rng, &[('r', 0)], 5000), None);
        assert_eq!(rng, expected);
    }
}
