//! Gathering Storm pillage rewards. No random selection or hidden policy decisions.
use super::*;
use crate::modifier::{PillageRewardChannel, pillage_reward_percent};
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
    let policy =
        100 + pillage_reward_percent(rules, game, actor, PillageRewardChannel::TilePillage);
    let amount = i128::from(base)
        * i128::from(multiplier)
        * i128::from(crate::environment::speed_percent(game));
    (amount.saturating_mul(policy) / 10000).clamp(0, i128::from(i32::MAX)) as i32
}
pub fn pillage_reward(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: &str,
    district: bool,
) -> Option<(Yields, i32)> {
    reward_for_kind(rules, kind, district).map(|reward| reward.scale(rules, game, actor, district))
}

pub(super) struct Reward {
    plunder: Plunder,
    chapel_faith: bool,
}

impl Reward {
    pub(super) fn scale(
        self,
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        district: bool,
    ) -> (Yields, i32) {
        let mut yields = Yields::ZERO;
        let mut healing = 0;
        match self.plunder {
            Plunder::Gold(n) => yields.gold = scaled_pillage_amount(rules, game, actor, n),
            Plunder::Faith(n) => yields.faith = scaled_pillage_amount(rules, game, actor, n),
            Plunder::Science(n) => yields.science = scaled_pillage_amount(rules, game, actor, n),
            Plunder::Culture(n) => yields.culture = scaled_pillage_amount(rules, game, actor, n),
            Plunder::Healing(n) => healing = n,
            Plunder::None => return (Yields::ZERO, 0),
        }
        if self.chapel_faith {
            let faith = crate::ordinary_content::chapel_pillage_faith(rules, game, actor, district);
            yields.faith = yields
                .faith
                .saturating_add(scaled_pillage_amount(rules, game, actor, faith) / 100);
        }
        (yields, healing)
    }
}

fn reward_for_kind(rules: &Ruleset, kind: &str, district: bool) -> Option<Reward> {
    let plunder = if district {
        let reward_kind = if crate::canals::is_canal(rules, kind) {
            "canal"
        } else {
            kind
        };
        plunder(reward_kind, true)
    } else {
        rules
            .improvements
            .get(kind)
            .and_then(|d| d.pillage_reward)
            .or_else(|| plunder(base_kind(rules, kind), false))
    }?;
    Some(Reward {
        plunder,
        chapel_faith: kind != "route",
    })
}

/// A district can be pillaged only after its intact buildings are gone. A
/// building can be targeted only if no other intact building depends on it.
pub(crate) fn district_target_allowed<'a>(
    rules: &Ruleset,
    kind: &str,
    construction: crate::production::ConstructionStatus,
    pillaged: bool,
    buildings: impl Iterator<Item = &'a str>,
    target: &PillageTarget,
) -> bool {
    district_target_reward(rules, kind, construction, pillaged, buildings, target).is_some()
}

fn district_target_reward<'a>(
    rules: &Ruleset,
    kind: &str,
    construction: crate::production::ConstructionStatus,
    pillaged: bool,
    mut buildings: impl Iterator<Item = &'a str>,
    target: &PillageTarget,
) -> Option<Reward> {
    let reward = district_reward(rules, kind, construction, pillaged)?;
    let exposed = match target {
        PillageTarget::District => buildings.next().is_none(),
        PillageTarget::Building(building) => building_is_exposed(rules, kind, buildings, building),
        _ => false,
    };
    exposed.then_some(reward)
}

fn district_reward(
    rules: &Ruleset,
    kind: &str,
    construction: crate::production::ConstructionStatus,
    pillaged: bool,
) -> Option<Reward> {
    let family = base_kind(rules, kind);
    if construction != crate::production::ConstructionStatus::Complete
        || pillaged
        || kind == "oppidum"
        || (!crate::canals::is_canal(rules, kind) && plunder(family, true).is_none())
    {
        return None;
    }
    // Preserve the family award when it exists. The installed passage can
    // authorize plunder for a replacement whose family has no award.
    reward_for_kind(rules, family, true).or_else(|| reward_for_kind(rules, kind, true))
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

fn improvement_target_reward(rules: &Ruleset, improvement: &Improvement) -> Option<Reward> {
    let kind = &improvement.kind;
    if improvement.pillaged || rules.improvements.get(kind).is_some_and(|d| !d.can_pillage) {
        return None;
    }
    let installed = reward_for_kind(rules, kind, false)?;
    reward_for_kind(rules, base_kind(rules, kind), false).or(Some(installed))
}

pub(crate) fn improvement_target_allowed(rules: &Ruleset, tile: &Plot) -> bool {
    tile.improvement
        .as_ref()
        .is_some_and(|i| improvement_target_reward(rules, i).is_some())
}

pub(super) fn prepare_infrastructure_pillage(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    tile: &Plot,
    target: &PillageTarget,
) -> Option<InfrastructurePillage> {
    let (kind, reward) = match target {
        PillageTarget::Improvement => {
            let improvement = tile.improvement.as_ref()?;
            (
                improvement.kind.as_str(),
                improvement_target_reward(rules, improvement)?,
            )
        }
        PillageTarget::District | PillageTarget::Building(_) => {
            let district = game.districts.get(tile.district?)?;
            let reward = district_target_reward(
                rules,
                &district.kind,
                district.construction,
                district.pillaged,
                district.buildings.unpillaged().map(String::as_str),
                target,
            )?;
            (district.kind.as_str(), reward)
        }
        PillageTarget::Route if tile.operational_route().exists() => {
            let reward =
                reward_for_kind(rules, base_kind(rules, "route"), false).unwrap_or(Reward {
                    plunder: Plunder::None,
                    chapel_faith: false,
                });
            ("route", reward)
        }
        _ => return None,
    };
    Some(InfrastructurePillage {
        damage: InfrastructureDamage::on_tile(plot, tile, target.clone()),
        family: base_kind(rules, kind).to_owned(),
        reward,
    })
}

pub(super) fn direct_pillager(rules: &Ruleset, unit: &Unit) -> bool {
    military(rules, unit) && !unit.embarked && rules.units[unit.kind.as_str()].domain != Domain::Air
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
    operation: Operation,
}

enum Operation {
    Pillage(InfrastructurePillage, PillageEffects),
    Repair(InfrastructureDamage),
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<Plan, String> {
    command_player(game, actor)?;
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
    let operation = if repair {
        if !repair_allowed(rules, game, actor, u, tile, target) {
            return None;
        }
        Operation::Repair(InfrastructureDamage::on_tile(u.plot, tile, target.clone()))
    } else {
        if !direct_pillage_allowed(rules, game, actor, u, tile, target) {
            return None;
        }
        let pillage = prepare_infrastructure_pillage(rules, game, u.plot, tile, target)?;
        let shared = tile
            .owner
            .and_then(|enemy| crate::civilization::enkidu::recipient(rules, game, unit, enemy));
        Operation::Pillage(
            pillage,
            PillageEffects {
                movement_cost: pillage_movement_cost(game, unit),
                shared,
            },
        )
    };
    Some(Plan {
        actor,
        unit,
        operation,
    })
}

impl Plan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            unit,
            operation,
        } = self;
        match operation {
            Operation::Pillage(pillage, effects) => {
                set_infrastructure_damage(rules, game, &pillage.damage, false);
                finish_pillage(rules, game, actor, unit, pillage, effects);
            }
            Operation::Repair(damage) => {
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
    direct_pillager(rules, unit)
        && (matches!(target, PillageTarget::Route)
            || (matches!(target, PillageTarget::Improvement)
                && neutral_engineer_infrastructure(tile))
            || hostile_tile(tile, |owner| crate::systems::is_at_war(game, actor, owner)))
        && !defended(rules, game, actor, unit.plot)
}

fn bomber_reconnaissance_range(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
) -> Option<u32> {
    let definition = rules.units.get(unit.kind.as_str())?;
    (definition.class == UnitClass::AirBomber
        && game.systems.air.aircraft.contains_key(&id)
        && unit.attacks_remaining > 0)
        .then(|| definition.range + crate::tactics::range_bonus(rules, game, id))
}

pub(super) fn pillage_buildings_on<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    plot: PlotId,
) -> Option<(DistrictId, &'a BuildingInventory)> {
    let tile = game.board.get(plot)?;
    if !hostile_tile(tile, |owner| crate::systems::is_at_war(game, actor, owner)) {
        return None;
    }
    let id = tile.district?;
    let district = game.districts.get(id)?;
    district_reward(
        rules,
        &district.kind,
        district.construction,
        district.pillaged,
    )
    .map(|_| (id, &district.buildings))
}

/// The same local reconnaissance that discloses an inventory in an observation,
/// addressed by one ready bomber and one currently visible plot.
pub(crate) fn bombing_buildings<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &Player,
    bomber: UnitId,
    plot: PlotId,
) -> Option<(DistrictId, &'a BuildingInventory)> {
    if !player.visible.contains(&plot) {
        return None;
    }
    let buildings = pillage_buildings_on(rules, game, actor, plot)?;
    let bomber_reaches = |id: UnitId, unit: &Unit| {
        bomber_reconnaissance_range(rules, game, id, unit).is_some_and(|range| {
            game.board
                .distance(unit.plot, plot)
                .is_some_and(|distance| distance <= range)
        })
    };
    if game
        .units
        .get(bomber)
        .is_some_and(|unit| bomber_reaches(bomber, unit))
    {
        return Some(buildings);
    }
    // An effective strike range bonus can reach beyond bomber reconnaissance.
    // Another local unit can still have disclosed that target's inventory.
    player
        .units
        .iter()
        .any(|&id| {
            game.units.get(id).is_some_and(|unit| {
                unit.owner == actor
                    && unit.hp > 0
                    && !unit.movement.is_empty()
                    && (bomber_reaches(id, unit)
                        || unit.plot == plot && direct_pillager(rules, unit)
                        || crate::civilization::complete::can_coastal_raid(rules, game, id)
                            && game.board.get(plot).is_some_and(coastal::land_target)
                            && game.board.neighbors(unit.plot).contains(&plot))
            })
        })
        .then_some(buildings)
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
        if let Some(range) = bomber_reconnaissance_range(rules, game, id, unit) {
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
    reachable
        .intersection(&player.visible)
        .filter_map(|&plot| {
            let (_, buildings) = pillage_buildings_on(rules, game, actor, plot)?;
            Some((plot, buildings.unpillaged().cloned().collect()))
        })
        .collect()
}
