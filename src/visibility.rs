//! Player knowledge snapshots. Observing a game never reads RNG or reveals hidden truth.
use crate::{ids::*, model::*};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Public foreign-city facts. Private city state exists only for owned entities.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CityView {
    pub owner: PlayerId,
    pub founder: PlayerId,
    pub name: String,
    pub plot: PlotId,
    pub population: u32,
    pub hp: i32,
    pub walls: i32,
    pub capital: bool,
    pub owned: Option<City>,
}
impl CityView {
    fn new(city: &City, observer: PlayerId) -> Self {
        Self {
            owner: city.owner,
            founder: city.founder,
            name: city.name.clone(),
            plot: city.plot,
            population: city.population,
            hp: city.hp,
            walls: city.walls,
            capital: city.capital,
            owned: (city.owner == observer).then(|| city.clone()),
        }
    }
}
/// Visible military identity and health; movement, orders, charges and religion are private.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnitView {
    pub owner: PlayerId,
    pub kind: String,
    pub plot: PlotId,
    pub hp: i32,
    pub embarked: bool,
    pub owned: Option<Unit>,
}
impl UnitView {
    pub fn from_unit(unit: &Unit, observer: PlayerId) -> Self {
        Self {
            owner: unit.owner,
            kind: unit.kind.clone(),
            plot: unit.plot,
            hp: unit.hp,
            embarked: unit.embarked,
            owned: (unit.owner == observer).then(|| unit.clone()),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Observation {
    pub domains: DomainViews,
    pub player_id: PlayerId,
    /// Own private state; knowledge maps are moved into the top-level fields below.
    pub player: Player,
    pub turn: u32,
    pub width: u32,
    pub height: u32,
    pub wrap_x: bool,
    pub known_tiles: BTreeMap<PlotId, Plot>,
    pub visible: BTreeSet<PlotId>,
    pub cities: Vec<(CityId, CityView)>,
    pub units: Vec<(UnitId, UnitView)>,
    /// Only the observer's city assignments and growth counters.
    pub city_economy: crate::city_economy::State,
    /// Own aircraft/arsenal and currently visible fallout.
    pub air: crate::air::State,
    pub espionage: crate::espionage::Observation,
    pub geography: crate::geography::Observation,
}

/// Each domain exposes its own redacted view. Rules-dependent views are populated
/// by `observe_with_rules`; `None` explicitly means the view was not requested.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DomainViews {
    pub trade: Option<crate::trade::Observation>,
    pub religion: Option<crate::religion::Observation>,
    pub tactics: Option<crate::tactics::Observation>,
    pub culture: Option<crate::culture::CultureObservation>,
    pub people: Option<crate::culture::PeopleObservation>,
    pub diplomacy: Option<crate::diplomacy::Observation>,
    pub environment: Option<crate::environment::EnvironmentObservation>,
    pub rock_bands: Option<crate::rock_bands::State>,
}

/// Approximation: unit-defined sight without elevation occlusion, radius-three around cities.
pub fn refresh_visibility(rules: &crate::rules::Ruleset, game: &mut Game) {
    let viewers: Vec<_> = game.players.ids().collect();
    for id in viewers {
        let mut visible = BTreeSet::new();
        for (unit_id, unit) in game.units.iter().filter(|(_, u)| {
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
                crate::query::unit_stats(rules, game, unit_id).map_or(2, |d| d.sight),
                crate::tactics::has(game, unit_id, "sentry"),
                &mut visible,
            );
        }
        for plot in crate::culture::people_sight_sources(game, id) {
            reveal_radius(game, plot, 2, false, &mut visible);
        }
        for (_, city) in game.cities.iter().filter(|(_, c)| c.owner == id) {
            reveal_radius(game, city.plot, 3, false, &mut visible);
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
                        && !v
                            .resource
                            .as_ref()
                            .is_some_and(|key| crate::culture::resource_revealed(game, id, key))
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
        let new_contacts: Vec<_> = met
            .iter()
            .copied()
            .filter(|target| !game.players.get(id).unwrap().met.contains(target))
            .collect();
        if let Some(player) = game.players.get_mut(id) {
            player.discovered.extend(visible.iter().copied());
            player.known_plots.extend(known);
            player.visible = visible;
            player.met.extend(met);
        }
        for target in new_contacts {
            crate::diplomacy::on_players_met(rules, game, id, target);
        }
    }
    crate::geography::refresh_discoveries(rules, game);
}
fn reveal_radius(
    game: &Game,
    center: PlotId,
    radius: u32,
    ignore_woods: bool,
    visible: &mut BTreeSet<PlotId>,
) {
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
                if crate::geography::line_of_sight_with_woods(game, center, p, ignore_woods) {
                    visible.insert(p);
                }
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
        .map(|(id, c)| (id, CityView::new(c, player_id)))
        .collect();
    let units = game
        .units
        .iter()
        .filter(|(_, u)| {
            u.owner == player_id || u.kind != "spy" && player.visible.contains(&u.plot)
        })
        .map(|(id, u)| (id, UnitView::from_unit(u, player_id)))
        .collect();
    let mut city_economy = game.systems.city_economy.clone();
    city_economy
        .cities
        .retain(|id, _| game.cities.get(*id).is_some_and(|c| c.owner == player_id));
    let mut air = game.systems.air.clone();
    air.aircraft
        .retain(|id, _| game.units.get(*id).is_some_and(|u| u.owner == player_id));
    air.arsenals.retain(|id, _| *id == player_id);
    air.fallout.retain(|id, _| player.visible.contains(id));
    Ok(Observation {
        domains: DomainViews::default(),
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
        geography: crate::geography::observe(game, player_id),
    })
}

/// Full external-policy view, assembled only through each domain's visibility contract.
pub fn observe_with_rules(
    rules: &crate::rules::Ruleset,
    game: &Game,
    actor: PlayerId,
) -> Result<Observation, String> {
    let mut view = observe(game, actor)?;
    view.domains = DomainViews {
        trade: Some(crate::trade::observe(rules, game, actor)),
        religion: crate::religion::observe(rules, game, actor),
        tactics: Some(crate::tactics::observe(rules, game, actor)),
        culture: Some(crate::culture::observation_with_rules(rules, game, actor)),
        people: Some(crate::culture::observe_people(game, actor)),
        diplomacy: Some(crate::diplomacy::observe(game, actor)),
        environment: Some(crate::environment::observation(game, actor)),
        rock_bands: Some(crate::rock_bands::observation(game, actor)),
    };
    Ok(view)
}
