use crate::{
    MovementPoints,
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Unit},
    query::{self, Landing, movement},
    rules::{Domain, Ruleset, UnitClass},
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(crate) fn candidates(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<UnitId> {
    if super::barbarian(game) != Some(actor) {
        return Vec::new();
    }
    game.players
        .get(actor)
        .into_iter()
        .flat_map(|player| player.units.iter().copied())
        .filter(|id| {
            game.systems.npc.captives.contains_key(id)
                || game.systems.tactics.civilian_origins.contains_key(id)
        })
        .filter(|&id| {
            game.units.get(id).is_some_and(|unit| {
                unit.hp > 0
                    && unit.owner == actor
                    && !unit.movement.is_empty()
                    && !crate::tactics::is_escorted(game, id)
                    && rules
                        .units
                        .get(unit.kind.as_str())
                        .is_some_and(|definition| {
                            definition.class == UnitClass::Civilian
                                && definition.domain == Domain::Land
                        })
            })
        })
        .collect()
}

#[derive(Clone, Copy)]
pub(crate) struct Waypoint {
    pub plot: PlotId,
    pub can_stop: bool,
}

struct Reachable {
    plot: PlotId,
    remaining: MovementPoints,
    allowance: Option<MovementPoints>,
    embarked: bool,
    landing: Landing,
    path: Vec<Waypoint>,
}

#[derive(Default)]
struct ThreatOccupancy {
    combat_units: Vec<UnitId>,
    visible_positions: BTreeSet<PlotId>,
}

fn reach(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    threats: &ThreatOccupancy,
) -> Vec<Reachable> {
    let mut positions = vec![Reachable {
        plot: unit.plot,
        remaining: unit.movement,
        allowance: unit.movement_start,
        embarked: unit.embarked,
        landing: Landing::Open,
        path: Vec::new(),
    }];
    if !crate::unit_orders::has_route_domain(rules, unit) {
        return positions;
    }
    let mut indices = BTreeMap::from([((unit.plot, unit.embarked), 0)]);
    let mut pending = VecDeque::from([0]);
    let mut projected = unit.clone();
    let geometry = game.board.geometry();
    while let Some(index) = pending.pop_front() {
        let current = &positions[index];
        if current.remaining.is_empty() || current.landing == Landing::StopOnly {
            continue;
        }
        projected.plot = current.plot;
        projected.embarked = current.embarked;
        projected.movement_start = current.allowance;
        projected.movement = current.remaining;
        let path = current.path.clone();
        let Some(hex) = geometry.hex(projected.plot) else {
            continue;
        };
        // Native direction zero is the simulator's last axial direction.
        let neighbors = (5..11).filter_map(|direction| geometry.id_at(hex.neighbor(direction)));
        for plot in neighbors.filter(|&plot| plot != projected.plot) {
            let Some((step, mut landing)) = movement::quote_homeland_step(
                rules,
                game,
                id,
                &projected,
                plot,
                &threats.combat_units,
            ) else {
                continue;
            };
            if threats.visible_positions.contains(&plot) {
                landing = Landing::StopOnly;
            }
            let key = (plot, step.embarked);
            let old = indices.get(&key).copied();
            if old.is_some_and(|old| positions[old].remaining >= step.remaining) {
                continue;
            }
            let mut path = path.clone();
            path.push(Waypoint {
                plot,
                can_stop: landing.can_stop(),
            });
            let next = Reachable {
                plot,
                remaining: step.remaining,
                allowance: step.allowance,
                embarked: step.embarked,
                landing,
                path,
            };
            let index = if let Some(old) = old {
                positions[old] = next;
                old
            } else {
                let index = positions.len();
                positions.push(next);
                indices.insert(key, index);
                index
            };
            pending.push_back(index);
        }
    }
    positions
}

pub(super) fn one_turn_landings(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    ignored_combat: &[UnitId],
) -> impl Iterator<Item = (PlotId, MovementPoints)> + use<> {
    let occupancy = ThreatOccupancy {
        combat_units: ignored_combat.to_vec(),
        ..ThreatOccupancy::default()
    };
    reach(rules, game, id, unit, &occupancy)
        .into_iter()
        .filter(|position| position.landing.can_stop())
        .map(|position| (position.plot, position.remaining))
}

pub(crate) fn influence(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<PlotId, i16> {
    use crate::fortifications::{self, FortifiedSiteId};

    let mut map = BTreeMap::<_, i16>::new();
    let mut occupancies = BTreeMap::<PlayerId, ThreatOccupancy>::new();
    let mut add = |plot, weight| {
        let danger = map.entry(plot).or_default();
        *danger = danger.wrapping_add(weight as i16);
    };
    for (id, unit) in visible_hostile_combat(rules, game, actor) {
        let Some(stats) = query::unit_stats(rules, game, id) else {
            continue;
        };
        let weight = if stats.bombard > 0 {
            stats.melee.max(stats.bombard - 17)
        } else {
            stats.melee.max(stats.ranged)
        };
        let mut projected = unit.clone();
        projected.reset_movement(crate::readiness::movement_allowance(rules, game, id));
        let occupancy = occupancies.entry(unit.owner).or_insert_with(|| {
            let mut occupancy = ThreatOccupancy::default();
            for (enemy, state) in game.units.iter() {
                if state.hp <= 0
                    || !query::at_war(game, unit.owner, state.owner)
                    || !crate::tactics::military_kind(rules, &state.kind)
                {
                    continue;
                }
                occupancy.combat_units.push(enemy);
                if crate::visibility::unit_visible(rules, game, unit.owner, enemy) {
                    occupancy.visible_positions.insert(state.plot);
                }
            }
            occupancy
        });
        let can_raid = crate::civilization::complete::can_coastal_raid(rules, game, id);
        let mut coverage = BTreeSet::new();
        for position in reach(rules, game, id, &projected, occupancy) {
            coverage.insert(position.plot);
            if can_raid {
                coverage.extend(
                    game.board
                        .neighbors(position.plot)
                        .into_iter()
                        .filter(|&plot| {
                            game.board
                                .get(plot)
                                .is_some_and(|tile| !query::is_water(tile))
                        }),
                );
            }
            if !position.remaining.is_empty() && position.landing == Landing::Open {
                coverage.extend(within(game, position.plot, stats.range));
            }
        }
        for plot in coverage {
            add(plot, weight);
        }
    }
    let visible = &game.players.get(actor).unwrap().visible;
    for (city, state) in game.cities.iter() {
        if !query::at_war(game, actor, state.owner) {
            continue;
        }
        for id in fortifications::sites(game, city) {
            let Some(site) = fortifications::site(rules, game, id)
                .filter(|site| site.completed && site.inner_hp > 0 && visible.contains(&site.plot))
            else {
                continue;
            };
            let defense = match id {
                FortifiedSiteId::City(city) => {
                    crate::tactics::city_defense_strength(rules, game, city)
                }
                FortifiedSiteId::District(district) => {
                    fortifications::district_defense(rules, game, district)
                }
            };
            add(site.plot, defense);
            let attack = crate::tactics::city_ranged_strength(rules, game, city);
            if site.remaining > 0 && attack > 0 {
                for plot in within(game, site.plot, 2)
                    .into_iter()
                    .filter(|&plot| plot != site.plot)
                {
                    add(plot, attack);
                }
            }
            for plot in game.board.neighbors(site.plot) {
                add(plot, 1);
            }
        }
    }
    map
}

fn visible_hostile_combat<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = (UnitId, &'a Unit)> {
    game.units.iter().filter(move |&(id, unit)| {
        unit.hp > 0
            && query::at_war(game, actor, unit.owner)
            && crate::tactics::military_kind(rules, &unit.kind)
            && game.board.get(unit.plot).is_some()
            && crate::visibility::unit_visible(rules, game, actor, id)
    })
}

fn within(game: &Game, center: PlotId, range: u32) -> BTreeSet<PlotId> {
    let mut reached = BTreeSet::from([center]);
    let mut ring = vec![center];
    for _ in 0..range {
        ring = ring
            .into_iter()
            .flat_map(|plot| game.board.neighbors(plot))
            .filter(|&plot| reached.insert(plot))
            .collect();
        if ring.is_empty() {
            break;
        }
    }
    reached
}

pub(crate) fn choose(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    influence: &BTreeMap<PlotId, i16>,
    reserved: &BTreeSet<PlotId>,
) -> Option<Vec<Waypoint>> {
    let unit = game.units.get(id)?;
    let danger_at = |plot| influence.get(&plot).copied().unwrap_or_default();
    if unit.hp <= 0 || unit.movement.is_empty() || danger_at(unit.plot) <= 0 {
        return None;
    }
    let blockers: BTreeSet<_> = visible_hostile_combat(rules, game, unit.owner)
        .map(|(_, hostile)| hostile.plot)
        .collect();
    let mut best: Option<(Destination, Vec<Waypoint>)> = None;
    for candidate in reach(rules, game, id, unit, &ThreatOccupancy::default())
        .into_iter()
        .skip(1)
    {
        let plot = candidate.plot;
        if plot == unit.plot
            || !candidate.landing.can_stop()
            || reserved.contains(&plot)
            || blockers.contains(&plot)
            || crate::air::fallout_at(game, plot)
        {
            continue;
        }
        let next = Destination {
            danger: danger_at(plot),
            remaining: candidate.remaining,
            distance: game.board.distance(unit.plot, plot).unwrap_or_default(),
            water: game.board.get(plot).is_some_and(query::is_water),
        };
        if best
            .as_ref()
            .is_none_or(|(best, _)| next.preferred_to(*best))
        {
            best = Some((next, candidate.path));
        }
    }
    // Homeland requests Fortify when it cannot escape. Stock captives cannot fortify.
    best.map(|(_, path)| path)
}

#[derive(Clone, Copy)]
struct Destination {
    danger: i16,
    remaining: MovementPoints,
    distance: u32,
    water: bool,
}

impl Destination {
    fn preferred_to(self, other: Self) -> bool {
        if self.danger <= 0 {
            return other.danger > 0 || self.remaining < other.remaining;
        }
        other.danger > 0
            && (!self.water || other.water)
            && (self.danger < other.danger
                || self.danger == other.danger && self.distance > other.distance)
    }
}
