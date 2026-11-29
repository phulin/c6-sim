use super::*;
use crate::{
    environment::HazardMetadata,
    geography::{NaturalWonder, WonderId, WonderInstance},
    hex::Board,
    model::{WonderKind, WonderSite},
    production::ConstructionStatus,
    research::membership::TechnologyId,
    rules::{ImprovementAdjacencyEffect, ImprovementAdjacencySource},
    setup::{GameConfig, new_game},
};

fn reference_score(rules: &Ruleset, game: &Game, city: &City, plot: PlotId, distance: u32) -> i64 {
    let tile = game.board.get(plot).unwrap();
    let visible = |p| query::revealed_tile_resource(rules, game, city.owner, p).is_some();
    let is_wonder = |id| geography::natural_wonder_at(game, id).is_some();
    let mut score = 200 * i64::from(distance);
    if visible(tile) {
        score -= 105 * i64::from(distance <= 3);
    } else {
        score += 25 * i64::from(query::is_water(tile));
        score += 100 * i64::from(distance > 3);
    }
    if game.world.camps.contains_key(&plot) {
        score += 100;
    } else if tile.improvement.is_some() || game.systems.npc.villages.contains(&plot) {
        score -= 5;
    }
    score -= 105 * i64::from(is_wonder(plot));
    let mut nearby_wonder = false;
    for adjacent in game.board.neighbors(plot) {
        let tile = game.board.get(adjacent).unwrap();
        if tile.owner.is_none() {
            score -= i64::from(visible(tile));
            if is_wonder(adjacent) {
                score -= 1;
                nearby_wonder |= game.board.distance(city.plot, adjacent).unwrap() <= 3;
            }
        }
    }
    score -= i64::from(nearby_wonder);
    if tile.terrain != Terrain::Mountain && geography::passable(game, plot) {
        let y = query::tile_yields_for_actor(rules, game, city.owner, plot);
        score -= [y.food, y.production, y.gold, y.science, y.culture, y.faith]
            .into_iter()
            .map(|amount| i64::from(amount / 100))
            .sum::<i64>();
    }
    score
}

#[test]
fn scoped_border_scores_match_full_board_queries() {
    let mut rules = Ruleset::stock();
    rules
        .resources
        .get_mut(ResourceKind::Iron)
        .unwrap()
        .yields
        .science = 475;
    rules
        .improvements
        .get_mut(ImprovementKind::Farm)
        .unwrap()
        .adjacency_effects
        .push(ImprovementAdjacencyEffect {
            source: ImprovementAdjacencySource::Feature(Feature::Woods),
            yields: Yields {
                culture: 200,
                ..Yields::ZERO
            },
            tourism: 0,
        });
    let mut game = new_game(
        &rules,
        GameConfig {
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = game.active_player;
    let rival = game.players.ids().find(|&id| id != actor).unwrap();
    game.players
        .get_mut(rival)
        .unwrap()
        .technologies
        .insert(TechnologyId::BronzeWorking);
    game.systems.geography.wonders.clear();
    game.systems.npc.villages.clear();
    for (width, wrap) in [(19, false), (19, true), (12, true), (2, true), (1, true)] {
        game.board = Board::new(width, 17, wrap, Plot::default());
        let center = PlotId(8 * width);
        let mut city = City {
            owner: actor,
            plot: center,
            ..City::default()
        };
        game.systems.geography.wonders.clear();
        game.systems.air.fallout.clear();
        game.systems.environment.hazards.clear();
        game.world.wonder_sites.clear();
        for i in 0..game.board.plots.len() as u32 {
            let plot = PlotId(i);
            let distance = game.board.distance(center, plot).unwrap();
            let tile = game.board.get_mut(plot).unwrap();
            tile.terrain = [
                Terrain::Coast,
                Terrain::Plains,
                Terrain::Mountain,
                Terrain::Grassland,
            ][i as usize % 4];
            tile.resource = match i % 4 {
                0 | 1 => Some(ResourceKind::Iron),
                2 => Some(ResourceKind::Rice),
                _ => None,
            };
            if i % 5 == 0 {
                tile.improvement = Some(Improvement {
                    kind: ImprovementKind::Farm,
                    pillaged: i % 10 == 0,
                });
            }
            if i % 7 == 0 {
                tile.feature = Some(Feature::Ice);
            }
            if i % 17 == 1 {
                tile.feature = Some(Feature::Floodplains);
            }
            if i % 11 == 0 {
                game.systems.air.fallout.insert(plot, game.turn + 1);
            }
            if i % 19 == 4 {
                game.systems.environment.hazards.insert(
                    plot,
                    HazardMetadata {
                        fertility: Yields {
                            production: 300,
                            ..Yields::ZERO
                        },
                        flooded: i % 2 == 0,
                        drought_until: if i % 3 == 0 { game.turn + 1 } else { 0 },
                        fire_until: if i % 5 == 0 { game.turn + 1 } else { 0 },
                        fallout_until: if i % 7 == 0 { game.turn + 1 } else { 0 },
                        ..Default::default()
                    },
                );
            }
            if i % 17 == 14 {
                game.world.wonder_sites.insert(
                    plot,
                    WonderSite {
                        city: CityId(0),
                        kind: WonderKind::Pyramids,
                        layout: Default::default(),
                        status: ConstructionStatus::Placed,
                        admitted_feature: None,
                    },
                );
            }
            if distance == 0 || distance <= 4 && i % 3 == 0 {
                tile.owner = Some(actor);
                city.territory.insert(plot);
            } else if i % 13 == 0 {
                tile.owner = Some(rival);
                city.territory.insert(plot);
            }
        }
        let at = |q, r| game.board.id_at(Hex { q, r }).unwrap();
        let shared = at(-4, 9);
        let nearby = if wrap { at(-5, 9) } else { at(-4, 8) };
        let fringe = at(-6, 13);
        let fringe_source = at(-6, 12);
        // Include two sources touching the same plot, a repeated footprint,
        // and a source that can only supply yields from the radius-six fringe.
        for (id, kind, tiles) in [
            (4, NaturalWonder::TorresDelPaine, [shared, nearby]),
            (2, NaturalWonder::MountRoraima, [shared, at(-4, 10)]),
            (7, NaturalWonder::Paititi, [at(-7, 14), at(-7, 15)]),
            (1, NaturalWonder::SaharaElBeyda, [at(-3, 6), at(-2, 6)]),
        ] {
            game.systems.geography.wonders.insert(
                WonderId(id),
                WonderInstance {
                    kind,
                    tiles: tiles.into(),
                },
            );
        }

        let tile = game.board.get_mut(fringe).unwrap();
        tile.owner = None;
        tile.terrain = Terrain::Plains;
        tile.feature = None;
        tile.improvement = Some(Improvement {
            kind: ImprovementKind::Farm,
            pillaged: false,
        });
        game.board.get_mut(fringe_source).unwrap().feature = Some(Feature::Woods);
        game.systems.air.fallout.remove(&fringe);
        game.board.get_mut(fringe_source).unwrap().owner = Some(actor);
        city.territory.remove(&fringe);
        city.territory.insert(fringe_source);
        assert_eq!(eligible_border_distance(&game, &city, fringe, 5), Some(5));

        for revealed in [false, true] {
            let technologies = &mut game.players.get_mut(actor).unwrap().technologies;
            if revealed {
                technologies.insert(TechnologyId::BronzeWorking);
            } else {
                technologies.remove(&TechnologyId::BronzeWorking);
            }
            let geometry = game.board.geometry();
            let mut scoring = BorderScoring::new(&rules, &game, &city, geometry);
            let origin = geometry.hex(center).unwrap();
            let mut best = i64::MAX;
            let mut choices = Vec::new();
            for dq in -5_i32..=5 {
                for dr in -5_i32..=5 {
                    if (dq + dr).abs() > 5 {
                        continue;
                    }
                    let Some(plot) = geometry.id_at(Hex {
                        q: origin.q + dq,
                        r: origin.r + dr,
                    }) else {
                        continue;
                    };
                    let Some(distance) = eligible_border_distance(&game, &city, plot, 5) else {
                        continue;
                    };
                    let tile = game.board.get(plot).unwrap();
                    let expected = reference_score(&rules, &game, &city, plot, distance);
                    assert_eq!(
                        scoring.tile_score(
                            plot,
                            tile,
                            distance,
                            &game.board.neighbors(plot),
                            expected,
                        ),
                        Some(expected),
                        "width={width} wrap={wrap} revealed={revealed} plot={plot:?}"
                    );
                    if expected < best {
                        choices.clear();
                        best = expected;
                    }
                    if expected == best {
                        choices.push(plot);
                    }
                }
            }
            assert!(!choices.is_empty());
            assert_eq!(stock_border_tile_choices(&rules, &game, &city), choices);
        }

        for index in 0..game.board.plots.len() as u32 {
            game.board.get_mut(PlotId(index)).unwrap().owner = Some(actor);
        }
        assert!(stock_border_tile_choices(&rules, &game, &city).is_empty());
    }
}
