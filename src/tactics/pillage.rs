//! Gathering Storm pillage rewards. No random selection or hidden policy decisions.
use super::*;
use crate::model::DistrictKind;
use crate::modifier::{PillageRewardChannel, pillage_reward_percent};
pub use crate::rules::Plunder;
use crate::yields::Yields;
/// Base plunder amounts for installed stock districts and improvements.
pub fn plunder(kind: &str, district: bool) -> Option<Plunder> {
    if district {
        DistrictKind::from_key(kind).and_then(district_plunder)
    } else {
        improvement_plunder(kind)
    }
}

fn district_plunder(kind: DistrictKind) -> Option<Plunder> {
    use Plunder::*;
    Some(match kind {
        DistrictKind::Campus
        | DistrictKind::IndustrialZone
        | DistrictKind::Spaceport
        | DistrictKind::Hansa => Science(25),
        DistrictKind::TheaterSquare
        | DistrictKind::Acropolis
        | DistrictKind::GovernmentPlaza
        | DistrictKind::DiplomaticQuarter => Culture(25),
        DistrictKind::HolySite | DistrictKind::Lavra => Faith(25),
        DistrictKind::CommercialHub
        | DistrictKind::Harbor
        | DistrictKind::Aerodrome
        | DistrictKind::Canal
        | DistrictKind::Neighborhood
        | DistrictKind::Aqueduct
        | DistrictKind::Preserve
        | DistrictKind::Bath
        | DistrictKind::Mbanza
        | DistrictKind::RoyalNavyDockyard
        | DistrictKind::Cothon
        | DistrictKind::Suguba => Gold(50),
        DistrictKind::EntertainmentComplex
        | DistrictKind::StreetCarnival
        | DistrictKind::WaterPark
        | DistrictKind::Copacabana => Healing(50),
        DistrictKind::Dam => Healing(0),
        _ => return Option::None,
    })
}

fn improvement_plunder(kind: &str) -> Option<Plunder> {
    use Plunder::*;
    Some(match kind {
        "route" | "feitoria" | "fort" | "roman_fort" | "airstrip" | "missile_silo"
        | "ski_resort" | "pa" => None,
        "farm" | "fishing_boats" | "fishery" | "city_park" | "seastead" | "ice_hockey_rink"
        | "terrace_farm" | "golf_course" | "kampung" | "stepwell" | "outback_station"
        | "mekewap" | "cahokia_mounds" | "hacienda" => Healing(50),
        "quarry" | "plantation" | "alcazar" | "colossal_head" | "kurgan" | "monastery"
        | "mahavihara" | "moai" | "nazca_line" | "nubian_pyramid" | "rock_hewn_church"
        | "sphinx" | "pasture" | "camp" | "chateau" | "open_air_museum" | "polder"
        | "chemamull" | "pairidaeza" | "batey" => Faith(25),
        "mine" | "lumber_mill" | "oil_well" | "offshore_oil_rig" | "solar_farm" | "wind_farm"
        | "offshore_wind_farm" | "geothermal_plant" | "seaside_resort" | "great_wall"
        | "ziggurat" | "industry" | "corporation" => Gold(50),
        _ => return Option::None,
    })
}
/// Apply research progress, Game Speed and the pillager's active policy in order.
/// The whole-yield award is returned in hundredths.
pub fn scaled_pillage_amount(rules: &Ruleset, game: &Game, actor: PlayerId, base: i32) -> i32 {
    let Some(player) = game.players.get(actor) else {
        return 0;
    };
    let tech = player
        .technologies
        .iter()
        .filter(|k| rules.technologies.contains_key(*k))
        .count() as i128;
    let civic = player
        .civics
        .iter()
        .filter(|k| rules.civics.contains_key(*k))
        .count() as i128;
    let tech_percent = 100 * tech / rules.technologies.len().max(1) as i128;
    let civic_percent = 100 * civic / rules.civics.len().max(1) as i128;
    let progress = tech_percent.max(civic_percent);
    let base = i128::from(base.max(0));
    let developed = base + 9 * base * progress / 100;
    let at_speed = developed * i128::from(crate::environment::speed_percent(game)) / 100;
    let award = with_reward_policy(rules, game, actor, at_speed);
    award.saturating_mul(100).min(i128::from(i32::MAX)) as i32
}

fn with_reward_policy(rules: &Ruleset, game: &Game, actor: PlayerId, amount: i128) -> i128 {
    let modifier = pillage_reward_percent(rules, game, actor, PillageRewardChannel::TilePillage);
    amount.saturating_mul((100 + modifier).max(0)) / 100
}

pub fn pillage_reward(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: &str,
    district: bool,
) -> Option<(Yields, i32)> {
    reward_for_kind(rules, kind, district)
        .map(|reward| scale_reward(rules, game, actor, reward, district))
}

pub(super) fn scale_reward(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    reward: Plunder,
    district: bool,
) -> (Yields, i32) {
    let mut yields = Yields::ZERO;
    let mut healing = 0;
    match reward {
        Plunder::Gold(n) => yields.gold = scaled_pillage_amount(rules, game, actor, n),
        Plunder::Faith(n) => yields.faith = scaled_pillage_amount(rules, game, actor, n),
        Plunder::Science(n) => yields.science = scaled_pillage_amount(rules, game, actor, n),
        Plunder::Culture(n) => yields.culture = scaled_pillage_amount(rules, game, actor, n),
        Plunder::Healing(n) => {
            healing = with_reward_policy(rules, game, actor, i128::from(n.max(0)))
                .min(i128::from(i32::MAX)) as i32;
        }
        Plunder::None => return (Yields::ZERO, 0),
    }
    if yields != Yields::ZERO || healing > 0 {
        let faith = crate::ordinary_content::chapel_pillage_faith(rules, game, actor, district);
        yields.faith = yields.faith.saturating_add(faith);
    }
    (yields, healing)
}

pub(super) fn reward_for_kind(rules: &Ruleset, kind: &str, district: bool) -> Option<Plunder> {
    if district {
        if DistrictKind::from_key(kind) == Some(DistrictKind::Oppidum) {
            return None;
        }
        plunder(kind, true)
            .or_else(|| plunder(base_kind(rules, kind), true))
            .or_else(|| {
                DistrictKind::from_key(kind)
                    .is_some_and(|k| crate::canals::is_canal(rules, k))
                    .then_some(Plunder::Gold(50))
            })
    } else if kind == "route" {
        Some(Plunder::None)
    } else {
        rules
            .improvements
            .get(kind)
            .and_then(|d| d.pillage_reward)
            .or_else(|| plunder(kind, false))
            .or_else(|| {
                let family = base_kind(rules, kind);
                rules
                    .improvements
                    .get(family)
                    .and_then(|d| d.pillage_reward)
                    .or_else(|| plunder(family, false))
            })
    }
}

/// A district can be pillaged only after its intact buildings are gone. A
/// building can be targeted only if no other intact building depends on it.
pub(crate) fn district_target_allowed<'a>(
    rules: &Ruleset,
    kind: DistrictKind,
    construction: crate::production::ConstructionStatus,
    pillaged: bool,
    buildings: impl Iterator<Item = &'a str>,
    target: &PillageTarget,
) -> bool {
    district_target_reward(rules, kind, construction, pillaged, buildings, target).is_some()
}

fn district_target_reward<'a>(
    rules: &Ruleset,
    kind: DistrictKind,
    construction: crate::production::ConstructionStatus,
    pillaged: bool,
    mut buildings: impl Iterator<Item = &'a str>,
    target: &PillageTarget,
) -> Option<Plunder> {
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
    kind: DistrictKind,
    construction: crate::production::ConstructionStatus,
    pillaged: bool,
) -> Option<Plunder> {
    if construction != crate::production::ConstructionStatus::Complete || pillaged {
        return None;
    }
    reward_for_kind(rules, kind.as_str(), true)
}

fn building_is_exposed<'a>(
    rules: &Ruleset,
    kind: DistrictKind,
    buildings: impl Iterator<Item = &'a str>,
    target: &str,
) -> bool {
    if kind == DistrictKind::Oppidum
        || matches!(
            DistrictKind::from_key(base_kind(rules, kind.as_str())),
            Some(DistrictKind::CityCenter | DistrictKind::Encampment)
        )
    {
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

pub(super) fn base_kind<'a>(rules: &'a Ruleset, kind: &'a str) -> &'a str {
    rules
        .unique_content
        .get(kind)
        .and_then(|u| u.replaces.as_deref())
        .unwrap_or(kind)
}

fn improvement_target_reward(rules: &Ruleset, improvement: &Improvement) -> Option<Plunder> {
    let kind = improvement.kind.as_str();
    if improvement.pillaged || rules.improvements.get(kind).is_none_or(|d| !d.can_pillage) {
        return None;
    }
    reward_for_kind(rules, kind, false)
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
                district.kind,
                district.construction,
                district.pillaged,
                district.buildings.unpillaged().map(String::as_str),
                target,
            )?;
            (district.kind.as_str(), reward)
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
    PillageRoute(PlotId, crate::MovementPoints),
    Repair(PlotId, PillageTarget),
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
        Operation::Repair(u.plot, target.clone())
    } else {
        let movement_cost = direct_pillage_cost(rules, game, unit, u, tile, |owner| {
            crate::systems::is_at_war(game, actor, owner)
        })?;
        if *target == PillageTarget::Route {
            if !direct_route_allowed(tile) {
                return None;
            }
            Operation::PillageRoute(u.plot, movement_cost)
        } else {
            let (selected, kind) = direct_tile_target(rules, game, u.plot, tile)?;
            if selected != *target {
                return None;
            }
            let shared = tile
                .owner
                .and_then(|enemy| crate::civilization::enkidu::recipient(rules, game, unit, enemy));
            let damage = InfrastructureDamage::on_tile(u.plot, tile, selected);
            let reward =
                reward_for_kind(rules, kind, damage.district_target()).unwrap_or(Plunder::None);
            Operation::Pillage(
                InfrastructurePillage {
                    damage,
                    family: base_kind(rules, kind).to_owned(),
                    reward,
                },
                PillageEffects {
                    movement_cost,
                    shared,
                },
            )
        }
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
            Operation::PillageRoute(plot, cost) => {
                game.board.get_mut(plot).unwrap().route_pillaged = true;
                spend_pillage_movement(rules, game, unit, cost);
            }
            Operation::Repair(plot, target) => {
                apply_repair(rules, game, unit, plot, target);
            }
        }
        cleanup(game);
        vec!["tactical action completed".into()]
    }
}

pub(crate) fn repair_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: &Unit,
    tile: &Plot,
    target: &PillageTarget,
) -> bool {
    if unit.owner != actor
        || unit.hp <= 0
        || unit.movement.is_empty()
        || !crate::engine::workers::has_build_charge(rules, unit)
    {
        return false;
    }
    match target {
        PillageTarget::Improvement => {
            let Some(improvement) = tile.improvement.as_ref().filter(|i| i.pillaged) else {
                return false;
            };
            if crate::environment::flood_at(game, unit.plot) {
                return false;
            }
            match tile.owner {
                Some(owner) if owner != actor => {
                    game.players
                        .get(owner)
                        .is_some_and(|player| player.kind == PlayerKind::CityState)
                        && crate::diplomacy::suzerain(game, owner) == Some(actor)
                }
                _ => {
                    !(crate::environment::drought_affects_improvement(&improvement.kind)
                        && crate::environment::drought_at(game, unit.plot))
                }
            }
        }
        // The Great Prophet is the only Great Person represented as a Unit.
        PillageTarget::Route => unit.kind != "great_prophet" && tile.route_is_pillaged(),
        _ => false,
    }
}

pub(crate) fn apply_repair(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
    plot: PlotId,
    target: PillageTarget,
) -> bool {
    let tile = game.board.get(plot).unwrap();
    // The improvement setter checks the underlying plot even if a passage
    // lets the worker stand on it.
    let improvement = target == PillageTarget::Improvement;
    let repair_blocked = improvement
        && (tile.terrain == Terrain::Mountain
            || tile.feature == Some(Feature::Ice)
            || crate::geography::natural_wonder_at(game, plot)
                .is_some_and(|(_, wonder)| !crate::geography::definition(wonder).passable));
    if !repair_blocked {
        let damage = InfrastructureDamage::on_tile(plot, tile, target);
        set_infrastructure_damage(rules, game, &damage, true);
        if improvement {
            crate::research_boosts::improvement_repaired_or_purchased(rules, game, plot);
            crate::city_economy::builder_plot_changed(rules, game, plot);
        }
    }
    let members: Vec<_> = movement_participants(game, unit).collect();
    for member in members {
        if let Some(member) = game.units.get_mut(member) {
            member.movement = crate::MovementPoints::ZERO;
        }
    }
    game.units.get_mut(unit).unwrap().resume_attention();
    !repair_blocked
}

pub(super) fn direct_pillage_cost(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    tile: &Plot,
    at_war: impl FnOnce(PlayerId) -> bool,
) -> Option<crate::MovementPoints> {
    let def = rules.units.get(unit.kind.as_str())?;
    if def.domain == Domain::Air
        || (def.melee <= 0 && def.ranged <= 0 && def.bombard <= 0)
        || (unit.embarked && !def.can_fight_while_embarked)
        || unit.movement.is_empty()
        || !tile.owner.is_none_or(at_war)
    {
        return None;
    }
    let cost = pillage_movement_cost(game, id);
    (unit.movement >= cost
        || unit.movement >= crate::readiness::individual_allowance(rules, game, id))
    .then_some(cost)
}

pub(super) fn direct_route_allowed(tile: &Plot) -> bool {
    tile.operational_route().exists()
        && tile.district.is_none()
        && tile.city.is_none()
        && tile.wonder.is_none()
}

pub(super) fn direct_tile_target<'a>(
    rules: &Ruleset,
    game: &'a Game,
    plot: PlotId,
    tile: &'a Plot,
) -> Option<(PillageTarget, &'a str)> {
    let improvement = tile.improvement.as_ref().filter(|i| !i.pillaged);
    if (improvement.is_none() && tile.district.is_none())
        || tile.terrain == Terrain::Mountain
        || tile.feature == Some(Feature::Ice)
        || !crate::geography::passable(game, plot)
    {
        return None;
    }
    if let Some(improvement) = improvement {
        return Some((PillageTarget::Improvement, &improvement.kind));
    }
    if tile.wonder.is_some() {
        return None;
    }
    let id = tile.district?;
    let current = game.board.get(plot)?;
    if current.owner != tile.owner || current.district != Some(id) {
        return None;
    }
    let district = game.districts.get(id)?;
    if district.plot != plot {
        return None;
    }
    direct_district_target(rules, district).map(|target| (target, district.kind.as_str()))
}

pub(super) fn direct_district_target(
    rules: &Ruleset,
    district: &District,
) -> Option<PillageTarget> {
    if !crate::production::district_operational(district) {
        return None;
    }
    let def = rules.districts.get(district.kind)?;
    if !def.defensible && district.kind != DistrictKind::CityCenter {
        let building = district
            .buildings
            .unpillaged()
            .filter_map(|key| rules.buildings.get(key).map(|def| (key, def.cost)))
            .min_by_key(|&(key, cost)| (std::cmp::Reverse(cost), worship_building_order(key), key));
        if let Some((key, _)) = building {
            return Some(PillageTarget::Building(key.clone()));
        }
    }
    Some(PillageTarget::District)
}

fn worship_building_order(key: &str) -> usize {
    // Equal-cost worship buildings can coexist after a change in majority religion.
    // The native building scan breaks ties in ascending definition order.
    [
        "cathedral",
        "gurdwara",
        "meeting_house",
        "mosque",
        "pagoda",
        "synagogue",
        "wat",
        "stupa",
        "dar_e_mehr",
    ]
    .iter()
    .position(|&building| building == key)
    .unwrap_or(usize::MAX)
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
        district.kind,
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
