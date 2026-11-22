//! Gathering Storm pillage rewards. No random selection or hidden policy decisions.
use super::*;
pub use crate::rules::Plunder;
use crate::yields::Yields;
/// Base amounts at Standard speed, before research progress and Raid/Total War.
/// Unique replacements inherit their family's entry at the caller boundary.
pub fn plunder(kind: &str, district: bool) -> Option<Plunder> {
    use Plunder::*;
    Some(if district {
        match kind {
            "campus" | "industrial_zone" | "spaceport" => Science(25),
            "theater_square" => Culture(25),
            "holy_site" | "preserve" => Faith(25),
            "commercial_hub" | "harbor" | "aerodrome" | "canal" | "neighborhood"
            | "government_plaza" | "diplomatic_quarter" => Gold(50),
            "aqueduct" | "entertainment_complex" | "water_park" | "dam" => Healing(50),
            "encampment" | "city_center" => return Option::None,
            _ => return Option::None,
        }
    } else {
        match kind {
            "route" | "feitoria" => None,
            "farm" | "fishing_boats" | "fishery" | "fort" | "roman_fort" | "pa"
            | "terrace_farm" | "polder" | "kampung" | "stepwell" | "outback_station"
            | "mekewap" | "cahokia_mounds" | "hacienda" => Healing(50),
            "quarry" | "plantation" | "alcazar" | "colossal_head" | "kurgan" | "monastery"
            | "mahavihara" | "moai" | "nazca_line" | "nubian_pyramid" | "rock_hewn_church"
            | "sphinx" | "ziggurat" => Faith(25),
            "great_wall" => Gold(100),
            "mine" | "lumber_mill" | "pasture" | "camp" | "oil_well" | "offshore_oil_rig"
            | "solar_farm" | "wind_farm" | "offshore_wind_farm" | "geothermal_plant"
            | "seaside_resort" | "ski_resort" | "airstrip" | "missile_silo" | "chateau"
            | "golf_course" | "ice_hockey_rink" | "open_air_museum" | "pairidaeza" | "batey"
            | "chemamull" | "seastead" | "industry" | "corporation" | "city_park" => Gold(50),
            _ => return Option::None,
        }
    })
}
/// Scale by the greater proportion of known technology/civics (up to +900%),
/// then game speed and the equipped pillage policy. Returned in hundredths.
pub fn scaled_pillage_amount(rules: &Ruleset, game: &Game, actor: PlayerId, base: i32) -> i32 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    let tech_total = rules.technologies.len().max(1) as i64;
    let civic_total = rules.civics.len().max(1) as i64;
    let tech = p
        .technologies
        .iter()
        .filter(|k| rules.technologies.contains_key(*k))
        .count() as i64;
    let civic = p
        .civics
        .iter()
        .filter(|k| rules.civics.contains_key(*k))
        .count() as i64;
    let (known, total) = if tech * civic_total >= civic * tech_total {
        (tech, tech_total)
    } else {
        (civic, civic_total)
    };
    let multiplier = 100 + 900 * known.min(total) / total;
    let policy = 100
        + crate::ordinary_content::active_policy_effects(rules, game, actor)
            .filter_map(|e| {
                if let crate::ordinary_content::PolicyEffect::PillageYieldPercent {
                    percent, ..
                } = e
                {
                    Some(percent)
                } else {
                    None
                }
            })
            .sum::<i32>();
    (i64::from(base)
        * multiplier
        * i64::from(crate::environment::speed_percent(game))
        * i64::from(policy)
        / 10000)
        .clamp(0, i64::from(i32::MAX)) as i32
}
pub fn pillage_reward(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: &str,
    district: bool,
) -> Option<(Yields, i32)> {
    let mut yields = Yields::ZERO;
    let mut healing = 0;
    let reward_kind = if district && crate::canals::is_canal(rules, kind) {
        "canal"
    } else {
        kind
    };
    let reward = if district {
        plunder(reward_kind, true)
    } else {
        improvement_plunder(rules, kind)
    };
    match reward? {
        Plunder::Gold(n) => yields.gold = scaled_pillage_amount(rules, game, actor, n),
        Plunder::Faith(n) => yields.faith = scaled_pillage_amount(rules, game, actor, n),
        Plunder::Science(n) => yields.science = scaled_pillage_amount(rules, game, actor, n),
        Plunder::Culture(n) => yields.culture = scaled_pillage_amount(rules, game, actor, n),
        Plunder::Healing(n) => healing = n,
        Plunder::None => return Some((Yields::ZERO, 0)),
    }
    if kind != "route" {
        let faith = crate::ordinary_content::chapel_pillage_faith(rules, game, actor, district);
        yields.faith += scaled_pillage_amount(rules, game, actor, faith) / 100;
    }
    Some((yields, healing))
}

/// A district can be pillaged only after its intact buildings are gone. A
/// building can be targeted only if no other intact building depends on it.
pub(crate) fn district_target_allowed<'a>(
    rules: &Ruleset,
    kind: &str,
    construction: crate::production::ConstructionStatus,
    pillaged: bool,
    mut buildings: impl Iterator<Item = &'a str>,
    target: &PillageTarget,
) -> bool {
    if !district_can_be_pillaged(rules, kind, construction, pillaged) {
        return false;
    }
    match target {
        PillageTarget::District => buildings.next().is_none(),
        PillageTarget::Building(building) => building_is_exposed(rules, kind, buildings, building),
        _ => false,
    }
}

fn district_can_be_pillaged(
    rules: &Ruleset,
    kind: &str,
    construction: crate::production::ConstructionStatus,
    pillaged: bool,
) -> bool {
    construction == crate::production::ConstructionStatus::Complete
        && !pillaged
        && kind != "oppidum"
        && (crate::canals::is_canal(rules, kind) || plunder(base_kind(rules, kind), true).is_some())
}

pub(super) fn building_is_exposed<'a>(
    rules: &Ruleset,
    kind: &str,
    buildings: impl Iterator<Item = &'a str>,
    target: &str,
) -> bool {
    if kind == "oppidum" || matches!(base_kind(rules, kind), "city_center" | "encampment") {
        return false;
    }
    let mut present = false;
    for building in buildings {
        present |= building == target;
        if rules.buildings.get(building).is_some_and(|d| {
            d.prerequisite_building.as_deref() == Some(target)
                || d.prerequisite_building_any.iter().any(|k| k == target)
        }) {
            return false;
        }
    }
    present
}

fn base_kind<'a>(rules: &'a Ruleset, kind: &'a str) -> &'a str {
    rules
        .unique_content
        .get(kind)
        .and_then(|u| u.replaces.as_deref())
        .unwrap_or(kind)
}

pub(super) fn world_district_target_allowed(
    rules: &Ruleset,
    game: &Game,
    tile: &Plot,
    target: &PillageTarget,
) -> bool {
    tile.district
        .and_then(|id| game.districts.get(id))
        .is_some_and(|d| {
            district_target_allowed(
                rules,
                &d.kind,
                d.construction,
                d.pillaged,
                d.buildings.unpillaged().map(String::as_str),
                target,
            )
        })
}

fn improvement_plunder(rules: &Ruleset, kind: &str) -> Option<Plunder> {
    rules
        .improvements
        .get(kind)
        .and_then(|d| d.pillage_reward)
        .or_else(|| plunder(base_kind(rules, kind), false))
}

pub(crate) fn improvement_target_allowed(rules: &Ruleset, tile: &Plot) -> bool {
    tile.improvement.as_ref().is_some_and(|i| {
        !i.pillaged
            && rules
                .improvements
                .get(&i.kind)
                .is_none_or(|d| d.can_pillage)
            && improvement_plunder(rules, &i.kind).is_some()
    })
}

pub(super) fn direct_pillager(rules: &Ruleset, unit: &Unit) -> bool {
    military(rules, unit) && !unit.embarked && rules.units[&unit.kind].domain != Domain::Air
}

pub(super) fn hostile_tile(tile: &Plot, at_war: impl FnOnce(PlayerId) -> bool) -> bool {
    tile.owner.is_some_and(at_war)
}

pub(super) fn defended(rules: &Ruleset, game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    game.units.iter().any(|(_, unit)| {
        unit.plot == plot
            && military(rules, unit)
            && crate::systems::is_at_war(game, actor, unit.owner)
    })
}

/// Neutral engineer infrastructure has no civilization owner in this profile.
pub(crate) fn neutral_engineer_infrastructure(tile: &Plot) -> bool {
    tile.owner.is_none()
        && tile
            .improvement
            .as_ref()
            .is_some_and(|i| matches!(i.kind.as_str(), "fort" | "airstrip"))
}

pub(crate) struct Plan {
    actor: PlayerId,
    unit: UnitId,
    damage: InfrastructureDamage,
    operation: Operation,
}

enum Operation {
    Pillage(PillageEffects),
    Repair,
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<Plan, String> {
    command_player(game, actor, false)?;
    prepare_for_player(rules, game, actor, cmd).ok_or_else(|| "tactical prerequisites unmet".into())
}

pub(super) fn prepare_for_player(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Option<Plan> {
    let (unit, target, repair) = match cmd {
        Command::Pillage { unit, target } => (*unit, target, false),
        Command::Repair { unit, target } => (*unit, target, true),
        _ => unreachable!("infrastructure preparation requires Pillage or Repair"),
    };
    let u = game.units.get(unit)?;
    if u.owner != actor || u.hp <= 0 || u.movement.is_empty() {
        return None;
    }
    let tile = game.board.get(u.plot)?;
    let allowed = if repair {
        repair_allowed(rules, game, actor, u, tile, target)
    } else {
        direct_pillage_allowed(rules, game, actor, u, tile, target)
    };
    if !allowed {
        return None;
    }
    let damage = InfrastructureDamage::on_tile(rules, game, u.plot, tile, target.clone());
    let operation = if repair {
        Operation::Repair
    } else {
        // Preserve family rewards where defined. A replacement can also have
        // its own configured award even when the family has no plunder entry.
        let exact_reward_kind = tile
            .improvement
            .as_ref()
            .filter(|_| {
                matches!(target, PillageTarget::Improvement)
                    && improvement_plunder(rules, &damage.kind).is_none()
            })
            .map(|i| i.kind.clone());
        let shared = tile
            .owner
            .and_then(|enemy| crate::civilization::enkidu::recipient(rules, game, unit, enemy));
        Operation::Pillage(PillageEffects {
            movement_cost: pillage_movement_cost(game, unit),
            shared,
            exact_reward_kind,
        })
    };
    Some(Plan {
        actor,
        unit,
        damage,
        operation,
    })
}

impl Plan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            unit,
            damage,
            operation,
        } = self;
        match operation {
            Operation::Pillage(effects) => {
                set_infrastructure_damage(rules, game, &damage, false);
                finish_pillage(rules, game, actor, unit, &damage, effects);
            }
            Operation::Repair => {
                set_infrastructure_damage(rules, game, &damage, true);
                let worker = game.units.get_mut(unit).unwrap();
                // A charge is required to qualify. Repair consumes movement.
                worker.resume_attention();
                worker.movement = crate::MovementPoints::ZERO;
            }
        }
        cleanup(game);
        vec!["tactical action completed".into()]
    }
}

fn repair_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: &Unit,
    tile: &Plot,
    target: &PillageTarget,
) -> bool {
    if !crate::engine::workers::capabilities(rules, unit).repair
        || unit.charges == 0
        || (tile.owner != Some(actor)
            && !(matches!(target, PillageTarget::Improvement)
                && neutral_engineer_infrastructure(tile)))
    {
        return false;
    }
    match target {
        PillageTarget::Improvement => crate::engine::workers::improvement_repair_available(
            tile,
            crate::environment::drought_at(game, unit.plot),
        ),
        PillageTarget::Route => tile.route_is_pillaged(),
        _ => false,
    }
}

fn direct_pillage_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: &Unit,
    tile: &Plot,
    target: &PillageTarget,
) -> bool {
    if !direct_pillager(rules, unit)
        || (!matches!(target, PillageTarget::Route)
            && !(matches!(target, PillageTarget::Improvement)
                && neutral_engineer_infrastructure(tile))
            && !hostile_tile(tile, |owner| crate::systems::is_at_war(game, actor, owner)))
        || defended(rules, game, actor, unit.plot)
    {
        return false;
    }
    match target {
        PillageTarget::Improvement => improvement_target_allowed(rules, tile),
        PillageTarget::Route => tile.operational_route().exists(),
        PillageTarget::District | PillageTarget::Building(_) => {
            world_district_target_allowed(rules, game, tile, target)
        }
        _ => false,
    }
}

pub(super) fn observe_buildings(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
) -> BTreeMap<PlotId, BTreeSet<Key>> {
    let mut reachable = BTreeSet::new();
    for (id, unit) in game
        .units
        .iter()
        .filter(|(_, unit)| unit.owner == actor && unit.hp > 0 && !unit.movement.is_empty())
    {
        if rules
            .units
            .get(&unit.kind)
            .is_some_and(|d| d.class == UnitClass::AirBomber)
            && game.systems.air.aircraft.contains_key(&id)
            && unit.attacks_remaining > 0
        {
            let range =
                rules.units[&unit.kind].range + crate::tactics::range_bonus(rules, game, id);
            reachable.extend(player.visible.iter().copied().filter(|plot| {
                game.board
                    .distance(unit.plot, *plot)
                    .is_some_and(|d| d <= range)
            }));
        }
        if direct_pillager(rules, unit) {
            reachable.insert(unit.plot);
        }
        if crate::civilization::complete::can_coastal_raid(rules, game, id) {
            reachable.extend(
                game.board
                    .neighbors(unit.plot)
                    .into_iter()
                    .filter(|&plot| game.board.get(plot).is_some_and(coastal::land_target)),
            );
        }
    }
    // Local and bomber reconnaissance discloses the physical inventory while at war.
    // Damage and construction status are already visible. Guards and building
    // prerequisites are assessed separately.
    reachable
        .intersection(&player.visible)
        .filter_map(|&plot| {
            let tile = game.board.get(plot)?;
            if !hostile_tile(tile, |owner| crate::systems::is_at_war(game, actor, owner)) {
                return None;
            }
            let district = game.districts.get(tile.district?)?;
            district_can_be_pillaged(
                rules,
                &district.kind,
                district.construction,
                district.pillaged,
            )
            .then(|| (plot, district.buildings.unpillaged().cloned().collect()))
        })
        .collect()
}
