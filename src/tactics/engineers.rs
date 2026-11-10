use super::*;
pub(super) fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
    work: &EngineerWork,
) -> Result<(), String> {
    let u = game.units.get(id).ok_or("missing engineer")?;
    let p = game.players.get(actor).ok_or("missing player")?;
    let plot = match work {
        EngineerWork::MountainTunnel { plot } => *plot,
        _ => u.plot,
    };
    let t = game.board.get(plot).ok_or("missing tile")?;
    if u.kind != "military_engineer" || u.owner != actor || u.movement <= 0 || u.embarked {
        return Err("engineer unavailable".into());
    }
    let valid = match work {
        EngineerWork::Road => {
            u.charges > 0
                && t.road == 0
                && !matches!(
                    t.terrain,
                    Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                )
                && t.owner.is_none_or(|o| o == actor)
        }
        EngineerWork::MissileSilo => {
            u.charges > 0
                && p.technologies.contains("rocketry")
                && t.owner == Some(actor)
                && !t.hills
                && t.city.is_none()
                && t.district.is_none()
                && t.improvement.is_none()
                && !matches!(
                    t.terrain,
                    Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                )
        }
        EngineerWork::Contribute { city } => {
            u.charges > 0
                && game.cities.get(*city).is_some_and(|c| {
                    c.owner == actor
                        && c.territory.contains(&u.plot)
                        && c.production.as_ref().is_some_and(|p| {
                            crate::query::production_cost_in_city(rules, game, *city, p)
                                .is_some_and(|cost| cost > crate::production::progress(game, *city))
                        })
                        && c.production.as_ref().is_some_and(|p| match p {
                            Production::District { kind, plot } => {
                                ["aqueduct", "canal", "dam"].contains(&kind.as_str())
                                    && game.board.distance(u.plot, *plot).is_some_and(|d| d <= 1)
                            }
                            Production::Building(k) => k == "flood_barrier",
                            _ => false,
                        })
                })
        }
        EngineerWork::Fort => {
            u.charges > 0
                && p.technologies.contains("siege_tactics")
                && t.owner == Some(actor)
                && t.city.is_none()
                && t.district.is_none()
                && t.improvement.is_none()
                && !matches!(
                    t.terrain,
                    Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                )
        }
        EngineerWork::Airstrip => {
            u.charges > 0
                && p.technologies.contains("flight")
                && t.owner == Some(actor)
                && !t.hills
                && t.feature.is_none()
                && t.city.is_none()
                && t.district.is_none()
                && t.improvement.is_none()
                && !matches!(
                    t.terrain,
                    Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                )
        }
        EngineerWork::Railroad => {
            p.technologies.contains("steam_power")
                && p.resources.get("iron").copied().unwrap_or(0) > 0
                && p.resources.get("coal").copied().unwrap_or(0) > 0
                && t.road < 4
                && !matches!(
                    t.terrain,
                    Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                )
                && t.owner.is_none_or(|o| o == actor)
        }
        EngineerWork::MountainTunnel { plot } => {
            if game.board.distance(u.plot, *plot) != Some(1) {
                return Err("tunnel must be adjacent".into());
            }
            u.charges > 0
                && p.technologies.contains("chemistry")
                && t.terrain == Terrain::Mountain
                && t.owner == Some(actor)
                && t.improvement.is_none()
        }
    };
    if valid {
        Ok(())
    } else {
        Err("engineer work prerequisites unmet".into())
    }
}
pub(super) fn apply(
    _rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    id: UnitId,
    work: EngineerWork,
) {
    let plot = match &work {
        EngineerWork::MountainTunnel { plot } => *plot,
        _ => game.units.get(id).unwrap().plot,
    };
    match &work {
        EngineerWork::Contribute { city } => {
            let production = game.cities.get(*city).unwrap().production.clone().unwrap();
            let cost =
                crate::query::production_cost_in_city(_rules, game, *city, &production).unwrap();
            crate::production::add(_rules, game, *city, cost / 5)
                .expect("validated engineer commitment");
        }
        EngineerWork::Road => {
            game.board.get_mut(plot).unwrap().road =
                if game.players.get(actor).unwrap().era >= Era::Industrial {
                    3
                } else if game.players.get(actor).unwrap().era >= Era::Classical {
                    2
                } else {
                    1
                }
        }
        EngineerWork::Railroad => {
            crate::environment::record_resource_burn(game, actor, "coal", 1);
            let p = game.players.get_mut(actor).unwrap();
            *p.resources.get_mut("iron").unwrap() -= 1;
            *p.resources.get_mut("coal").unwrap() -= 1;
            game.board.get_mut(plot).unwrap().road = 4;
        }
        _ => {
            let key = match work {
                EngineerWork::Fort => "fort",
                EngineerWork::Airstrip => "airstrip",
                EngineerWork::MissileSilo => "missile_silo",
                EngineerWork::MountainTunnel { .. } => "mountain_tunnel",
                _ => unreachable!(),
            };
            game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                kind: key.into(),
                pillaged: false,
            });
            crate::engine::emit_game_event(
                game,
                crate::engine::GameEvent::ImprovementBuilt {
                    actor,
                    plot,
                    kind: key.into(),
                },
            );
            if key == "fort" {
                crate::research_boosts::record(
                    game,
                    actor,
                    crate::research_boosts::Event::Occurred(
                        crate::research_boosts::Historical::FortBuilt,
                    ),
                );
            }
        }
    }
    if work != EngineerWork::Railroad {
        game.units.get_mut(id).unwrap().charges -= 1;
    }
    game.units.get_mut(id).unwrap().movement = 0;
    if game.units.get(id).unwrap().charges == 0 {
        remove_unit(game, id);
    }
    if let EngineerWork::Contribute { city } = work {
        crate::engine::complete_city_production(_rules, game, city, &mut Vec::new());
    }
}
