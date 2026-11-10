//! Player knowledge snapshots. Observing a game never reads RNG or reveals hidden truth.
use crate::{ids::*, model::*};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Observation {
    pub player_id: PlayerId,
    /// Own private state; knowledge maps are moved into the top-level fields below.
    pub player: Player,
    pub turn: u32,
    pub width: u32,
    pub height: u32,
    pub wrap_x: bool,
    pub known_tiles: BTreeMap<PlotId, Plot>,
    pub visible: BTreeSet<PlotId>,
    pub cities: Vec<(CityId, City)>,
    pub units: Vec<(UnitId, Unit)>,
    /// Only the observer's city assignments and growth counters.
    pub city_economy: crate::city_economy::State,
    /// Own aircraft/arsenal and fallout on discovered plots.
    pub air: crate::air::State,
    pub espionage: crate::espionage::Observation,
}

/// Approximation: unit-defined sight without elevation occlusion, radius-three around cities.
pub fn refresh_visibility(rules: &crate::rules::Ruleset, game: &mut Game) {
    let viewers: Vec<_> = game.players.ids().collect();
    for id in viewers {
        let mut visible = BTreeSet::new();
        for (_, unit) in game.units.iter().filter(|(_, u)| {
            u.owner == id
                && u.kind != "spy"
                && rules
                    .units
                    .get(&u.kind)
                    .is_none_or(|d| d.domain != crate::rules::Domain::Air)
        }) {
            reveal_radius(
                game,
                unit.plot,
                rules.units.get(&unit.kind).map_or(2, |d| d.sight),
                &mut visible,
            );
        }
        for (_, city) in game.cities.iter().filter(|(_, c)| c.owner == id) {
            reveal_radius(game, city.plot, 3, &mut visible);
            visible.extend(city.territory.iter().copied());
        }
        let technologies = &game.players.get(id).unwrap().technologies;
        let known: Vec<_> = visible
            .iter()
            .filter_map(|p| {
                game.board.get(*p).cloned().map(|mut v| {
                    if v.resource
                        .as_ref()
                        .and_then(|k| rules.resources.get(k))
                        .and_then(|r| r.reveal_technology.as_ref())
                        .is_some_and(|k| !technologies.contains(k))
                    {
                        v.resource = None;
                    }
                    (*p, v)
                })
            })
            .collect();
        let met: Vec<_> = game
            .units
            .iter()
            .filter(|(_, u)| u.kind != "spy" && visible.contains(&u.plot))
            .map(|(_, u)| u.owner)
            .chain(
                game.cities
                    .iter()
                    .filter(|(_, c)| visible.contains(&c.plot))
                    .map(|(_, c)| c.owner),
            )
            .filter(|p| *p != id)
            .collect();
        if let Some(player) = game.players.get_mut(id) {
            player.discovered.extend(visible.iter().copied());
            player.known_plots.extend(known);
            player.visible = visible;
            player.met.extend(met);
        }
    }
}
fn reveal_radius(game: &Game, center: PlotId, radius: u32, visible: &mut BTreeSet<PlotId>) {
    let Some(hex) = game.board.hex(center) else {
        return;
    };
    let radius = radius as i32;
    for dq in -radius..=radius {
        for dr in (-radius).max(-dq - radius)..=radius.min(-dq + radius) {
            if let Some(p) = game.board.id_at(crate::hex::Hex {
                q: hex.q + dq,
                r: hex.r + dr,
            }) {
                visible.insert(p);
            }
        }
    }
}

pub fn observe(game: &Game, player_id: PlayerId) -> Result<Observation, String> {
    let mut player = game.players.get(player_id).ok_or("unknown player")?.clone();
    let cities = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == player_id || player.visible.contains(&c.plot))
        .map(|(id, c)| {
            if c.owner == player_id {
                return (id, c.clone());
            }
            // Only publicly visible attributes. Private economy, citizens and religion are omitted.
            (
                id,
                City {
                    owner: c.owner,
                    founder: c.founder,
                    name: c.name.clone(),
                    plot: c.plot,
                    population: c.population,
                    hp: c.hp,
                    walls: c.walls,
                    capital: c.capital,
                    ..City::default()
                },
            )
        })
        .collect();
    let units = game
        .units
        .iter()
        .filter(|(_, u)| {
            u.owner == player_id || u.kind != "spy" && player.visible.contains(&u.plot)
        })
        .map(|(id, u)| {
            if u.owner == player_id {
                return (id, u.clone());
            }
            (
                id,
                Unit {
                    owner: u.owner,
                    kind: u.kind.clone(),
                    plot: u.plot,
                    hp: u.hp,
                    embarked: u.embarked,
                    ..Unit::default()
                },
            )
        })
        .collect();
    let mut city_economy = game.systems.city_economy.clone();
    city_economy
        .cities
        .retain(|id, _| game.cities.get(*id).is_some_and(|c| c.owner == player_id));
    let mut air = game.systems.air.clone();
    air.aircraft
        .retain(|id, _| game.units.get(*id).is_some_and(|u| u.owner == player_id));
    air.arsenals.retain(|id, _| *id == player_id);
    air.fallout.retain(|id, _| player.discovered.contains(id));
    Ok(Observation {
        player_id,
        turn: game.turn,
        width: game.board.width,
        height: game.board.height,
        wrap_x: game.board.wrap_x,
        known_tiles: std::mem::take(&mut player.known_plots),
        visible: std::mem::take(&mut player.visible),
        player,
        cities,
        units,
        city_economy,
        air,
        espionage: crate::espionage::observe(game, player_id),
    })
}
