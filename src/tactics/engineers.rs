use super::*;
use crate::environment::FIRST_RAILROAD_KEY;
use std::collections::VecDeque;

pub(super) fn airstrip_site(tile: &Plot, actor: PlayerId) -> bool {
    tile.owner.is_none_or(|owner| owner == actor)
        && !tile.hills
        && tile.feature.is_none()
        && tile.city.is_none()
        && tile.district.is_none()
        && tile.wonder.is_none()
        && tile.improvement.is_none()
        && !matches!(
            tile.terrain,
            Terrain::Coast | Terrain::Ocean | Terrain::Mountain
        )
}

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
    if u.kind != "military_engineer" || u.owner != actor || u.movement.is_empty() || u.embarked {
        return Err("engineer unavailable".into());
    }
    let valid = match work {
        EngineerWork::Road => {
            u.charges > 0
                && !t.road.exists()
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
                            Production::District { kind, plot, .. } => {
                                (crate::canals::is_canal(rules, kind)
                                    || ["aqueduct", "dam"].contains(
                                        &rules
                                            .unique_content
                                            .get(kind)
                                            .and_then(|d| d.replaces.as_deref())
                                            .unwrap_or(kind),
                                    ))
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
                && t.feature.is_none()
                && t.owner.is_none_or(|owner| owner == actor)
                && t.city.is_none()
                && t.district.is_none()
                && t.improvement.is_none()
                && !matches!(
                    t.terrain,
                    Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                )
        }
        EngineerWork::Airstrip => {
            u.hp > 0
                && u.charges > 0
                && p.technologies.contains("flight")
                && airstrip_site(t, actor)
                && crate::engine::workers::unrestricted(game, plot)
        }
        EngineerWork::Railroad => {
            p.technologies.contains("steam_power")
                && p.resources.get("iron").copied().unwrap_or(0) > 0
                && p.resources.get("coal").copied().unwrap_or(0) > 0
                && t.road != crate::RouteTier::Railroad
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

fn plot_and_neighbors(game: &Game, plot: PlotId) -> impl Iterator<Item = PlotId> {
    std::iter::once(plot).chain(game.board.neighbors(plot))
}

fn operational_railroad(tile: &Plot) -> bool {
    tile.operational_route() == crate::RouteTier::Railroad
        && !matches!(
            tile.terrain,
            Terrain::Coast | Terrain::Ocean | Terrain::Mountain
        )
}

struct PreviousRailroadComponents<'a> {
    game: &'a Game,
    actor: PlayerId,
    built: PlotId,
    components: BTreeMap<PlotId, usize>,
    endpoints: Vec<BTreeSet<CityId>>,
}

impl PreviousRailroadComponents<'_> {
    fn city_at(&self, plot: PlotId) -> Option<CityId> {
        let id = self.game.board.get(plot)?.city?;
        let city = self.game.cities.get(id)?;
        (city.owner == self.actor && city.plot == plot).then_some(id)
    }

    fn track_at(&self, plot: PlotId) -> bool {
        plot != self.built && self.game.board.get(plot).is_some_and(operational_railroad)
    }

    fn component(&mut self, start: PlotId) -> Option<usize> {
        if let Some(&index) = self.components.get(&start) {
            return Some(index);
        }
        if !self.track_at(start) {
            return None;
        }

        let index = self.endpoints.len();
        let mut endpoints = BTreeSet::new();
        let mut pending = VecDeque::from([start]);
        self.components.insert(start, index);
        while let Some(plot) = pending.pop_front() {
            endpoints.extend(self.city_at(plot));
            for neighbor in self.game.board.neighbors(plot) {
                endpoints.extend(self.city_at(neighbor));
                if self.track_at(neighbor)
                    && let std::collections::btree_map::Entry::Vacant(entry) =
                        self.components.entry(neighbor)
                {
                    entry.insert(index);
                    pending.push_back(neighbor);
                }
            }
        }
        self.endpoints.push(endpoints);
        Some(index)
    }
}

fn new_railroad_connection(game: &Game, actor: PlayerId, built: PlotId) -> Option<CityId> {
    if game
        .systems
        .environment
        .historic_moments
        .get(&actor)
        .is_some_and(|history| history.contains(FIRST_RAILROAD_KEY))
        || !game.board.get(built).is_some_and(operational_railroad)
    {
        return None;
    }

    let mut previous = PreviousRailroadComponents {
        game,
        actor,
        built,
        components: BTreeMap::new(),
        endpoints: Vec::new(),
    };
    let mut cities: BTreeSet<_> = plot_and_neighbors(game, built)
        .filter_map(|p| previous.city_at(p))
        .collect();
    for plot in game.board.neighbors(built) {
        if let Some(index) = previous.component(plot) {
            cities.extend(&previous.endpoints[index]);
        }
    }

    // An unrailed City Center can be an endpoint of several disjoint lines.
    // Include all its prior lines so a spur or parallel line cannot reaward
    // an existing connection, even if that prior line is elsewhere.
    let mut remaining = cities.iter().copied().peekable();
    while let Some(city) = remaining.next()
        && remaining.peek().is_some()
    {
        let center = game.cities.get(city)?.plot;
        let old_lines: Vec<_> = plot_and_neighbors(game, center)
            .filter_map(|plot| previous.component(plot))
            .collect();
        if old_lines
            .iter()
            .any(|&index| cities.is_subset(&previous.endpoints[index]))
        {
            return None;
        }
        if remaining.clone().any(|other| {
            old_lines
                .iter()
                .all(|&index| !previous.endpoints[index].contains(&other))
        }) {
            return Some(city);
        }
    }
    None
}

pub(super) fn apply(
    rules: &Ruleset,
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
                crate::query::production_cost_in_city(rules, game, *city, &production).unwrap();
            crate::production::add(rules, game, *city, cost / 5)
                .expect("validated engineer commitment");
        }
        EngineerWork::Road => {
            let tier = crate::RouteTier::for_era(game.players.get(actor).unwrap().era);
            game.board.get_mut(plot).unwrap().upgrade_route(tier);
        }
        EngineerWork::Railroad => {
            crate::environment::record_resource_burn(game, actor, "coal", 1);
            let p = game.players.get_mut(actor).unwrap();
            *p.resources.get_mut("iron").unwrap() -= 1;
            *p.resources.get_mut("coal").unwrap() -= 1;
            game.board
                .get_mut(plot)
                .unwrap()
                .upgrade_route(crate::RouteTier::Railroad);
            if let Some(city) = new_railroad_connection(game, actor, plot) {
                historic_moment(game, actor, HistoricMoment::RailroadConnected { city });
            }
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
    game.units.get_mut(id).unwrap().mark_activity();
    game.units.get_mut(id).unwrap().movement = crate::MovementPoints::ZERO;
    if game.units.get(id).unwrap().charges == 0 {
        remove_unit(rules, game, id);
    }
    if let EngineerWork::Contribute { city } = work {
        crate::engine::complete_city_production(rules, game, city, &mut Vec::new());
    }
}
