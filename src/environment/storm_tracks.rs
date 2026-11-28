use super::{
    DisasterOccurrence, STORM_LIFETIME, StormProfile, disaster_eligible,
    storm_effects::{self, StormStrength},
};
use crate::model::CivilizationKind;
use crate::{
    ids::{PlayerId, PlotId},
    model::{Game, PlayerKind},
    rng::Rng,
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

const MOVEMENT_BUDGET: u8 = 8;

// The stock wind table uses compass directions in a different order from Hex.
const E: usize = 0;
const SE: usize = 1;
const SW: usize = 2;
const W: usize = 3;
const NW: usize = 4;
const NE: usize = 5;

type WindWeights = &'static [(usize, u16)];
const PREVAILING_WINDS: [(i64, i64, WindWeights); 8] = [
    (60, 90, &[(NW, 1), (W, 2), (SW, 2)]),
    (30, 60, &[(NE, 2), (E, 2), (SE, 1)]),
    (5, 30, &[(NW, 2), (W, 2), (SW, 1)]),
    (0, 5, &[(NW, 1), (W, 1)]),
    (-5, 0, &[(W, 1), (SW, 1)]),
    (-30, -5, &[(NW, 1), (W, 2), (SW, 2)]),
    (-60, -30, &[(NE, 1), (E, 2), (SE, 2)]),
    (-90, -60, &[(NW, 2), (W, 2), (SW, 1)]),
];

/// The source-0 name's definition ordinal and the player whose pool supplied it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitizenName {
    pub player: PlayerId,
    /// Zero-based index within the civilization's source-0 pool.
    pub ordinal: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StormEndpoint {
    pub turn: u32,
    pub plot: PlotId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StormTrack {
    pub kind: super::DisasterKind,
    pub severity: u32,
    pub end_turn: u32,
    pub endpoints: Vec<StormEndpoint>,
    /// Preview direction at the latest endpoint, in `Hex::DIRECTIONS` order.
    pub preview_direction: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<CitizenName>,
    /// Unique plots processed by the two continuation turns, in effect order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub affected: Vec<PlotId>,
}

impl StormTrack {
    pub fn is_active(&self) -> bool {
        self.endpoints.len() < STORM_LIFETIME as usize
    }
}

fn signed_latitude(row: i32, height: u32) -> i64 {
    let percentage = i64::from(row) * 100 / i64::from(height);
    -90 + 180 * percentage / 100
}

fn winds(latitude: i64) -> impl Iterator<Item = (usize, u16)> + Clone {
    PREVAILING_WINDS
        .iter()
        .filter(move |&&(min, max, _)| (min..=max).contains(&latitude))
        .flat_map(|&(_, _, winds)| winds.iter().copied())
}

fn choose_wind<T>(rng: &mut Rng, candidates: impl Iterator<Item = (T, u16)> + Clone) -> Option<T> {
    let total: u16 = candidates.clone().map(|(_, weight)| weight).sum();
    if total == 0 {
        return None;
    }
    let mut ticket = rng.native_below(total);
    for (choice, weight) in candidates {
        if ticket < u32::from(weight) {
            return Some(choice);
        }
        ticket -= u32::from(weight);
    }
    unreachable!("ticket is drawn from the sum of the candidate weights")
}

fn preview(game: &mut Game, plot: PlotId) -> usize {
    let center = game.board.hex(plot).expect("storm endpoint is on the map");
    choose_wind(
        &mut game.rng.gameplay,
        winds(signed_latitude(center.r, game.board.height)),
    )
    .expect("every map latitude has prevailing winds")
}

fn next_step(game: &mut Game, plot: PlotId) -> Option<PlotId> {
    let geometry = game.board.geometry();
    let center = geometry.hex(plot)?;
    let candidates =
        winds(signed_latitude(center.r, game.board.height)).filter_map(|(direction, weight)| {
            let next = geometry.id_at(center.neighbor(direction))?;
            Some((next, weight))
        });
    choose_wind(&mut game.rng.gameplay, candidates)
}

fn name_player(game: &Game, origin: PlotId) -> Option<PlayerId> {
    let major = |id| game.players.get(id).filter(|p| p.kind == PlayerKind::Major);
    if let Some(owner) = game
        .board
        .get(origin)?
        .owner
        .filter(|&id| major(id).is_some())
    {
        return Some(owner);
    }
    let rank = |owner, plot| {
        major(owner).filter(|p| p.alive)?;
        Some((game.board.distance(origin, plot)?, owner))
    };
    game.cities
        .iter()
        .filter_map(|(_, city)| rank(city.owner, city.plot))
        .min()
        .or_else(|| {
            game.systems
                .culture
                .people_effects
                .starting_plots
                .iter()
                .filter_map(|(&owner, &plot)| rank(owner, plot))
                .min()
        })
        .map(|(_, owner)| owner)
}

fn citizen_name_count(civilization: Option<CivilizationKind>) -> Option<usize> {
    match civilization {
        Some(CivilizationKind::France) => Some(42),
        Some(CivilizationKind::America)
        | Some(CivilizationKind::Arabia)
        | Some(CivilizationKind::Brazil)
        | Some(CivilizationKind::Canada)
        | Some(CivilizationKind::China)
        | Some(CivilizationKind::Egypt)
        | Some(CivilizationKind::England)
        | Some(CivilizationKind::Germany)
        | Some(CivilizationKind::Greece)
        | Some(CivilizationKind::Hungary)
        | Some(CivilizationKind::Inca)
        | Some(CivilizationKind::India)
        | Some(CivilizationKind::Japan)
        | Some(CivilizationKind::Kongo)
        | Some(CivilizationKind::Mali)
        | Some(CivilizationKind::Maori)
        | Some(CivilizationKind::Norway)
        | Some(CivilizationKind::Ottoman)
        | Some(CivilizationKind::Phoenicia)
        | Some(CivilizationKind::Rome)
        | Some(CivilizationKind::Russia)
        | Some(CivilizationKind::Scythia)
        | Some(CivilizationKind::Spain)
        | Some(CivilizationKind::Sumeria)
        | Some(CivilizationKind::Sweden) => Some(40),
        _ => None,
    }
}

fn draw_citizen_name(game: &mut Game, player: PlayerId) -> Option<CitizenName> {
    let count = citizen_name_count(game.players.get(player)?.major_civilization())?;
    let usage = game
        .systems
        .environment
        .citizen_name_usage
        .entry(player)
        .or_default();
    usage.resize(count, 0);
    let tier = *usage.iter().min()?;
    let available = usage.iter().filter(|&&uses| uses == tier).count() as u16;
    let ticket = game.rng.gameplay.native_below(available) as usize;
    let (ordinal, uses) = usage
        .iter_mut()
        .enumerate()
        .filter(|(_, uses)| **uses == tier)
        .nth(ticket)?;
    *uses = uses.saturating_add(1);
    Some(CitizenName {
        player,
        ordinal: ordinal as u8,
    })
}

pub(super) fn begin(
    rules: &Ruleset,
    game: &mut Game,
    occurrence: DisasterOccurrence,
    profile: StormProfile,
) {
    let plot = occurrence.epicenter;
    let preview_direction = preview(game, plot);
    let name = name_player(game, plot).and_then(|player| draw_citizen_name(game, player));
    game.systems.environment.storm_tracks.push(StormTrack {
        kind: occurrence.kind,
        severity: occurrence.severity,
        end_turn: game.turn.saturating_add(STORM_LIFETIME),
        endpoints: vec![StormEndpoint {
            turn: game.turn,
            plot,
        }],
        preview_direction,
        name,
        affected: Vec::new(),
    });
    let affected = profile.stock_footprint(game, plot);
    let mut history = affected.clone();
    history.sort_unstable();
    storm_effects::apply(rules, game, occurrence, &affected, StormStrength::Full);
    occurrence.record(game, history);
}

pub(super) fn advance(rules: &Ruleset, game: &mut Game) {
    for index in 0..game.systems.environment.storm_tracks.len() {
        let track = &game.systems.environment.storm_tracks[index];
        let Some(endpoint) = track.endpoints.last() else {
            continue;
        };
        if !track.is_active() || endpoint.turn >= game.turn {
            continue;
        }
        let (kind, severity) = (track.kind, track.severity);
        let Some(profile) = kind.storm_profile(severity) else {
            continue;
        };
        let strength = if track.endpoints.len() == 1 {
            StormStrength::Full
        } else {
            StormStrength::Half
        };
        let mut plot = endpoint.plot;
        let mut budget = MOVEMENT_BUDGET;
        let first_new = track.affected.len();
        while budget > 0 {
            let Some(next) = next_step(game, plot) else {
                break;
            };
            let cost = if disaster_eligible(game, kind, next) {
                1
            } else {
                2
            };
            if cost > budget {
                break;
            }
            budget -= cost;
            plot = next;
            let mut footprint = profile.stock_footprint(game, plot);
            let affected = &mut game.systems.environment.storm_tracks[index].affected;
            footprint.retain(|id| !affected.contains(id));
            if !footprint.is_empty() {
                affected.extend(&footprint);
                let occurrence = DisasterOccurrence::new(kind, plot, severity);
                storm_effects::apply(rules, game, occurrence, &footprint, strength);
            }
        }
        let preview_direction = preview(game, plot);
        let track = &mut game.systems.environment.storm_tracks[index];
        track.endpoints.push(StormEndpoint {
            turn: game.turn,
            plot,
        });
        track.preview_direction = preview_direction;
        let mut affected = track.affected[first_new..].to_vec();
        if !affected.is_empty() {
            affected.sort_unstable();
            DisasterOccurrence::new(kind, plot, severity).record(game, affected);
        }
    }
}

pub(super) fn validate(game: &Game) -> Result<(), String> {
    let state = &game.systems.environment;
    let pool_count = |player| {
        game.players
            .get(player)
            .filter(|p| p.kind == PlayerKind::Major)
            .and_then(|p| citizen_name_count(p.major_civilization()))
    };
    if state
        .citizen_name_usage
        .iter()
        .any(|(&player, uses)| pool_count(player) != Some(uses.len()))
    {
        return Err("invalid citizen name usage".into());
    }
    for track in &state.storm_tracks {
        let Some(origin) = track.endpoints.first() else {
            return Err("storm track lacks an initial endpoint".into());
        };
        if track.kind.storm_profile(track.severity).is_none()
            || !matches!(track.severity, 1 | 3)
            || track.end_turn != origin.turn.saturating_add(STORM_LIFETIME)
            || track.endpoints.len() > STORM_LIFETIME as usize
            || track.preview_direction >= 6
            || (track.endpoints.len() == 1 && !track.affected.is_empty())
            || track.affected.iter().enumerate().any(|(index, &plot)| {
                game.board.get(plot).is_none() || track.affected[..index].contains(&plot)
            })
            || track.endpoints.iter().any(|endpoint| {
                endpoint.turn > game.turn || game.board.get(endpoint.plot).is_none()
            })
            || track
                .endpoints
                .windows(2)
                .any(|pair| pair[0].turn >= pair[1].turn)
            || track.name.is_some_and(|name| {
                state
                    .citizen_name_usage
                    .get(&name.player)
                    .and_then(|uses| uses.get(usize::from(name.ordinal)))
                    .is_none_or(|&uses| uses == 0)
            })
        {
            return Err("invalid storm track".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::model::UnitKind;
    use super::*;
    use crate::model::PlayerCivilization;
    use crate::{
        environment::DisasterKind,
        hex::Board,
        model::{City, Plot, Terrain, Unit},
        setup::{GameConfig, new_game},
    };

    fn fixture(rules: &Ruleset, major_players: u32) -> Game {
        new_game(
            rules,
            GameConfig {
                major_players,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn inclusive_wind_boundaries_keep_overlapping_rows_in_order() {
        for (latitude, expected) in [
            (90, &[(NW, 1), (W, 2), (SW, 2)][..]),
            (60, &[(NW, 1), (W, 2), (SW, 2), (NE, 2), (E, 2), (SE, 1)]),
            (30, &[(NE, 2), (E, 2), (SE, 1), (NW, 2), (W, 2), (SW, 1)]),
            (5, &[(NW, 2), (W, 2), (SW, 1), (NW, 1), (W, 1)]),
            (0, &[(NW, 1), (W, 1), (W, 1), (SW, 1)]),
            (-5, &[(W, 1), (SW, 1), (NW, 1), (W, 2), (SW, 2)]),
            (-30, &[(NW, 1), (W, 2), (SW, 2), (NE, 1), (E, 2), (SE, 2)]),
            (-60, &[(NE, 1), (E, 2), (SE, 2), (NW, 2), (W, 2), (SW, 1)]),
            (-90, &[(NW, 2), (W, 2), (SW, 1)]),
        ] {
            assert_eq!(winds(latitude).collect::<Vec<_>>(), expected);
        }
        assert_eq!(signed_latitude(0, 16), -90);
        assert_eq!(signed_latitude(3, 16), -58);
        assert_eq!(signed_latitude(8, 16), 0);
        assert_eq!(signed_latitude(15, 16), 77);
    }

    #[test]
    fn wrapped_slots_include_the_origin_and_continue_to_spend_movement() {
        let rules = Ruleset::stock();
        for (wrap, expected_movement_draws) in [(false, 0), (true, 8)] {
            let mut game = fixture(&rules, 1);
            game.systems.culture.people_effects.starting_plots.clear();
            game.board = Board::new(
                1,
                1,
                wrap,
                Plot {
                    terrain: Terrain::Ocean,
                    ..Plot::default()
                },
            );
            let plot = PlotId(0);
            let kind = DisasterKind::Hurricane;
            let mut expected = Rng::stock_gameplay(0);
            game.rng.gameplay = expected.clone();
            begin(
                &rules,
                &mut game,
                DisasterOccurrence::new(kind, plot, 1),
                kind.storm_profile(1).unwrap(),
            );
            assert_eq!(expected.native_below(5), 0);
            for _ in 0..5 {
                expected.native_below(100);
            }
            assert_eq!(game.rng.gameplay, expected);
            assert_eq!(
                game.systems.environment.storm_tracks[0].preview_direction,
                NW
            );
            let ship = game.units.insert(Unit {
                owner: game.active_player,
                kind: UnitKind::Galley,
                plot,
                hp: 100,
                ..Unit::default()
            });
            for round in 1..=2 {
                game.turn += 1;
                advance(&rules, &mut game);
                for step in 0..expected_movement_draws {
                    expected.native_below(2);
                    if round == 1 && step == 0 {
                        for _ in 0..4 {
                            expected.native_below(100);
                        }
                        assert_eq!(expected.native_below(100), 41);
                        assert_eq!(expected.native_below(20), 11);
                    }
                }
                expected.native_below(5);
                assert_eq!(game.rng.gameplay, expected);
                let track = &game.systems.environment.storm_tracks[0];
                assert_eq!(track.endpoints.last().unwrap().plot, plot);
                assert_eq!(track.is_active(), round == 1);
                assert_eq!(track.affected, if wrap { vec![plot] } else { vec![] });
                assert_eq!(
                    game.units.get(ship).unwrap().hp,
                    if wrap { 49 } else { 100 }
                );
            }
        }
    }

    #[test]
    fn name_source_prefers_major_owner_then_nearest_live_city_then_start() {
        let rules = Ruleset::stock();
        let mut game = fixture(&rules, 3);
        let players: Vec<_> = game
            .players
            .iter()
            .filter_map(|(id, player)| (player.kind == PlayerKind::Major).then_some(id))
            .collect();
        let [a, b, c] = players[..] else {
            panic!("expected three majors")
        };
        game.players.get_mut(a).unwrap().civilization =
            Some(PlayerCivilization::Major(CivilizationKind::France));
        game.players.get_mut(b).unwrap().civilization =
            Some(PlayerCivilization::Major(CivilizationKind::Gaul));
        let origin = PlotId(game.board.width * 10 + 10);
        let east = PlotId(origin.0 + 1);
        let west = PlotId(origin.0 - 1);
        game.systems.culture.people_effects.starting_plots =
            [(a, east), (b, west), (c, origin)].into();
        assert_eq!(name_player(&game, origin), Some(c));
        game.players.get_mut(c).unwrap().alive = false;
        assert_eq!(name_player(&game, origin), Some(a));
        let city_b = game.cities.insert(City {
            owner: b,
            plot: west,
            ..City::default()
        });
        assert_eq!(name_player(&game, origin), Some(b));
        let before = game.rng.gameplay.clone();
        assert_eq!(draw_citizen_name(&mut game, b), None);
        assert_eq!(game.rng.gameplay, before);
        game.cities.insert(City {
            owner: a,
            plot: east,
            ..City::default()
        });
        assert_eq!(name_player(&game, origin), Some(a));
        game.cities.get_mut(city_b).unwrap().plot = origin;
        assert_eq!(name_player(&game, origin), Some(b));
        game.board.get_mut(origin).unwrap().owner = Some(c);
        assert_eq!(name_player(&game, origin), Some(c));

        let mut usage = vec![1; 42];
        usage[4] = 0;
        usage[18] = 0;
        game.systems.environment.citizen_name_usage.insert(a, usage);
        game.rng.gameplay = Rng::stock_gameplay(0);
        let mut expected = game.rng.gameplay.clone();
        assert_eq!(expected.native_below(2), 0);
        assert_eq!(
            draw_citizen_name(&mut game, a),
            Some(CitizenName {
                player: a,
                ordinal: 4
            })
        );
        expected.native_below(1);
        assert_eq!(
            draw_citizen_name(&mut game, a),
            Some(CitizenName {
                player: a,
                ordinal: 18
            })
        );
        let ordinal = expected.native_below(42) as u8;
        assert_eq!(
            draw_citizen_name(&mut game, a),
            Some(CitizenName { player: a, ordinal })
        );
        assert_eq!(game.rng.gameplay, expected);
        assert_eq!(
            game.systems.environment.citizen_name_usage[&a][usize::from(ordinal)],
            2
        );
    }
}
