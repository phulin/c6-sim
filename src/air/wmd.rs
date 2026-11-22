use super::*;
use crate::diplomacy::{
    WearinessSource, enact_nuclear_wars, nuclear_war_protected, record_weariness_at,
};
use crate::hex::Board;
use crate::rules::{BuildingDef, DistrictDef, ImprovementDef, ProjectDef, Requirements};
use crate::unit_economy::{self, ResourcePayment};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Device {
    Nuclear,
    Thermonuclear,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Launcher {
    Bomber(UnitId),
    NuclearSubmarine(UnitId),
    MissileSilo(PlotId),
}
pub(crate) fn device_project_payment(game: &Game, key: &str) -> Option<ResourcePayment> {
    let standard = match key {
        "build_nuclear_device" => 10,
        "build_thermonuclear_device" => 20,
        _ => return None,
    };
    Some(ResourcePayment {
        resource: "uranium".into(),
        amount: unit_economy::scale_resource_cost(
            standard,
            crate::environment::speed_percent(game),
        ),
    })
}

fn validate_project_requirements(game: &Game, actor: PlayerId, key: &str) -> Result<(), String> {
    let a = game.systems.air.arsenals.get(&actor);
    let valid = match key {
        "manhattan_project" => a.is_none_or(|a| !a.manhattan),
        "operation_ivy" => a.is_some_and(|a| a.manhattan && !a.ivy),
        "build_nuclear_device" => a.is_some_and(|a| a.manhattan && a.nuclear < u32::MAX),
        "build_thermonuclear_device" => a.is_some_and(|a| a.ivy && a.thermonuclear < u32::MAX),
        _ => true,
    };
    if !valid {
        return Err("nuclear project prerequisites unmet or already completed".into());
    }
    Ok(())
}

fn validate_project_payment(
    game: &Game,
    actor: PlayerId,
    payment: Option<&ResourcePayment>,
) -> Result<(), String> {
    if let Some(payment) = payment
        && !game
            .players
            .get(actor)
            .is_some_and(|player| unit_economy::can_pay(&player.resources, Some(payment)))
    {
        return Err("insufficient strategic stock".into());
    }
    Ok(())
}

pub fn validate_project(game: &Game, actor: PlayerId, key: &str) -> Result<(), String> {
    validate_project_requirements(game, actor, key)?;
    validate_project_payment(game, actor, device_project_payment(game, key).as_ref())
}

pub(crate) fn unpaid_device_payment(
    game: &Game,
    city: &City,
    key: &str,
) -> Option<ResourcePayment> {
    device_project_payment(game, key).filter(|payment| {
        !city
            .production_bank
            .investment(&Production::Project(key.into()))
            .is_some_and(|entry| entry.upfront_resources.contains_key(&payment.resource))
    })
}

pub(crate) fn validate_city_project(game: &Game, city: &City, key: &str) -> Result<(), String> {
    validate_project_requirements(game, city.owner, key)?;
    validate_project_payment(
        game,
        city.owner,
        unpaid_device_payment(game, city, key).as_ref(),
    )
}

pub fn on_project_completed(game: &mut Game, actor: PlayerId, key: &str) {
    if let Some(payment) = device_project_payment(game, key) {
        let Some(player) = game.players.get_mut(actor) else {
            return;
        };
        if unit_economy::pay_resource(&mut player.resources, Some(&payment)).is_err() {
            return;
        }
        crate::environment::record_carbon_payment(
            game,
            actor,
            Some(&payment),
            crate::environment::CarbonUsage::Project,
        );
    }
    apply_project_completion(game, actor, key);
}

pub(crate) fn apply_project_completion(game: &mut Game, actor: PlayerId, key: &str) {
    if !matches!(
        key,
        "manhattan_project"
            | "operation_ivy"
            | "build_nuclear_device"
            | "build_thermonuclear_device"
    ) {
        return;
    }
    let a = game.systems.air.arsenals.entry(actor).or_default();
    match key {
        "manhattan_project" => a.manhattan = true,
        "operation_ivy" => a.ivy = true,
        "build_nuclear_device" => a.nuclear = a.nuclear.saturating_add(1),
        "build_thermonuclear_device" => a.thermonuclear = a.thermonuclear.saturating_add(1),
        _ => {}
    }
}
fn origin(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    l: Launcher,
) -> Result<(PlotId, u32), String> {
    match l {
        Launcher::Bomber(id) => {
            let u = ready(rules, game, actor, id)?;
            if rules.units[u.kind.as_str()].class != UnitClass::AirBomber
                || u.attacks_remaining == 0
            {
                return Err("nuclear delivery requires ready bomber".into());
            }
            Ok((u.plot, rules.units[u.kind.as_str()].range))
        }
        Launcher::NuclearSubmarine(id) => {
            let u = game
                .units
                .get(id)
                .filter(|u| {
                    u.owner == actor
                        && u.hp > 0
                        && !u.movement.is_empty()
                        && u.attacks_remaining > 0
                        && u.kind == "nuclear_submarine"
                })
                .ok_or("nuclear submarine is not ready")?;
            Ok((u.plot, 12))
        }
        Launcher::MissileSilo(plot) => {
            if !game.board.get(plot).is_some_and(|p| {
                p.owner == Some(actor)
                    && p.improvement
                        .as_ref()
                        .is_some_and(|i| i.kind == "missile_silo" && !i.pillaged)
            }) {
                return Err("launcher requires owned operational missile silo".into());
            }
            Ok((plot, 12))
        }
    }
}
pub(crate) struct LaunchPlan {
    actor: PlayerId,
    launcher: Launcher,
    device: Device,
    plot: PlotId,
    tiles: BTreeSet<PlotId>,
    blast_units: Vec<(UnitId, PlayerId, PlotId)>,
    victims: BTreeSet<PlayerId>,
    opponent: Option<PlayerId>,
}

pub(crate) fn prepare_launch(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    launcher: Launcher,
    device: Device,
    plot: PlotId,
) -> Result<LaunchPlan, String> {
    let player = game
        .players
        .get(actor)
        .filter(|p| p.alive)
        .ok_or("unknown or eliminated player")?;
    let a = game
        .systems
        .air
        .arsenals
        .get(&actor)
        .ok_or("no nuclear arsenal")?;
    if match device {
        Device::Nuclear => a.nuclear == 0,
        Device::Thermonuclear => a.thermonuclear == 0,
    } {
        return Err("nuclear device stock exhausted".into());
    }
    let (from, range) = origin(rules, game, actor, launcher)?;
    if !player.visible.contains(&plot)
        || !game
            .board
            .distance(from, plot)
            .is_some_and(|d| d > 0 && d <= range)
    {
        return Err("nuclear target must be visible and in range".into());
    }
    let tiles = affected(&game.board, plot, device);
    // War declarations can recall traders, so retain each unit's launch-time position.
    let blast_units: Vec<_> = game
        .units
        .iter()
        .filter(|(_, unit)| unit.hp > 0 && tiles.contains(&unit.plot))
        .map(|(id, unit)| (id, unit.owner, unit.plot))
        .collect();
    let victims: BTreeSet<_> = blast_units
        .iter()
        .map(|&(_, owner, _)| owner)
        .chain(
            tiles
                .iter()
                .filter_map(|&p| game.board.get(p).unwrap().owner),
        )
        .collect();
    if victims
        .iter()
        .any(|&p| p != actor && nuclear_war_protected(game, actor, p))
    {
        return Err("nuclear blast would violate protected diplomatic relationship".into());
    }
    // Attribute the launch to one war, preferring the target's owner.
    let opponent = game
        .board
        .get(plot)
        .and_then(|p| p.owner)
        .filter(|&owner| foreign_major(game, actor, owner))
        .or_else(|| {
            victims
                .iter()
                .copied()
                .find(|&owner| foreign_major(game, actor, owner))
        });
    Ok(LaunchPlan {
        actor,
        launcher,
        device,
        plot,
        tiles,
        blast_units,
        victims,
        opponent,
    })
}

fn affected(board: &Board, plot: PlotId, device: Device) -> BTreeSet<PlotId> {
    let geometry = board.geometry();
    let mut neighbors = [PlotId(0); 6];
    let adjacent = geometry.neighbors_into(plot, &mut neighbors);
    let mut tiles = BTreeSet::from([plot]);
    tiles.extend(adjacent);
    if device == Device::Thermonuclear {
        let mut outer_neighbors = [PlotId(0); 6];
        for &neighbor in adjacent {
            tiles.extend(geometry.neighbors_into(neighbor, &mut outer_neighbors));
        }
    }
    tiles.retain(|&p| board.get(p).is_some());
    tiles
}

fn foreign_major(game: &Game, actor: PlayerId, owner: PlayerId) -> bool {
    owner != actor
        && game
            .players
            .get(owner)
            .is_some_and(|p| p.kind == PlayerKind::Major)
}

fn silo_strength(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    game.units
        .iter()
        .filter(|(_, u)| {
            u.owner == actor
                && u.hp > 0
                && rules
                    .units
                    .get(u.kind.as_str())
                    .is_some_and(|d| d.ranged > 0)
        })
        .filter_map(|(id, _)| {
            crate::query::unescorted_unit_stats(rules, game, id).map(|s| s.ranged)
        })
        .max()
        .unwrap_or(0)
}

pub(crate) fn apply_launch(rules: &Ruleset, game: &mut Game, plan: LaunchPlan) -> Vec<String> {
    resolve_launch(rules, game, plan);
    complete_operation(rules, game, Vec::new())
}

fn resolve_launch(rules: &Ruleset, game: &mut Game, plan: LaunchPlan) {
    let LaunchPlan {
        actor,
        launcher,
        device,
        plot,
        tiles,
        blast_units,
        victims,
        opponent,
    } = plan;
    let a = game.systems.air.arsenals.get_mut(&actor).unwrap();
    match device {
        Device::Nuclear => a.nuclear -= 1,
        Device::Thermonuclear => a.thermonuclear -= 1,
    }
    enact_nuclear_wars(
        rules,
        game,
        actor,
        &victims,
        if device == Device::Nuclear { 250 } else { 500 },
    );
    let intercepted = match launcher {
        Launcher::Bomber(id) => {
            research_boosts::record(
                game,
                actor,
                ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
            );
            intercept(rules, game, actor, id, plot, None, &mut Vec::new());
            let intercepted = !game.units.get(id).is_some_and(|u| u.hp >= 50);
            if let Some(u) = game.units.get_mut(id) {
                super::retain_legacy_recovery_after_activity(u);
                u.mark_attack();
                u.movement = crate::MovementPoints::ZERO;
                u.attacks_remaining -= 1;
            }
            intercepted
        }
        Launcher::NuclearSubmarine(id) => {
            let u = game.units.get_mut(id).unwrap();
            u.mark_attack();
            u.movement = crate::MovementPoints::ZERO;
            u.attacks_remaining -= 1;
            combat::missile_defense(rules, game, actor, plot, launcher).is_some_and(|defense| {
                defense
                    > crate::query::unescorted_unit_stats(rules, game, id)
                        .unwrap()
                        .ranged
            })
        }
        Launcher::MissileSilo(_) => combat::missile_defense(rules, game, actor, plot, launcher)
            .is_some_and(|defense| defense > silo_strength(rules, game, actor)),
    };
    if let Some(opponent) = opponent {
        record_weariness_at(
            rules,
            game,
            actor,
            opponent,
            plot,
            WearinessSource::NuclearLaunch,
        );
    }
    if intercepted {
        return;
    }
    let duration = if device == Device::Nuclear { 10 } else { 20 };
    for (id, owner, casualty_plot) in blast_units {
        if !game.units.get(id).is_some_and(|unit| unit.hp > 0) {
            continue;
        }
        if foreign_major(game, actor, owner) {
            record_weariness_at(
                rules,
                game,
                owner,
                actor,
                casualty_plot,
                WearinessSource::NuclearCasualty,
            );
        }
        remove_unit(rules, game, id)
    }
    let cities_hit: Vec<_> = game
        .cities
        .iter()
        .filter(|(_, c)| tiles.contains(&c.plot))
        .map(|(id, _)| id)
        .collect();
    for &id in &cities_hit {
        let c = game.cities.get_mut(id).unwrap();
        c.population = (c.population / 2).max(1);
        crate::religion::recompute_followers(c);
        c.hp = 1;
        // Site injury/history is recorded below for every actual impact.
        crate::city_economy::assign_citizens(rules, game, id);
    }
    let impacted: Vec<_> = game
        .cities
        .iter()
        .flat_map(|(city, _)| crate::fortifications::sites(game, city))
        .filter_map(|id| crate::fortifications::site(rules, game, id))
        .filter(|s| tiles.contains(&s.plot))
        .collect();
    for s in impacted {
        crate::fortifications::set_inner(game, s.id, 1);
        crate::fortifications::outer_mut(game, s.id).unwrap().damage = s.damage.max(s.capacity);
        crate::fortifications::record_attack(game, s.id);
    }
    for p in tiles {
        let tile = game.board.get_mut(p).unwrap();
        tile.route_pillaged = tile.road.exists();
        if let Some(i) = &mut tile.improvement {
            i.pillaged = true
        }
        if let Some(id) = tile.district
            && let Some(d) = game.districts.get_mut(id)
            && crate::production::district_completed(d)
            && d.kind != "city_center"
        {
            d.pillaged = true;
            let keys: Vec<_> = d.buildings.installed().cloned().collect();
            for key in keys {
                d.buildings.set_pillaged(&key, true);
            }
        }
        game.systems
            .air
            .fallout
            .insert(p, game.turn.saturating_add(duration));
    }
    game.systems.air.detonations = game.systems.air.detonations.saturating_add(1);
    research_boosts::record(
        game,
        actor,
        ResearchEvent::Occurred(Historical::NuclearDeviceDetonated),
    );
    game.world.co2 =
        game.world
            .co2
            .saturating_add(if device == Device::Nuclear { 100 } else { 200 });
    crate::congress::nuclear_used(game, actor, &cities_hit, &victims);
}
pub(super) fn legal_candidates(game: &Game, actor: PlayerId, out: &mut Vec<Command>) {
    let Some(p) = game.players.get(actor) else {
        return;
    };
    let Some(a) = game.systems.air.arsenals.get(&actor) else {
        return;
    };
    if a.nuclear == 0 && a.thermonuclear == 0 {
        return;
    }
    let mut launchers = vec![];
    for &id in &p.units {
        if let Some(u) = game.units.get(id) {
            if game.systems.air.aircraft.contains_key(&id) {
                launchers.push(Launcher::Bomber(id))
            }
            if u.kind == "nuclear_submarine" {
                launchers.push(Launcher::NuclearSubmarine(id))
            }
        }
    }
    for plot in game.board.ids() {
        if game.board.get(plot).is_some_and(|p| {
            p.owner == Some(actor)
                && p.improvement
                    .as_ref()
                    .is_some_and(|i| i.kind == "missile_silo")
        }) {
            launchers.push(Launcher::MissileSilo(plot))
        }
    }
    for launcher in launchers {
        for &plot in &p.visible {
            for device in [Device::Nuclear, Device::Thermonuclear] {
                out.push(Command::Launch {
                    launcher,
                    device,
                    plot,
                })
            }
        }
    }
}
pub(super) fn install_rules(rules: &mut Ruleset) {
    for (key, tech, cost) in [
        ("manhattan_project", "nuclear_fission", 100000),
        ("operation_ivy", "nuclear_fusion", 100000),
        ("build_nuclear_device", "nuclear_fission", 80000),
        ("build_thermonuclear_device", "nuclear_fusion", 100000),
    ] {
        rules.projects.entry(key.into()).or_insert(ProjectDef {
            recovery: None,
            name: key.replace('_', " "),
            cost,
            requirements: Requirements {
                technology: Some(tech.into()),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    rules
        .districts
        .entry("aerodrome".into())
        .or_insert(DistrictDef {
            name: "Aerodrome".into(),
            cost: 54000,
            specialty: true,
            population_required: 1,
            requirements: Requirements {
                technology: Some("flight".into()),
                ..Default::default()
            },
            ..Default::default()
        });
    for (key, cost, pre) in [("hangar", 12000, None), ("airport", 44000, Some("hangar"))] {
        rules.buildings.entry(key.into()).or_insert(BuildingDef {
            name: key.into(),
            district: "aerodrome".into(),
            cost,
            gold_cost: cost * 4,
            prerequisite_building: pre.map(str::to_owned),
            requirements: Requirements {
                technology: Some(
                    if key == "hangar" {
                        "flight"
                    } else {
                        "advanced_flight"
                    }
                    .into(),
                ),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    for (key, tech) in [("airstrip", "flight"), ("missile_silo", "rocketry")] {
        rules
            .improvements
            .entry(key.into())
            .or_insert(ImprovementDef {
                tourism: 0,
                adjacency_effects: Vec::new(),
                forbidden_features: Vec::new(),
                work_target: Default::default(),
                disallow_adjacent_same_kind: false,
                can_pillage: true,
                can_remove: true,
                workable: true,
                name: key.replace('_', " "),
                valid_terrains: vec![
                    Terrain::Grassland,
                    Terrain::Plains,
                    Terrain::Desert,
                    Terrain::Tundra,
                    Terrain::Snow,
                ],
                requirements: Requirements {
                    technology: Some(tech.into()),
                    ..Default::default()
                },
                ..Default::default()
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blast_footprints_match_board_distance_at_edges_and_on_tiny_wrapped_maps() {
        for width in 1..=8 {
            for height in 1..=8 {
                for wrap_x in [false, true] {
                    let board = Board::new(width, height, wrap_x, Plot::default());
                    for plot in board.ids() {
                        for (device, radius) in [(Device::Nuclear, 1), (Device::Thermonuclear, 2)] {
                            let expected: BTreeSet<_> = board
                                .ids()
                                .filter(|&p| board.distance(plot, p).unwrap() <= radius)
                                .collect();
                            assert_eq!(
                                affected(&board, plot, device),
                                expected,
                                "{width}x{height}, wrapped: {wrap_x}, {plot:?}, {device:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}
