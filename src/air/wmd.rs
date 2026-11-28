use super::*;
use crate::diplomacy::{
    BattleParticipant, WearinessSource, enact_nuclear_wars, nuclear_war_protected,
    record_stock_battle, record_weariness_at,
};
use crate::hex::{Board, Hex};
use crate::model::DistrictKind;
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
fn device_base_payment(key: &str) -> Option<ResourcePayment> {
    let amount = match key {
        "build_nuclear_device" => 10,
        "build_thermonuclear_device" => 20,
        _ => return None,
    };
    Some(ResourcePayment {
        resource: "uranium".into(),
        amount,
    })
}

fn device_project_payment(game: &Game, key: &str) -> Option<ResourcePayment> {
    let mut payment = device_base_payment(key)?;
    payment.amount =
        unit_economy::scale_resource_cost(payment.amount, crate::environment::speed_percent(game));
    Some(payment)
}

pub(crate) fn validate_project_requirements(
    game: &Game,
    actor: PlayerId,
    key: &str,
) -> Result<(), String> {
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
            .is_some_and(|player| unit_economy::can_pay_available(player, Some(payment)))
    {
        return Err("insufficient strategic stock".into());
    }
    Ok(())
}

pub fn validate_project(game: &Game, actor: PlayerId, key: &str) -> Result<(), String> {
    validate_project_requirements(game, actor, key)?;
    validate_project_payment(game, actor, device_project_payment(game, key).as_ref())
}

pub fn on_project_completed(game: &mut Game, actor: PlayerId, key: &str) {
    if let Some(payment) = device_project_payment(game, key) {
        let Some(player) = game.players.get_mut(actor) else {
            return;
        };
        if unit_economy::pay_resource(player, Some(&payment)).is_err() {
            return;
        }
        crate::resources::note_resource_owner_change(game, actor);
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

fn stock_wmd_minimum_hp(unit: &Unit) -> i32 {
    if unit.promotions.contains("superfortress") {
        1
    } else {
        50
    }
}

pub(super) fn unit_can_deploy_wmd(rules: &Ruleset, unit: &Unit) -> bool {
    let minimum = if rules.id == crate::content::STOCK_RULESET_ID {
        stock_wmd_minimum_hp(unit)
    } else {
        1
    };
    unit.hp >= minimum
}

pub(super) fn bomber_origin(rules: &Ruleset, unit: &Unit) -> Option<(PlotId, u32)> {
    let definition = rules.units.get_kind(&unit.kind)?;
    (definition.class == UnitClass::AirBomber
        && unit.attacks_remaining > 0
        && unit_can_deploy_wmd(rules, unit))
    .then_some((unit.plot, definition.range))
}

fn origin(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    l: Launcher,
) -> Result<(PlotId, u32), String> {
    match l {
        Launcher::Bomber(id) => {
            let unit = ready_for_air_attack(rules, game, actor, id)?;
            bomber_origin(rules, unit)
                .ok_or_else(|| "nuclear delivery requires ready bomber".into())
        }
        Launcher::NuclearSubmarine(id) => {
            let u = game
                .units
                .get(id)
                .filter(|u| {
                    u.owner == actor
                        && unit_can_deploy_wmd(rules, u)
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
    tiles: Vec<PlotId>,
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
    if !(player.discovered.contains(&plot) || player.visible.contains(&plot))
        || !in_launch_range(game.board.distance(from, plot), device, range)
    {
        return Err(
            "nuclear target must be revealed and beyond the blast radius within launch range"
                .into(),
        );
    }
    let tiles = affected(&game.board, plot, device);
    let radius = blast_radius(device);
    let in_admission_ring = |tile| tile == plot || game.board.distance(plot, tile) == Some(radius);
    let mut victims = BTreeSet::new();
    let mut protected = BTreeSet::new();
    for &tile in &tiles {
        if let Some(owner) = game.board.get(tile).unwrap().owner {
            victims.insert(owner);
            if in_admission_ring(tile) {
                protected.insert(owner);
            }
        }
    }
    for (_, unit) in game
        .units
        .iter()
        .filter(|(_, u)| u.hp > 0 && tiles.contains(&u.plot))
    {
        if blast_layer(rules, unit) == 0 {
            if in_admission_ring(unit.plot) {
                protected.insert(unit.owner);
            }
            if rules
                .units
                .get_kind(&unit.kind)
                .is_some_and(|def| def.melee > 0 || def.ranged > 0 || def.bombard > 0)
            {
                victims.insert(unit.owner);
            }
        }
    }
    if protected
        .into_iter()
        .any(|p| p != actor && nuclear_war_protected(game, actor, p))
    {
        return Err("nuclear blast would violate protected diplomatic relationship".into());
    }
    // Authored rules prefer the target's owner and can charge a splash war.
    let opponent = game
        .board
        .get(plot)
        .and_then(|p| p.owner)
        .filter(|&owner| {
            foreign_major(game, actor, owner) && !nuclear_war_protected(game, actor, owner)
        })
        .or_else(|| {
            victims.iter().copied().find(|&owner| {
                foreign_major(game, actor, owner) && !nuclear_war_protected(game, actor, owner)
            })
        });
    Ok(LaunchPlan {
        actor,
        launcher,
        device,
        plot,
        tiles,
        victims,
        opponent,
    })
}

fn blast_radius(device: Device) -> u32 {
    match device {
        Device::Nuclear => 1,
        Device::Thermonuclear => 2,
    }
}

pub(super) fn in_launch_range(distance: Option<u32>, device: Device, range: u32) -> bool {
    distance.is_some_and(|distance| distance > blast_radius(device) && distance <= range)
}

fn affected(board: &Board, plot: PlotId, device: Device) -> Vec<PlotId> {
    let geometry = board.geometry();
    let Some(center) = geometry.hex(plot) else {
        return Vec::new();
    };
    let radius = blast_radius(device);
    let mut tiles = vec![plot];
    // The detonation visits the ring corners and the tiles between them in game order.
    let corners = [5, 3, 1, 2, 0, 4];
    let steps = [3, 1, 5, 0, 4, 2];
    for ring in 1..=radius as i32 {
        for (corner, step) in corners.into_iter().zip(steps) {
            let direction = Hex::DIRECTIONS[corner];
            let mut hex = Hex {
                q: center.q + ring * direction.q,
                r: center.r + ring * direction.r,
            };
            for _ in 0..ring {
                if let Some(tile) = geometry.id_at(hex)
                    && board.get(tile).is_some()
                    && geometry
                        .distance(plot, tile)
                        .is_some_and(|distance| distance <= radius)
                {
                    tiles.push(tile);
                }
                hex = hex.neighbor(step);
            }
        }
    }
    tiles
}

fn blast_layer(rules: &Ruleset, unit: &Unit) -> usize {
    if crate::trade::is_trader(&unit.kind) {
        1
    } else if unit.kind == "spy" {
        2
    } else if rules
        .units
        .get_kind(&unit.kind)
        .is_some_and(|def| def.class == UnitClass::Religious)
    {
        3
    } else {
        0
    }
}

fn blast_units_at(rules: &Ruleset, game: &Game, plot: PlotId) -> Vec<UnitId> {
    let mut layers = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for id in game.units.ids_at_plot_in_entry_order(plot) {
        let unit = game.units.get(id).unwrap();
        let layer = blast_layer(rules, unit);
        if unit.hp > 0 && layer != 2 {
            layers[layer].push(id);
        }
    }
    layers[2].extend(game.units.iter().filter_map(|(id, unit)| {
        (unit.hp > 0 && crate::espionage::deployed_plot(game, id) == Some(plot)).then_some(id)
    }));
    layers.into_iter().flatten().collect()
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
                && rules.units.get_kind(&u.kind).is_some_and(|d| d.ranged > 0)
        })
        .filter_map(|(id, _)| {
            crate::query::unescorted_unit_stats(rules, game, id).map(|s| s.ranged)
        })
        .max()
        .unwrap_or(0)
}

fn stock_missile_intercepted(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plot: PlotId,
    launcher: Launcher,
) -> bool {
    use crate::tactics::{AttackMethod, CombatContext};
    let Some(defender) = combat::stock_missile_defender(rules, game, actor, plot, launcher) else {
        return false;
    };
    let (submarine, launcher_base, launcher_strength, damage_margin) = match launcher {
        Launcher::NuclearSubmarine(id) => {
            let unit = game.units.get(id).unwrap();
            let base = required_unit_definition(rules, &unit.kind).melee;
            let strength = crate::query::unescorted_unit_stats(rules, game, id)
                .unwrap()
                .melee
                + crate::query::unit_injury_penalty(rules, game, id, unit)
                + crate::tactics::combat_modifier(
                    rules,
                    game,
                    id,
                    &CombatContext {
                        opponent: Some(crate::engine::AttackTarget::Unit(defender)),
                        attacking: true,
                        method: AttackMethod::Ranged,
                        from: unit.plot,
                        to: plot,
                    },
                );
            (
                Some(id),
                base,
                combat::with_injury(rules, game, id, strength.into(), 0),
                unit.hp - stock_wmd_minimum_hp(unit),
            )
        }
        Launcher::MissileSilo(from) => {
            let strongest = game
                .systems
                .tactics
                .strongest_ranged
                .get(&actor)
                .copied()
                .unwrap_or_default()
                .max(3);
            let city_modifier = game
                .players
                .get(actor)
                .unwrap()
                .cities
                .iter()
                .copied()
                .find(|&city| {
                    game.cities
                        .get(city)
                        .is_some_and(|city| city.territory.contains(&from))
                })
                .map_or(0, |city| {
                    crate::modifier::city_policy_ranged_strike_strength(rules, game, city)
                });
            (None, strongest, (strongest + city_modifier).into(), 50)
        }
        Launcher::Bomber(_) => unreachable!("aircraft use a separate delivery result"),
    };
    let anti_air = combat::stock_missile_defense_strength(rules, game, defender, submarine, plot);
    let incoming = combat::roll_unit_damage(
        &mut game.rng.gameplay,
        anti_air,
        launcher_strength,
        launcher_base,
    )
    .against_unit();
    incoming > damage_margin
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
        victims,
        opponent,
    } = plan;
    let a = game.systems.air.arsenals.get_mut(&actor).unwrap();
    match device {
        Device::Nuclear => a.nuclear -= 1,
        Device::Thermonuclear => a.thermonuclear -= 1,
    }
    // War declarations can recall traders. Retain their original blast positions.
    let blast_units: BTreeMap<_, _> = tiles
        .iter()
        .copied()
        .map(|plot| (plot, blast_units_at(rules, game, plot)))
        .collect();
    let war_victims = victims
        .iter()
        .copied()
        .filter(|&owner| !nuclear_war_protected(game, actor, owner))
        .collect::<BTreeSet<_>>();
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let grievance = if device == Device::Nuclear { 250 } else { 500 };
    if !stock {
        enact_nuclear_wars(rules, game, actor, &war_victims, grievance);
    }
    let intercepted = match launcher {
        Launcher::Bomber(id) => {
            research_boosts::record(
                game,
                actor,
                ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
            );
            intercept(rules, game, actor, id, plot, None, &mut Vec::new());
            let intercepted = !game
                .units
                .get(id)
                .is_some_and(|u| u.hp >= if stock { stock_wmd_minimum_hp(u) } else { 50 });
            if let Some(u) = game.units.get_mut(id) {
                super::retain_legacy_recovery_after_activity(u);
                u.mark_attack();
                u.movement = crate::MovementPoints::ZERO;
                u.attacks_remaining -= 1;
            }
            intercepted
        }
        Launcher::NuclearSubmarine(id) => {
            let moves_after = stock && crate::tactics::moves_after_attacking(game, id);
            let u = game.units.get_mut(id).unwrap();
            u.mark_attack();
            u.attacks_remaining -= 1;
            if !stock || (!moves_after && u.attacks_remaining == 0) {
                u.movement = crate::MovementPoints::ZERO;
            }
            if stock {
                stock_missile_intercepted(rules, game, actor, plot, launcher)
            } else {
                combat::missile_defense(rules, game, actor, plot, launcher).is_some_and(|defense| {
                    defense
                        > crate::query::unescorted_unit_stats(rules, game, id)
                            .unwrap()
                            .ranged
                })
            }
        }
        Launcher::MissileSilo(_) if stock => {
            stock_missile_intercepted(rules, game, actor, plot, launcher)
        }
        Launcher::MissileSilo(_) => combat::missile_defense(rules, game, actor, plot, launcher)
            .is_some_and(|defense| defense > silo_strength(rules, game, actor)),
    };
    let record_result = |game: &mut Game| {
        if !stock {
            return;
        }
        if let Some(owner) = game.board.get(plot).and_then(|tile| tile.owner) {
            let attacker = match launcher {
                Launcher::Bomber(unit) | Launcher::NuclearSubmarine(unit) => {
                    BattleParticipant::Unit {
                        owner: actor,
                        killed: !game.units.contains(unit),
                    }
                }
                Launcher::MissileSilo(_) => BattleParticipant::District(actor),
            };
            record_stock_battle(
                rules,
                game,
                plot,
                attacker,
                BattleParticipant::Location(owner),
                true,
            );
        }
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
        record_result(game);
        return;
    }
    if stock {
        enact_nuclear_wars(rules, game, actor, &war_victims, grievance);
    }
    let duration = if device == Device::Nuclear { 10 } else { 20 };
    let until = game.turn.saturating_add(duration);
    let workers = blast_workers(rules, game, &tiles);
    let mut lost_population = BTreeMap::<CityId, u32>::new();
    let mut reassign = BTreeSet::new();
    let mut cities_hit = Vec::new();
    let mut units_hit = Vec::new();

    for tile in tiles {
        if let Some(&(city, count)) = workers.get(&tile)
            && !fallout_at(game, tile)
        {
            let total = lost_population.entry(city).or_default();
            *total = total.saturating_add(count);
        }
        if let Some(district) = game
            .board
            .get(tile)
            .unwrap()
            .district
            .and_then(|id| game.districts.get(id))
        {
            reassign.insert(district.city);
        }
        if let Some(city) = pillage_blast_plot(rules, game, tile)
            && !cities_hit.contains(&city)
        {
            cities_hit.push(city);
        }
        units_hit.extend(blast_units[&tile].iter().map(|&id| (id, tile)));
        game.systems
            .air
            .fallout
            .entry(tile)
            .and_modify(|expiry| *expiry = (*expiry).max(until))
            .or_insert(until);
        crate::resources::note_luxury_plot_change(game, tile);
    }
    for (id, count) in lost_population {
        let city = game.cities.get_mut(id).unwrap();
        let old_population = city.population;
        if count < old_population {
            city.population -= count;
            if crate::city_economy::uses_stored_workforce(rules) {
                crate::city_economy::population_changed(rules, game, id, old_population);
            } else {
                crate::religion::recompute_followers_after_population_loss(
                    game,
                    id,
                    old_population,
                );
            }
            reassign.insert(id);
        }
    }
    if !crate::city_economy::uses_stored_workforce(rules) {
        for id in reassign {
            crate::city_economy::assign_citizens(rules, game, id);
        }
    }
    for (id, tile) in units_hit {
        damage_blast_unit(rules, game, actor, id, tile);
    }
    game.systems.air.detonations = game.systems.air.detonations.saturating_add(1);
    research_boosts::record(
        game,
        actor,
        ResearchEvent::Occurred(Historical::NuclearDeviceDetonated),
    );
    cities_hit.sort_unstable();
    crate::congress::nuclear_used(game, actor, &cities_hit, &victims);
    record_result(game);
}

fn blast_workers(
    rules: &Ruleset,
    game: &Game,
    tiles: &[PlotId],
) -> BTreeMap<PlotId, (CityId, u32)> {
    let mut workers = BTreeMap::new();
    for (id, city) in game.cities.iter() {
        for &plot in &city.worked_plots {
            if tiles.contains(&plot)
                && plot != city.plot
                && crate::query::is_workable_plot_with_rules(rules, game, city, plot)
            {
                workers.entry(plot).or_insert((id, 1));
            }
        }
        if !city.districts.iter().any(|&district| {
            game.districts.get(district).is_some_and(|district| {
                district.plot != city.plot && tiles.contains(&district.plot)
            })
        }) {
            continue;
        }
        for (district, count) in crate::city_economy::assigned_specialists(rules, game, id) {
            let plot = game.districts.get(district).unwrap().plot;
            if plot != city.plot && tiles.contains(&plot) {
                workers.entry(plot).or_insert((id, count));
            }
        }
    }
    workers
}

fn pillage_blast_plot(rules: &Ruleset, game: &mut Game, plot: PlotId) -> Option<CityId> {
    let tile = game.board.get(plot).unwrap();
    let city = tile.city;
    let district = tile.district;
    let passable = (crate::query::is_passable_land(tile) || crate::query::is_navigable_water(tile))
        && crate::geography::passable(game, plot);

    if let Some(kind) = tile.wonder.clone() {
        let owner_city = game.world.wonders.get(&kind).copied();
        crate::production::pillage_wonder(rules, game, kind);
        if let Some(owner_city) = owner_city {
            let repair = Production::Repair(crate::tactics::RepairTarget::Wonder(plot));
            crate::production::cancel_damaged_orders(rules, game, owner_city, |item| {
                item == &repair
            });
        }
    } else if game
        .world
        .wonder_sites
        .get(&plot)
        .is_some_and(|site| site.status == crate::production::ConstructionStatus::Placed)
    {
        crate::production::placed_wonder_site_removed(game, plot);
    }
    if let Some(id) = district
        && let Some(district) = game.districts.get_mut(id)
    {
        let installed: BTreeSet<_> = district.buildings.installed().cloned().collect();
        if rules.id == crate::content::STOCK_RULESET_ID {
            for building in &installed {
                district.buildings.set_repair_baseline(building, 0);
            }
        } else {
            district.buildings.pillage_all();
        }
        let complete = crate::production::district_completed(district);
        if complete {
            district.set_pillaged(true);
        }
        let owner_city = district.city;
        let kind = district.kind.clone();
        let fortified = complete && district.fortification.is_some();
        if fortified {
            exhaust_defenses(rules, game, FortifiedSiteId::District(id));
        }
        let matches_district = |required: DistrictKind| {
            crate::civilization::infrastructure::same_family(
                rules,
                crate::civilization::ContentKind::District,
                kind.as_str(),
                required.as_str(),
            )
        };
        crate::production::cancel_damaged_orders(rules, game, owner_city, |item| match item {
            Production::Building(key) => installed.contains(key.as_str()),
            Production::Project(key) => rules
                .projects
                .get(key.as_str())
                .and_then(|project| project.district)
                .is_some_and(matches_district),
            Production::District { plot: site, .. } => *site == plot,
            Production::Repair(target) => target.district() == Some(id),
            _ => false,
        });
        if !complete && city.is_none() {
            crate::lifecycle::remove_district(rules, game, id);
        }
        if let Some(item @ Production::Building(key)) = game
            .cities
            .get(owner_city)
            .and_then(|city| city.production.as_ref())
            && rules
                .buildings
                .get(key.as_str())
                .is_some_and(|d| matches_district(d.district))
            && crate::query::can_continue_production(rules, game, owner_city, item).is_err()
        {
            crate::production::retire_active(rules, game, owner_city);
        }
    }
    if let Some(city) = city {
        crate::capital::pillage_palace(game, city);
        exhaust_defenses(rules, game, FortifiedSiteId::City(city));
        crate::production::clear_orders(rules, game, city);
    }
    let tile = game.board.get_mut(plot).unwrap();
    if passable && let Some(improvement) = &mut tile.improvement {
        improvement.pillaged = true;
    }
    if tile.road.exists() {
        tile.route_pillaged = true;
    }
    city
}

fn exhaust_defenses(rules: &Ruleset, game: &mut Game, id: FortifiedSiteId) {
    let site = fortifications::site(rules, game, id).unwrap();
    fortifications::set_inner(game, id, 0);
    fortifications::outer_mut(game, id).unwrap().damage = site.damage.max(site.capacity);
}

fn damage_blast_unit(rules: &Ruleset, game: &mut Game, actor: PlayerId, id: UnitId, plot: PlotId) {
    let Some(unit) = game.units.get(id).filter(|u| u.hp > 0) else {
        return;
    };
    let owner = unit.owner;
    if crate::espionage::is_covert_unit(game, id)
        && (owner == actor
            || game
                .diplomacy
                .relation(actor, owner)
                .is_some_and(|r| r.alliance))
    {
        if crate::espionage::deployed_plot(game, id) == Some(plot) {
            crate::espionage::evacuate_to_capital(game, id);
        }
        return;
    }
    let damage = if rules
        .units
        .get_kind(&unit.kind)
        .is_some_and(|def| def.class == UnitClass::GiantDeathRobot)
    {
        50
    } else {
        100
    };
    if unit.hp > damage {
        let unit = game.units.get_mut(id).unwrap();
        unit.hp -= damage;
        unit.recovery_eligible = Some(false);
        unit.resume_attention();
        return;
    }
    if foreign_major(game, actor, owner) {
        record_weariness_at(
            rules,
            game,
            owner,
            actor,
            plot,
            WearinessSource::NuclearCasualty,
        );
    }
    remove_unit(rules, game, id);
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
            start_resource: device_base_payment(key),
            requirements: Requirements {
                technology: Some(tech.into()),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    rules
        .districts
        .get_or_insert_with(DistrictKind::Aerodrome, || DistrictDef {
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
            district: DistrictKind::Aerodrome,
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
    fn nuclear_blast_footprints_visit_center_then_ordered_rings_and_keep_aliases() {
        let board = Board::new(9, 9, false, Plot::default());
        let geometry = board.geometry();
        let center = geometry.id_at(Hex { q: 2, r: 4 }).unwrap();
        let expected = [
            (0, 0),
            (0, 1),
            (-1, 0),
            (1, -1),
            (0, -1),
            (1, 0),
            (-1, 1),
            (0, 2),
            (-1, 2),
            (-2, 0),
            (-1, -1),
            (2, -2),
            (2, -1),
            (0, -2),
            (1, -2),
            (2, 0),
            (1, 1),
            (-2, 2),
            (-2, 1),
        ]
        .map(|(dq, dr)| {
            geometry
                .id_at(Hex {
                    q: 2 + dq,
                    r: 4 + dr,
                })
                .unwrap()
        });
        assert_eq!(affected(&board, center, Device::Thermonuclear), expected);
        assert_eq!(affected(&board, center, Device::Nuclear), expected[..7]);

        let tiny = Board::new(1, 1, true, Plot::default());
        assert_eq!(
            affected(&tiny, PlotId(0), Device::Thermonuclear),
            vec![PlotId(0); 5]
        );
    }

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
                                affected(&board, plot, device)
                                    .into_iter()
                                    .collect::<BTreeSet<_>>(),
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
