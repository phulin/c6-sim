//! Weighted round-boundary disaster selection and placement.
use super::*;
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
    variants
        .into_iter()
        .flat_map(|(kind, weak, strong)| {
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
        .chain([
            WeatherDefinition {
                kind: ForestFire,
                severity: 1,
                occurrence_tenths: [20, 50, 80, 120, 160],
                warming_per_degree: 0,
            },
            WeatherDefinition {
                kind: MeteorShower,
                severity: 1,
                occurrence_tenths: [20, 50, 80, 120, 160],
                warming_per_degree: 0,
            },
        ])
}

fn flood_definitions() -> impl Iterator<Item = WeatherDefinition> {
    [
        [10, 15, 20, 30, 15],
        [6, 10, 15, 20, 20],
        [0, 6, 10, 15, 30],
    ]
    .into_iter()
    .enumerate()
    .map(|(index, occurrence_tenths)| WeatherDefinition {
        kind: DisasterKind::Flood,
        severity: index as u32 + 1,
        occurrence_tenths,
        warming_per_degree: 20,
    })
}

// Physical components and legacy connected corridors each get one lottery entry per severity.
fn flood_rivers(game: &Game) -> Vec<Vec<PlotId>> {
    let network = RiverNetwork::new(game.board.geometry(), &game.board.river_edges);
    let mut physical = BTreeMap::<RiverEdge, Vec<PlotId>>::new();
    let mut legacy = Vec::new();
    let mut visited = BTreeSet::new();
    for plot in game
        .board
        .ids()
        .filter(|&id| disaster_eligible(game, DisasterKind::Flood, id))
    {
        if let Some((river, _)) = network.river_at(plot) {
            physical.entry(river).or_default().push(plot);
        } else if !visited.contains(&plot) {
            let corridor = legacy_river_corridor(&game.board, plot);
            visited.extend(corridor.iter().copied());
            if !corridor.is_empty() {
                legacy.push(corridor.into_iter().collect());
            }
        }
    }
    physical.into_values().chain(legacy).collect()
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

    fn find_location(self, game: &mut Game) -> Option<PlotId> {
        let drought = (self.kind == DisasterKind::Drought).then(|| DroughtHistory::new(game));
        let locations: Vec<_> = game
            .board
            .ids()
            .filter_map(|plot| {
                let weight = if let Some(drought) = &drought {
                    if !drought.eligible(game, plot) {
                        return None;
                    }
                    drought.weight(game, plot)
                } else if disaster_eligible(game, self.kind, plot) {
                    1
                } else {
                    return None;
                };
                Some((plot, i64::from(weight)))
            })
            .collect();
        weighted_choice(&mut game.rng.gameplay, &locations, 0).copied()
    }
}

#[derive(Clone, Copy)]
enum WorldEvent {
    Weather(WeatherDefinition),
    Flood { river: usize, severity: u32 },
    Reactor { severity: u32, plot: PlotId },
}

fn weighted_choice<'a, T>(
    rng: &mut Rng,
    entries: &'a [(T, i64)],
    total_floor: i64,
) -> Option<&'a T> {
    if entries.is_empty() {
        return None;
    }
    let total: i128 = entries.iter().map(|(_, weight)| i128::from(*weight)).sum();
    // The unused part of the draw is the final no-event ticket.
    let upper = u64::try_from(total.max(i128::from(total_floor))).ok()?;
    let draw = if let Ok(upper) = u32::try_from(upper) {
        u64::from(rng.below(upper)?)
    } else {
        let threshold = upper.wrapping_neg() % upper;
        loop {
            let draw = rng.next_u64();
            if draw >= threshold {
                break draw % upper;
            }
        }
    };
    let mut ticket = i128::from(draw);
    for (entry, weight) in entries {
        ticket -= i128::from(*weight);
        if ticket < 0 {
            return Some(entry);
        }
    }
    None
}

pub(super) fn draw_world_disaster(game: &mut Game) -> Option<(DisasterKind, PlotId, u32)> {
    let speed = match speed_percent(game) {
        50 => GameSpeed::Online,
        67 => GameSpeed::Quick,
        150 => GameSpeed::Epic,
        300 => GameSpeed::Marathon,
        _ => GameSpeed::Standard,
    };
    let opening = game.world.start_era.opening_turn(speed);
    if game.turn <= opening {
        return None;
    }
    let expected_turns = expected_game_turns(game, speed, opening);
    let temperature = temperature_change(game);
    let mut entries: Vec<_> = weather_definitions()
        .filter_map(|event| Some((WorldEvent::Weather(event), event.weight(game, temperature)?)))
        .collect();
    let rivers = flood_rivers(game);
    for event in flood_definitions() {
        if let Some(weight) = event.weight(game, temperature) {
            entries.extend((0..rivers.len()).map(|river| {
                (
                    WorldEvent::Flood {
                        river,
                        severity: event.severity,
                    },
                    weight,
                )
            }));
        }
    }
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
    match *weighted_choice(
        &mut game.rng.gameplay,
        &entries,
        i64::from(expected_turns) * 10,
    )? {
        WorldEvent::Weather(event) => {
            let plot = event.find_location(game)?;
            Some((event.kind, plot, event.severity))
        }
        WorldEvent::Flood { river, severity } => {
            let locations = &rivers[river];
            let index = game.rng.gameplay.below(locations.len() as u32)? as usize;
            Some((DisasterKind::Flood, locations[index], severity))
        }
        WorldEvent::Reactor { severity, plot } => {
            Some((DisasterKind::NuclearAccident, plot, severity))
        }
    }
}

fn expected_game_turns(game: &Game, speed: GameSpeed, opening: u32) -> u32 {
    game.world
        .finite_turn_limit()
        .and_then(|end| end.get().checked_sub(opening))
        .filter(|&duration| duration > 0)
        .unwrap_or_else(|| speed.default_turn_limit())
}

fn temperature_change(game: &Game) -> f32 {
    let co2_for_one_degree = if game.systems.environment.co2_per_point > 0 {
        game.systems.environment.co2_per_point as f32 * 2.0
    } else {
        2_000_000.0
    };
    game.world.co2 as f32 / co2_for_one_degree
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::Board,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn enabled_strong_weather_weights_scale_with_signed_temperature() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(84, 54, true, Plot::default());
        game.systems.environment.co2_per_point = 1_000_000;
        for (co2, multiplier, strong_drought) in [
            (-6_000_000, -1, -25),
            (-2_000_000, 1, 25),
            (0, 2, 50),
            (2_000_000, 3, 75),
        ] {
            game.world.co2 = co2;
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
    fn signed_tickets_affect_the_draw_bound_and_later_entries() {
        let entries = [('a', -4), ('b', 6), ('c', 4)];
        let mut expected = Rng::new(0);
        assert_eq!(expected.below(10), Some(5));
        let mut rng = Rng::new(0);
        assert_eq!(weighted_choice(&mut rng, &entries, 10), Some(&'c'));
        assert_eq!(rng, expected);

        let mut expected = Rng::new(0);
        assert_eq!(expected.below(6), Some(1));
        let mut rng = Rng::new(0);
        assert_eq!(weighted_choice(&mut rng, &entries, 0), Some(&'b'));
        assert_eq!(rng, expected);
    }

    #[test]
    fn singleton_and_no_event_tickets_keep_their_boundaries() {
        let mut expected = Rng::new(0);
        assert_eq!(expected.below(10), Some(5));
        for (weight, choice) in [(5, None), (6, Some(&'a'))] {
            let mut rng = Rng::new(0);
            assert_eq!(weighted_choice(&mut rng, &[('a', weight)], 10), choice);
            assert_eq!(rng, expected);
        }
        let mut rng = Rng::new(0);
        assert_eq!(weighted_choice(&mut rng, &[('a', -1)], 0), None);
        assert_eq!(weighted_choice(&mut rng, &[('a', i64::MAX); 3], 0), None);
        assert_eq!(rng, Rng::new(0));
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
        assert_eq!(weighted_choice(&mut rng, &[('r', 0)], 5000), None);
        assert_eq!(rng, expected);
    }
}
