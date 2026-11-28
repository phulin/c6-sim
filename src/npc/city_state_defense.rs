use crate::{
    MovementPoints,
    action_space::{ActionFamily, Availability},
    content::STOCK_RULESET_ID,
    engine::{AttackTarget, Command},
    hex::{Board, Hex, visit_plot_rings},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Feature, Game, PlayerKind, Unit, UnitActivity},
    player_view::PlayerView,
    query,
    rules::{Domain, FormationClass, Ruleset, UnitClass, UnitDef},
    unit_orders::{PlannedRoute, plan_move_to_route, stock_operation_reachable_plots},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const THREAT_RADIUS: u32 = 3;
const MIN_ATTACK_RADIUS: u32 = 2;
const GARRISON_ADVANTAGE: i64 = 10;
const NAVAL_RALLY_RADIUS: i32 = 3;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CityStateDefenses(BTreeMap<CityId, CityDefense>);

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CityDefense {
    owner: PlayerId,
    // Keep the land roster under its original snapshot field name.
    members: BTreeSet<UnitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    naval: Option<NavalDefense>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct NavalDefense {
    members: BTreeSet<UnitId>,
    // An unset rally uses the City Center.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rally: Option<PlotId>,
}

impl CityDefense {
    fn members(&self) -> impl Iterator<Item = &UnitId> {
        self.members
            .iter()
            .chain(self.naval.iter().flat_map(|naval| &naval.members))
    }

    fn roster(&self, team: DefenseTeam) -> &BTreeSet<UnitId> {
        match team {
            DefenseTeam::Land => &self.members,
            DefenseTeam::Naval => &self.naval.as_ref().unwrap().members,
        }
    }

    fn roster_mut(&mut self, team: DefenseTeam) -> &mut BTreeSet<UnitId> {
        match team {
            DefenseTeam::Land => &mut self.members,
            DefenseTeam::Naval => &mut self.naval.as_mut().unwrap().members,
        }
    }
}

#[derive(Clone, Copy)]
enum DefenseTeam {
    Land,
    Naval,
}

#[derive(Clone, Copy)]
struct DefenseSite {
    city: CityId,
    owner: PlayerId,
    center: PlotId,
}

impl CityStateDefenses {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn contains_member(&self, unit: UnitId) -> bool {
        self.0.values().any(|defense| {
            defense.members.contains(&unit)
                || defense
                    .naval
                    .as_ref()
                    .is_some_and(|naval| naval.members.contains(&unit))
        })
    }
}

fn owned_city(game: &Game, city: CityId, owner: PlayerId) -> bool {
    game.cities
        .get(city)
        .is_some_and(|city| city.owner == owner)
        && game.players.get(owner).is_some_and(|player| {
            player.alive && player.kind == PlayerKind::CityState && player.cities.contains(&city)
        })
}

pub(super) fn reconcile(game: &mut Game) {
    let defenses = std::mem::take(&mut game.systems.npc.city_state_defenses.0);
    for (city, mut defense) in defenses {
        if !owned_city(game, city, defense.owner) {
            continue;
        }
        for members in std::iter::once(&mut defense.members)
            .chain(defense.naval.iter_mut().map(|naval| &mut naval.members))
        {
            members.retain(|&id| controlled(game, defense.owner, id).is_some());
        }
        game.systems.npc.city_state_defenses.0.insert(city, defense);
    }
}

pub(super) fn valid(game: &Game) -> bool {
    if game.ruleset_id != STOCK_RULESET_ID {
        return game.systems.npc.city_state_defenses.is_empty();
    }
    let mut assigned = BTreeSet::new();
    game.systems
        .npc
        .city_state_defenses
        .0
        .iter()
        .all(|(&city, defense)| {
            owned_city(game, city, defense.owner)
                && defense
                    .naval
                    .as_ref()
                    .and_then(|naval| naval.rally)
                    .is_none_or(|plot| game.board.get(plot).is_some())
                && defense
                    .members()
                    .all(|&id| assigned.insert(id) && controlled(game, defense.owner, id).is_some())
        })
}

pub(crate) fn start_from_city_build(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    if rules.id != STOCK_RULESET_ID {
        return;
    }
    let Some(player) = game
        .players
        .get(owner)
        .filter(|player| player.alive && player.kind == PlayerKind::CityState)
    else {
        return;
    };
    for &city in &player.cities {
        if game.systems.npc.city_state_threats.published(city) != Some(true)
            || game.systems.npc.city_state_defenses.0.contains_key(&city)
        {
            continue;
        }
        let Some(center) = game.cities.get(city).filter(|city| city.owner == owner) else {
            continue;
        };
        let naval =
            crate::geography::stock_coastal_land(game, center.plot).then(NavalDefense::default);
        game.systems.npc.city_state_defenses.0.insert(
            city,
            CityDefense {
                owner,
                members: BTreeSet::new(),
                naval,
            },
        );
    }
}

pub(crate) fn has_active_operation(game: &Game, owner: PlayerId) -> bool {
    game.systems
        .npc
        .city_state_defenses
        .0
        .values()
        .any(|defense| defense.owner == owner)
}

pub(crate) fn run_behavior(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    mut execute: impl FnMut(&mut Game, Command) -> bool,
) {
    if rules.id != STOCK_RULESET_ID {
        return;
    }
    let cities: Vec<_> = game
        .systems
        .npc
        .city_state_defenses
        .0
        .iter()
        .filter_map(|(&city, defense)| (defense.owner == owner).then_some(city))
        .collect();
    for city in cities {
        if game.systems.npc.city_state_threats.published(city) == Some(false) {
            game.systems.npc.city_state_defenses.0.remove(&city);
            continue;
        }
        let Some(center) = game.cities.get(city).map(|city| city.plot) else {
            continue;
        };
        let site = DefenseSite {
            city,
            owner,
            center,
        };
        refresh_naval_rally(rules, game, site);
        let threats = known_wartime_strength(rules, game, owner, center);
        let trained = game
            .systems
            .tactics
            .strongest_melee
            .get(&owner)
            .copied()
            .unwrap_or_default();
        let goal = threats + i64::from(trained);
        let land = recruit(rules, game, site, DefenseTeam::Land, center, goal);
        let naval = recruit_naval(rules, game, site, goal);
        let teams = std::iter::once(&land).chain(naval.as_ref());
        if teams
            .clone()
            .all(|team| team_strength(rules, game, team) - threats <= GARRISON_ADVANTAGE)
        {
            garrison(
                rules,
                game,
                site,
                teams.clone().flatten().copied(),
                &mut execute,
            );
        }
        for team in teams {
            attack_nearby(rules, game, team, &mut execute);
        }
        for team in std::iter::once(&land).chain(naval.as_ref()) {
            move_toward_center(rules, game, site, team, &mut execute);
        }
    }
}

fn recruit_naval(
    rules: &Ruleset,
    game: &mut Game,
    site: DefenseSite,
    goal: i64,
) -> Option<Vec<UnitId>> {
    let naval = game.systems.npc.city_state_defenses.0[&site.city]
        .naval
        .as_ref()?;
    let rally = naval.rally;
    let prior_count = naval.members.len();
    let team = recruit(
        rules,
        game,
        site,
        DefenseTeam::Naval,
        rally.unwrap_or(site.center),
        goal,
    );
    let members = game.systems.npc.city_state_defenses.0[&site.city].roster(DefenseTeam::Naval);
    if members.len() != prior_count {
        refresh_naval_rally(rules, game, site);
    }
    Some(team)
}

fn refresh_naval_rally(rules: &Ruleset, game: &mut Game, site: DefenseSite) {
    let Some(naval) = game.systems.npc.city_state_defenses.0[&site.city]
        .naval
        .as_ref()
    else {
        return;
    };
    let rally = naval.rally.unwrap_or(site.center);
    let Some(proposed) = projected_naval_rally(rules, game, site, naval, rally) else {
        return;
    };
    let Some(tile) = game.board.get(proposed) else {
        return;
    };
    let accepted = (tile.owner.is_none_or(|owner| owner == site.owner)
        && (query::is_water(tile) || query::is_passable_land(tile))
        && tile.feature != Some(Feature::Ice)
        && crate::geography::passable(game, proposed))
    .then_some(proposed);
    // Live ships can send a land proposal to the first physical water even
    // when the proposed land or the first water cannot serve as a destination.
    let adjusted = if query::is_water(tile) {
        accepted
    } else {
        first_water_rally(game, site.center).or(accepted)
    };
    if let Some(adjusted) = adjusted.filter(|&adjusted| adjusted != rally) {
        game.systems
            .npc
            .city_state_defenses
            .0
            .get_mut(&site.city)
            .unwrap()
            .naval
            .as_mut()
            .unwrap()
            .rally = (adjusted != site.center).then_some(adjusted);
    }
}

fn projected_naval_rally(
    rules: &Ruleset,
    game: &Game,
    site: DefenseSite,
    naval: &NavalDefense,
    rally: PlotId,
) -> Option<PlotId> {
    let board = &game.board;
    let direction = plot_delta(board, site.center, rally);
    let mut best_dot = 0.0;
    let mut live_ship = false;
    for unit in naval.members.iter().filter_map(|&id| {
        controlled(game, site.owner, id).filter(|unit| {
            rules
                .units
                .get_kind(&unit.kind)
                .is_some_and(|def| def.domain == Domain::Sea)
        })
    }) {
        live_ship = true;
        let rally_dot = axial_dot(plot_delta(board, rally, unit.plot), direction);
        if rally_dot < best_dot {
            let target_dot = axial_dot(plot_delta(board, site.center, unit.plot), direction);
            if rally_dot * target_dot <= 0.0 {
                best_dot = rally_dot;
            }
        }
    }
    if !live_ship {
        return None;
    }
    if best_dot == 0.0 {
        return Some(rally);
    }
    let origin = board.hex(rally)?;
    let length_squared = f64::from(axial_dot(direction, direction));
    let project = |component| (f64::from(component) * f64::from(best_dot) / length_squared) as i32;
    board.id_at(Hex {
        q: origin.q - project(direction.q),
        r: origin.r - project(direction.r),
    })
}

fn plot_delta(board: &Board, a: PlotId, b: PlotId) -> Hex {
    let width = board.width as i32;
    let wrap = |delta| {
        if board.wrap_x && delta > width / 2 {
            delta - width
        } else if board.wrap_x && delta < -(width / 2) {
            delta + width
        } else {
            delta
        }
    };
    let row_a = (a.0 / board.width) as i32;
    let row_b = (b.0 / board.width) as i32;
    let column_a = (a.0 % board.width) as i32;
    let column_b = (b.0 % board.width) as i32;
    // The column wraps in offset coordinates and again after axial conversion.
    let offset = wrap(column_b - column_a);
    Hex {
        q: wrap(-offset - row_a / 2 + row_b / 2),
        r: row_a - row_b,
    }
}

fn axial_dot(a: Hex, b: Hex) -> f32 {
    let (aq, ar) = (a.q as f32, a.r as f32);
    let (bq, br) = (b.q as f32, b.r as f32);
    3.0 * (aq + ar / 2.0) * (bq + br / 2.0) + 2.25 * ar * br
}

fn first_water_rally(game: &Game, center: PlotId) -> Option<PlotId> {
    let geometry = game.board.geometry();
    let mut rally = None;
    visit_plot_rings(geometry.hex(center)?, NAVAL_RALLY_RADIUS, |hex| {
        if rally.is_none()
            && let Some(plot) = geometry.id_at(hex)
            && game.board.get(plot).is_some_and(query::is_water)
        {
            rally = Some(plot);
        }
    });
    rally
}

fn known_wartime_strength(rules: &Ruleset, game: &Game, owner: PlayerId, center: PlotId) -> i64 {
    super::opening_combat::targets_sightings(game, owner)
        .into_iter()
        .flatten()
        .filter(|sighting| {
            sighting.age <= 2
                && sighting.hp > 0
                && game
                    .players
                    .get(sighting.owner)
                    .is_some_and(|player| player.alive)
                && query::at_war(game, owner, sighting.owner)
                && game
                    .board
                    .distance(center, sighting.plot)
                    .is_some_and(|distance| distance <= THREAT_RADIUS)
        })
        .filter_map(|sighting| rules.units.get_kind(sighting.kind))
        .filter(|def| def.formation_class() != FormationClass::Civilian)
        .map(|def| i64::from(def.melee.max(def.ranged)))
        .sum()
}

fn eligible_definition<'a>(
    rules: &'a Ruleset,
    unit: &Unit,
    team: DefenseTeam,
) -> Option<&'a UnitDef> {
    rules.units.get_kind(&unit.kind).filter(|def| match team {
        DefenseTeam::Land => {
            def.domain == Domain::Land && def.formation_class() == FormationClass::LandCombat
        }
        DefenseTeam::Naval => {
            def.domain == Domain::Sea
                && matches!(
                    def.class,
                    UnitClass::NavalMelee
                        | UnitClass::NavalRanged
                        | UnitClass::NavalRaider
                        | UnitClass::NavalCarrier
                )
        }
    })
}

fn controlled(game: &Game, owner: PlayerId, id: UnitId) -> Option<&Unit> {
    game.units
        .get(id)
        .filter(|unit| unit.owner == owner && unit.hp > 0)
}

fn team_strength(rules: &Ruleset, game: &Game, members: &[UnitId]) -> i64 {
    members
        .iter()
        .filter_map(|&id| power(rules, game, id))
        .sum()
}

fn power(rules: &Ruleset, game: &Game, id: UnitId) -> Option<i64> {
    let unit = game.units.get(id)?;
    let def = rules.units.get_kind(&unit.kind)?;
    Some(i64::from(def.melee.max(def.ranged)))
}

fn recruit(
    rules: &Ruleset,
    game: &mut Game,
    site: DefenseSite,
    kind: DefenseTeam,
    rally: PlotId,
    goal: i64,
) -> Vec<UnitId> {
    let DefenseSite { city, owner, .. } = site;
    let defenses = &game.systems.npc.city_state_defenses;
    let mut team: Vec<_> = defenses.0[&city]
        .roster(kind)
        .iter()
        .copied()
        .filter(|&id| {
            controlled(game, owner, id)
                .and_then(|unit| eligible_definition(rules, unit, kind))
                .is_some()
        })
        .collect();
    let mut strength = team_strength(rules, game, &team);
    if strength >= goal {
        return team;
    }
    let mut candidates: Vec<_> = game
        .units
        .ids_for_owner_in_slot_order(owner)
        .filter_map(|id| {
            let unit = controlled(game, owner, id)?;
            let definition = eligible_definition(rules, unit, kind)?;
            if unit.activity != UnitActivity::Idle
                || !unit.needs_orders()
                || unit.embarked
                || game.systems.npc.units.contains_key(&id)
                || game.systems.npc.captives.contains_key(&id)
                || defenses.contains_member(id)
                || game.systems.npc.city_state_assaults.contains_member(id)
                || crate::tactics::is_escorted(game, id)
            {
                return None;
            }
            let owner_id = match kind {
                DefenseTeam::Land => None,
                DefenseTeam::Naval => game.units.stock_owner_unit_id(id).map(|word| word.raw()),
            };
            let distance = game.board.distance(unit.plot, rally)?;
            Some((
                (distance, owner_id.is_none(), owner_id),
                id,
                i64::from(definition.melee.max(definition.ranged)),
            ))
        })
        .collect();
    candidates.sort_by_key(|&(order, _, _)| order);
    let members = game
        .systems
        .npc
        .city_state_defenses
        .0
        .get_mut(&city)
        .unwrap()
        .roster_mut(kind);
    for (_, id, power) in candidates {
        if strength >= goal {
            break;
        }
        members.insert(id);
        team.push(id);
        strength += power;
    }
    team
}

fn route(rules: &Ruleset, game: &Game, unit: UnitId, destination: PlotId) -> Option<PlannedRoute> {
    let view = PlayerView::new(rules, game).ok()?;
    let route = plan_move_to_route(
        rules,
        view.movement_facts(),
        false,
        unit,
        destination,
        false,
    )?;
    route.first_ready().then_some(route)
}

fn movable<'a>(rules: &Ruleset, game: &'a Game, owner: PlayerId, id: UnitId) -> Option<&'a Unit> {
    controlled(game, owner, id)
        .filter(|unit| !unit.embarked && !query::remaining_movement(rules, game, id).is_empty())
}

fn garrison(
    rules: &Ruleset,
    game: &mut Game,
    site: DefenseSite,
    members: impl Iterator<Item = UnitId> + Clone,
    execute: &mut impl FnMut(&mut Game, Command) -> bool,
) {
    let DefenseSite { owner, center, .. } = site;
    if let Some(id) = members
        .clone()
        .find(|&id| controlled(game, owner, id).is_some_and(|unit| unit.plot == center))
    {
        if let Some(unit) = movable(rules, game, owner, id)
            && rules
                .units
                .get_kind(&unit.kind)
                .is_some_and(|def| def.can_fortify && def.ranged == 0)
        {
            execute(game, Command::FortifyUnit { unit: id });
            game.units.get_mut(id).unwrap().movement = MovementPoints::ZERO;
        }
        return;
    }
    let best = members
        .filter_map(|id| {
            let unit = movable(rules, game, owner, id)?;
            let path = route(rules, game, id, center)?;
            if path.first_turn_end() != Some(center) {
                return None;
            }
            let def = rules.units.get_kind(&unit.kind)?;
            Some((
                def.ranged == 0,
                game.board.distance(unit.plot, center)?,
                id,
                def.can_fortify,
            ))
        })
        .min();
    if let Some((melee, _, id, can_fortify)) = best {
        execute(
            game,
            Command::MoveTo {
                unit: id,
                destination: center,
            },
        );
        if melee
            && can_fortify
            && let Some(unit) = game.units.get_mut(id).filter(|unit| unit.plot == center)
        {
            unit.movement = MovementPoints::ZERO;
        }
    }
}

fn attack_nearby(
    rules: &Ruleset,
    game: &mut Game,
    team: &[UnitId],
    execute: &mut impl FnMut(&mut Game, Command) -> bool,
) {
    for &attacker in team {
        let commands = nearby_attacks(rules, game, attacker);
        for (_, command) in commands {
            if execute(game, command) {
                break;
            }
        }
    }
}

fn nearby_attacks(rules: &Ruleset, game: &Game, attacker: UnitId) -> Vec<(i32, Command)> {
    let owner = game.active_player;
    let Some(unit) =
        movable(rules, game, owner, attacker).filter(|unit| unit.attacks_remaining > 0)
    else {
        return Vec::new();
    };
    let movement = query::remaining_movement(rules, game, attacker);
    let radius = MIN_ATTACK_RADIUS.max(movement.scaled_whole(1) as u32);
    let Ok(view) = PlayerView::new(rules, game) else {
        return Vec::new();
    };
    let facts = view.npc_policy_facts();
    let mut commands = Vec::new();
    for family in view.npc_attack_options(attacker) {
        if matches!(family.availability, Availability::Unconfirmed { .. }) {
            continue;
        }
        let ActionFamily::Attack(attack) = family.choices else {
            continue;
        };
        let mode = attack.mode;
        for target in attack.targets {
            if !view.npc_attack_owner_disclosed(Some((attacker, mode)), target)
                || facts.attacks_city(attacker, mode, target)
            {
                continue;
            }
            let (plot, hp) = match target {
                AttackTarget::Plot(plot) => (
                    Some(plot),
                    facts
                        .plot_defender(attacker, mode, plot)
                        .and_then(|target| target.hp),
                ),
                AttackTarget::Unit(id) => (
                    game.units.get(id).map(|unit| unit.plot),
                    facts.attack_target_hp(target),
                ),
                AttackTarget::District(id) => (
                    game.districts.get(id).map(|district| district.plot),
                    facts.attack_target_hp(target),
                ),
                AttackTarget::City(_) => continue,
            };
            if plot
                .and_then(|plot| game.board.distance(unit.plot, plot))
                .is_some_and(|distance| distance <= radius)
            {
                commands.push((
                    hp.unwrap_or(200),
                    Command::Attack {
                        attacker,
                        mode,
                        target,
                    },
                ));
            }
        }
    }
    commands.sort_by_key(|(hp, _)| *hp);
    commands
}

fn move_toward_center(
    rules: &Ruleset,
    game: &mut Game,
    site: DefenseSite,
    team: &[UnitId],
    execute: &mut impl FnMut(&mut Game, Command) -> bool,
) {
    let DefenseSite { owner, center, .. } = site;
    // The Move node clears any previous movement order before issuing its own.
    let mut movers = Vec::with_capacity(team.len());
    for &id in team {
        if let Some(unit) = game.units.get_mut(id)
            && unit.owner == owner
        {
            if unit.standing_order.automates_movement() {
                unit.resume_attention();
            }
            if let Some(distance) = game.board.distance(unit.plot, center) {
                movers.push((distance, id));
            }
        }
    }
    movers.sort_by_key(|&(distance, _)| distance);
    for (_, id) in movers {
        let Some(unit) = movable(rules, game, owner, id) else {
            continue;
        };
        if let Some(destination) = operation_move_destination(rules, game, id, unit, center)
            .filter(|&destination| destination != unit.plot)
        {
            execute(
                game,
                Command::MoveTo {
                    unit: id,
                    destination,
                },
            );
        }
    }
}

fn operation_move_destination(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    center: PlotId,
) -> Option<PlotId> {
    if unit.plot == center {
        return Some(center);
    }
    let facts = PlayerView::new(rules, game).ok()?.movement_facts();
    let formation = rules.units.get_kind(&unit.kind)?.formation_class();
    let capabilities = query::movement_capabilities(rules, game, id)?;
    let placement_valid = |plot| {
        game.board.get(plot).is_some_and(|tile| {
            let naval_access = capabilities.domain == Domain::Sea
                && !query::is_water(tile)
                && crate::canals::naval_access(rules, game, plot);
            crate::geography::passable(game, plot)
                && query::terrain_entry_allowed_with_naval_access(
                    rules,
                    &capabilities,
                    tile,
                    naval_access,
                )
        })
    };
    let friendly_compatible = |plot| {
        plot == unit.plot
            || !facts.units_at_with_publication(rules, plot, false, |other| {
                other.hp > 0
                    && other.id != id
                    && other.owner == unit.owner
                    && rules
                        .units
                        .get_kind(other.kind)
                        .is_some_and(|def| def.formation_class() == formation)
            })
    };
    let enemy_visible = facts.units_at_with_publication(rules, center, false, |other| {
        other.hp > 0 && facts.at_war(other.owner)
    });
    // Range zero keeps the requested destination for ordinary Move To.
    if placement_valid(center) && !enemy_visible && friendly_compatible(center) {
        return Some(center);
    }
    let board = &game.board;
    let region = |plot| {
        game.systems
            .geography
            .map_regions
            .as_ref()?
            .plot_regions
            .get(&plot)
            .copied()
    };
    let mut scan_center = center;
    if let Some(reachable) = stock_operation_reachable_plots(rules, facts, id)
        .into_iter()
        .find(|&plot| {
            board.distance(center, plot) == Some(1)
                && friendly_compatible(plot)
                && (plot != unit.plot || placement_valid(plot))
        })
    {
        if region(center)
            .zip(region(reachable))
            .is_none_or(|(a, b)| a == b)
        {
            return Some(reachable);
        }
        scan_center = reachable;
    }

    // The fallback ranks legal placements by region and distance. Move To
    // resolves the path to the chosen plot separately.
    let scan_region = region(scan_center);
    let mut best = None;
    visit_plot_rings(board.hex(scan_center)?, 1, |hex| {
        let Some(plot) = board.geometry().id_at(hex) else {
            return;
        };
        if !friendly_compatible(plot) || !placement_valid(plot) {
            return;
        }
        let Some(distance) = board.distance(unit.plot, plot) else {
            return;
        };
        let key = (
            scan_region.is_some_and(|id| region(plot) != Some(id)),
            distance,
        );
        if best.is_none_or(|(previous, _)| key < previous) {
            best = Some((key, plot));
        }
    });
    Some(best.map_or(center, |(_, plot)| plot))
}

#[cfg(test)]
mod tests;
