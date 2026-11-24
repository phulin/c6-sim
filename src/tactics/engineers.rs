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

pub(crate) struct Plan {
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
    charge_cost: u32,
    effect: Effect,
}

enum Effect {
    Route {
        tier: crate::RouteTier,
        railroad_cost: Option<RailroadCost>,
    },
    Improvement(&'static str),
    Contribute {
        city: CityId,
        credit: i32,
    },
}

struct RailroadCost {
    iron: i32,
    coal: i32,
}

pub(super) fn contribution_site(
    rules: &Ruleset,
    production: &Production,
    distance_to: impl FnOnce(PlotId) -> Option<u32>,
) -> bool {
    match production {
        Production::District { kind, plot, .. } => {
            let base = rules
                .unique_content
                .get(kind.as_str())
                .and_then(|d| d.replaces.as_deref())
                .unwrap_or(kind);
            (crate::canals::is_canal(rules, kind) || matches!(base, "aqueduct" | "dam"))
                && distance_to(*plot).is_some_and(|d| d <= 1)
        }
        Production::Building(kind) => kind.as_str() == "flood_barrier",
        _ => false,
    }
}

fn contribution_credit(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit_plot: PlotId,
    city: CityId,
) -> Option<i32> {
    let c = game.cities.get(city)?;
    if c.owner != actor || !c.territory.contains(&unit_plot) {
        return None;
    }
    let production = c.production.as_ref()?;
    if !contribution_site(rules, production, |plot| {
        game.board.distance(unit_plot, plot)
    }) {
        return None;
    }
    let investment = c.production_bank.investment(production)?;
    let cost = crate::query::production_cost_in_city(rules, game, city, production)?;
    (crate::production::ProductionWork::from_hundredths(cost) > investment.invested)
        .then_some(cost / 5)
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    work: &EngineerWork,
) -> Result<Plan, String> {
    let player = command_player(game, actor)?;
    prepare_for_player(rules, game, actor, player, unit, work)
        .ok_or_else(|| "tactical prerequisites unmet".into())
}

pub(super) fn prepare_for_player(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
    unit: UnitId,
    work: &EngineerWork,
) -> Option<Plan> {
    let u = game.units.get(unit)?;
    let charge_cost = u32::from(!matches!(work, EngineerWork::Railroad));
    if u.kind != "military_engineer"
        || u.owner != actor
        || u.movement.is_empty()
        || u.embarked
        || u.charges < charge_cost
    {
        return None;
    }
    let plot = match work {
        EngineerWork::MountainTunnel { plot } => *plot,
        _ => u.plot,
    };
    let t = game.board.get(plot)?;
    let ordinary_land = !matches!(
        t.terrain,
        Terrain::Coast | Terrain::Ocean | Terrain::Mountain
    );
    let neutral_or_owned = t.owner.is_none_or(|owner| owner == actor);
    let empty_site = t.city.is_none() && t.district.is_none() && t.improvement.is_none();
    let tech = |key| player.technologies.contains(key);
    let effect = match *work {
        EngineerWork::Road if ordinary_land && neutral_or_owned && !t.road.exists() => {
            Effect::Route {
                tier: crate::RouteTier::for_era(player.era),
                railroad_cost: None,
            }
        }
        EngineerWork::MissileSilo
            if ordinary_land
                && t.owner == Some(actor)
                && empty_site
                && !t.hills
                && tech("rocketry") =>
        {
            Effect::Improvement("missile_silo")
        }
        EngineerWork::Contribute { city } => Effect::Contribute {
            city,
            credit: contribution_credit(rules, game, actor, plot, city)?,
        },
        EngineerWork::Fort
            if ordinary_land
                && neutral_or_owned
                && empty_site
                && t.feature.is_none()
                && tech("siege_tactics") =>
        {
            Effect::Improvement("fort")
        }
        EngineerWork::Airstrip
            if u.hp > 0
                && tech("flight")
                && airstrip_site(t, actor)
                && crate::engine::workers::unrestricted(game, plot) =>
        {
            Effect::Improvement("airstrip")
        }
        EngineerWork::Railroad
            if ordinary_land
                && neutral_or_owned
                && t.road != crate::RouteTier::Railroad
                && tech("steam_power") =>
        {
            let cost = RailroadCost { iron: 1, coal: 1 };
            if player.available_resource("iron") < cost.iron
                || player.available_resource("coal") < cost.coal
            {
                return None;
            }
            Effect::Route {
                tier: crate::RouteTier::Railroad,
                railroad_cost: Some(cost),
            }
        }
        EngineerWork::MountainTunnel { .. }
            if game.board.distance(u.plot, plot) == Some(1)
                && tech("chemistry")
                && t.terrain == Terrain::Mountain
                && t.owner == Some(actor)
                && t.improvement.is_none() =>
        {
            Effect::Improvement("mountain_tunnel")
        }
        _ => return None,
    };
    Some(Plan {
        actor,
        unit,
        plot,
        charge_cost,
        effect,
    })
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

impl Plan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            unit,
            plot,
            charge_cost,
            effect,
        } = self;
        match &effect {
            Effect::Contribute { city, credit } => {
                crate::production::add(rules, game, *city, *credit)
                    .expect("validated engineer commitment");
            }
            Effect::Route {
                tier,
                railroad_cost,
            } => {
                if let Some(cost) = railroad_cost {
                    let p = game.players.get_mut(actor).unwrap();
                    crate::unit_economy::spend_available(p, "iron", cost.iron)
                        .expect("railroad iron was available");
                    crate::unit_economy::spend_available(p, "coal", cost.coal)
                        .expect("railroad coal was available");
                    crate::resources::note_resource_owner_change(game, actor);
                    crate::environment::record_resource_burn(game, actor, "coal", cost.coal);
                }
                game.board.get_mut(plot).unwrap().upgrade_route(*tier);
                if railroad_cost.is_some()
                    && let Some(city) = new_railroad_connection(game, actor, plot)
                {
                    historic_moment(game, actor, HistoricMoment::RailroadConnected { city });
                }
            }
            Effect::Improvement(kind) => {
                game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                    kind: game.improvement_kind_for_key(kind),
                    pillaged: false,
                });
                if *kind == "airstrip" {
                    crate::air::record_airstrip_builder(rules, game, plot, actor);
                }
                crate::movement::portals::attach(rules, game, plot);
                crate::engine::emit_game_event(
                    game,
                    crate::engine::GameEvent::ImprovementBuilt {
                        actor,
                        plot,
                        kind: (*kind).into(),
                    },
                );
                if *kind == "fort" {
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
        let engineer = game.units.get_mut(unit).unwrap();
        engineer.charges -= charge_cost;
        engineer.mark_activity();
        engineer.movement = crate::MovementPoints::ZERO;
        if engineer.charges == 0 {
            remove_unit(rules, game, unit);
        }
        if let Effect::Improvement(_) = effect {
            super::grant_built_improvement_fortification(rules, game, plot);
        }
        if let Effect::Contribute { city, .. } = effect {
            crate::engine::complete_city_production(rules, game, city, &mut Vec::new());
        }
        cleanup(game);
        vec!["tactical action completed".into()]
    }
}
